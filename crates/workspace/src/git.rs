use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use chrono::Utc;
use hexagents_domain::{Artifact, ArtifactKind, WorktreeLease, redact_secrets};
use uuid::Uuid;

use crate::error::{Result, WorkspaceError};

/// Default relative subdirectory under a repository root for managed worktrees.
const DEFAULT_WORKTREES_REL_DIR: &str = ".hexagents/worktrees";

/// Maximum file size (64 KiB) inlined for untracked UTF-8 files during diff capture.
const MAX_UNTRACKED_PREVIEW_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone)]
struct ActiveLeaseRecord {
    lease: WorktreeLease,
    repo_root: PathBuf,
    normalized_path: String,
    normalized_branch: String,
}

/// Typed Rust service wrapping the Git CLI for isolated worktree leases.
///
/// Enforces the exclusivity invariant: no two active leases may share the same
/// `run_id`, `branch_name`, or target worktree path.
#[derive(Debug)]
pub struct GitWorktreeManager {
    /// Optional explicit root directory for managed worktrees. When `None`,
    /// worktrees are created under `<repo_root>/.hexagents/worktrees`.
    base_dir: Option<PathBuf>,
    /// In-memory registry of active leases keyed by `lease.id`.
    active_leases: Mutex<HashMap<String, ActiveLeaseRecord>>,
}

impl Default for GitWorktreeManager {
    fn default() -> Self {
        Self::new()
    }
}

impl GitWorktreeManager {
    /// Creates a manager storing worktrees under `<repo_root>/.hexagents/worktrees`.
    pub fn new() -> Self {
        Self {
            base_dir: None,
            active_leases: Mutex::new(HashMap::new()),
        }
    }

    /// Creates a manager storing all worktrees under an explicit `base_dir`.
    pub fn with_base_dir(base_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_dir: Some(base_dir.into()),
            active_leases: Mutex::new(HashMap::new()),
        }
    }

    /// Returns the managed worktree root directory for the given `repo_root`.
    pub fn managed_root(&self, repo_root: &Path) -> PathBuf {
        match &self.base_dir {
            Some(dir) => dir.clone(),
            None => repo_root.join(DEFAULT_WORKTREES_REL_DIR),
        }
    }

    /// Acquires an exclusive Git worktree lease for a writing run.
    ///
    /// Creates a new branch and worktree via `git worktree add -b <branch> <path> HEAD`.
    /// Rejects overlapping active leases on `run_id`, `branch_name`, or target path
    /// with [`WorkspaceError::LeaseConflict`].
    pub fn acquire_lease(
        &self,
        repo_root: impl AsRef<Path>,
        workspace_id: impl Into<String>,
        run_id: impl Into<String>,
        branch_name: impl Into<String>,
    ) -> Result<WorktreeLease> {
        let repo_root = repo_root.as_ref();
        let workspace_id = workspace_id.into();
        let run_id = run_id.into();
        let branch_name = branch_name.into();

        validate_identifier("workspace_id", &workspace_id)?;
        validate_path_segment("run_id", &run_id)?;
        validate_branch_name(&branch_name)?;
        ensure_git_repo(repo_root)?;

        let managed_root = self.managed_root(repo_root);
        let worktree_path = managed_root.join(&run_id);
        let worktree_path_clean = strip_windows_verbatim_prefix(&worktree_path);
        let normalized_path = normalize_path_key(&worktree_path_clean);
        let normalized_branch = branch_name.clone();

        let lease_id = format!("wt-{}", Uuid::new_v4());
        let lease = WorktreeLease {
            id: lease_id.clone(),
            workspace_id,
            run_id: run_id.clone(),
            path: worktree_path_clean.to_string_lossy().into_owned(),
            branch: branch_name.clone(),
            acquired_at: Utc::now(),
            released_at: None,
        };

        // Reserve the lease atomically before invoking Git so concurrent callers
        // cannot race past the exclusivity check.
        {
            let mut guard = self.active_leases.lock().expect("lease mutex poisoned");
            for existing in guard.values() {
                if existing.lease.run_id == run_id {
                    return Err(WorkspaceError::LeaseConflict(format!(
                        "run '{run_id}' already holds active worktree lease '{}'",
                        existing.lease.id
                    )));
                }
                if existing.normalized_branch == normalized_branch {
                    return Err(WorkspaceError::LeaseConflict(format!(
                        "branch '{branch_name}' is already leased by run '{}'",
                        existing.lease.run_id
                    )));
                }
                if existing.normalized_path == normalized_path {
                    return Err(WorkspaceError::LeaseConflict(format!(
                        "worktree path '{}' is already leased by run '{}'",
                        worktree_path_clean.display(),
                        existing.lease.run_id
                    )));
                }
            }

            guard.insert(
                lease_id.clone(),
                ActiveLeaseRecord {
                    lease: lease.clone(),
                    repo_root: strip_windows_verbatim_prefix(repo_root),
                    normalized_path,
                    normalized_branch,
                },
            );
        }

        // Prepare parent directory and create the Git worktree; roll back reservation on error.
        let creation_result = (|| -> Result<()> {
            fs::create_dir_all(&managed_root)?;
            if worktree_path_clean.exists() {
                return Err(WorkspaceError::LeaseConflict(format!(
                    "target worktree path already exists on disk: {}",
                    worktree_path_clean.display()
                )));
            }

            let worktree_arg = worktree_path_clean.to_string_lossy().into_owned();
            run_git(
                repo_root,
                &["worktree", "add", "-b", &branch_name, &worktree_arg, "HEAD"],
            )?;
            Ok(())
        })();

        if let Err(err) = creation_result {
            let mut guard = self.active_leases.lock().expect("lease mutex poisoned");
            guard.remove(&lease_id);
            return Err(err);
        }

        Ok(lease)
    }

    /// Captures staged diff, unstaged diff, and untracked files summary inside the
    /// leased worktree, redacts secrets, and returns an [`ArtifactKind::Diff`] artifact.
    pub fn capture_diff(&self, lease: &WorktreeLease) -> Result<Artifact> {
        let worktree_path = Path::new(&lease.path);
        if !worktree_path.exists() {
            return Err(WorkspaceError::InvalidInput(format!(
                "worktree path does not exist: {}",
                lease.path
            )));
        }

        let staged = run_git(worktree_path, &["diff", "--cached"])?;
        let unstaged = run_git(worktree_path, &["diff"])?;
        let untracked_raw = run_git(
            worktree_path,
            &["ls-files", "--others", "--exclude-standard"],
        )?;

        let mut sections: Vec<String> = Vec::new();

        if !staged.trim().is_empty() {
            sections.push(format!("=== STAGED DIFF ===\n{}", staged.trim_end()));
        }

        if !unstaged.trim().is_empty() {
            sections.push(format!("=== UNSTAGED DIFF ===\n{}", unstaged.trim_end()));
        }

        let untracked_files: Vec<&str> = untracked_raw
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect();

        if !untracked_files.is_empty() {
            let mut block = String::from("=== UNTRACKED FILES ===\n");
            for rel_path in untracked_files {
                block.push_str(&format!("? {rel_path}\n"));
                let full_path = worktree_path.join(rel_path);
                if let Ok(bytes) = fs::read(&full_path)
                    && bytes.len() <= MAX_UNTRACKED_PREVIEW_BYTES
                    && let Ok(text) = std::str::from_utf8(&bytes)
                {
                    block.push_str(&format!("--- /dev/null\n+++ b/{rel_path}\n"));
                    for line in text.lines() {
                        block.push('+');
                        block.push_str(line);
                        block.push('\n');
                    }
                }
            }
            sections.push(block.trim_end().to_string());
        }

        let combined = sections.join("\n\n");
        let redacted = redact_secrets(&combined);

        Ok(Artifact::new(
            lease.run_id.clone(),
            ArtifactKind::Diff,
            redacted,
        ))
    }

    /// Releases an active worktree lease by running `git worktree remove` (with
    /// `--force` only when `force_cleanup` is true), pruning stale worktree metadata,
    /// and removing the lease from active tracking.
    pub fn release_lease(&self, lease_id: &str, force_cleanup: bool) -> Result<()> {
        let record = {
            let guard = self.active_leases.lock().expect("lease mutex poisoned");
            guard
                .get(lease_id)
                .cloned()
                .ok_or_else(|| WorkspaceError::LeaseNotFound(lease_id.to_string()))?
        };

        let worktree_path = Path::new(&record.lease.path);
        if worktree_path.exists() {
            let mut args = vec!["worktree", "remove"];
            if force_cleanup {
                args.push("--force");
            }
            args.push(&record.lease.path);
            run_git(&record.repo_root, &args)?;
        }

        run_git(&record.repo_root, &["worktree", "prune"])?;

        let mut guard = self.active_leases.lock().expect("lease mutex poisoned");
        guard.remove(lease_id);

        Ok(())
    }

    /// Lists managed worktrees under the manager's root for `repo_root` and safely
    /// removes any abandoned worktree whose run ID is not in `active_run_ids`.
    pub fn cleanup_abandoned(
        &self,
        repo_root: impl AsRef<Path>,
        active_run_ids: &[String],
    ) -> Result<Vec<PathBuf>> {
        let repo_root = repo_root.as_ref();
        ensure_git_repo(repo_root)?;

        let managed_root = strip_windows_verbatim_prefix(&self.managed_root(repo_root));
        let managed_root_key = normalize_path_key(&managed_root);
        let active_set: HashSet<&str> = active_run_ids.iter().map(String::as_str).collect();

        let mut candidates: Vec<(String, PathBuf)> = Vec::new();
        let mut seen_keys: HashSet<String> = HashSet::new();

        // 1. Discover worktrees registered in Git metadata under `managed_root`.
        let porcelain = run_git(repo_root, &["worktree", "list", "--porcelain"])?;
        for line in porcelain.lines() {
            if let Some(raw_path) = line.strip_prefix("worktree ") {
                let candidate = strip_windows_verbatim_prefix(Path::new(raw_path.trim()));
                let key = normalize_path_key(&candidate);
                if is_direct_child_key(&managed_root_key, &key)
                    && let Some(name) = candidate.file_name().and_then(|n| n.to_str())
                    && seen_keys.insert(key)
                {
                    candidates.push((name.to_string(), candidate));
                }
            }
        }

        // 2. Discover any leftover directories directly under `managed_root`.
        if managed_root.exists() {
            for entry in fs::read_dir(&managed_root)? {
                let entry = entry?;
                let path = strip_windows_verbatim_prefix(&entry.path());
                if path.is_dir()
                    && let Some(name) = path.file_name().and_then(|n| n.to_str())
                {
                    let key = normalize_path_key(&path);
                    if seen_keys.insert(key) {
                        candidates.push((name.to_string(), path));
                    }
                }
            }
        }

        let mut cleaned: Vec<PathBuf> = Vec::new();
        for (run_id, path) in candidates {
            if active_set.contains(run_id.as_str()) {
                continue;
            }

            let path_str = path.to_string_lossy().into_owned();
            // Try `git worktree remove --force`; if Git no longer tracks this directory,
            // fall back to removing the directory from disk directly.
            let _ = run_git(repo_root, &["worktree", "remove", "--force", &path_str]);
            if path.exists() {
                fs::remove_dir_all(&path)?;
            }

            let target_key = normalize_path_key(&path);
            {
                let mut guard = self.active_leases.lock().expect("lease mutex poisoned");
                guard.retain(|_, rec| {
                    rec.normalized_path != target_key && rec.lease.run_id != run_id
                });
            }

            cleaned.push(path);
        }

        run_git(repo_root, &["worktree", "prune"])?;

        Ok(cleaned)
    }

    /// Returns a snapshot of all currently active worktree leases.
    pub fn active_leases(&self) -> Vec<WorktreeLease> {
        let guard = self.active_leases.lock().expect("lease mutex poisoned");
        guard.values().map(|rec| rec.lease.clone()).collect()
    }

    /// Looks up a currently active lease by its ID.
    pub fn get_lease(&self, lease_id: &str) -> Option<WorktreeLease> {
        let guard = self.active_leases.lock().expect("lease mutex poisoned");
        guard.get(lease_id).map(|rec| rec.lease.clone())
    }
}

fn ensure_git_repo(repo_root: &Path) -> Result<()> {
    if !repo_root.exists() {
        return Err(WorkspaceError::NotAGitRepository(repo_root.to_path_buf()));
    }
    match run_git(repo_root, &["rev-parse", "--is-inside-work-tree"]) {
        Ok(out) if out.trim() == "true" => Ok(()),
        _ => Err(WorkspaceError::NotAGitRepository(repo_root.to_path_buf())),
    }
}

fn run_git(cwd: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git").arg("-C").arg(cwd).args(args).output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(WorkspaceError::GitCommandFailed {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
            exit_code: output.status.code(),
        })
    }
}

fn validate_identifier(field: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(WorkspaceError::InvalidInput(format!(
            "{field} must not be empty"
        )));
    }
    Ok(())
}

fn validate_path_segment(field: &str, value: &str) -> Result<()> {
    validate_identifier(field, value)?;
    if value == "."
        || value == ".."
        || value.contains('/')
        || value.contains('\\')
        || value.contains("..")
        || value.contains('\0')
    {
        return Err(WorkspaceError::InvalidInput(format!(
            "{field} contains forbidden path characters: '{value}'"
        )));
    }
    Ok(())
}

fn validate_branch_name(branch: &str) -> Result<()> {
    validate_identifier("branch_name", branch)?;
    if branch.starts_with('-')
        || branch.contains("..")
        || branch.chars().any(char::is_whitespace)
        || branch.contains('\\')
    {
        return Err(WorkspaceError::InvalidInput(format!(
            "invalid Git branch name: '{branch}'"
        )));
    }
    Ok(())
}

fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

fn normalize_path_key(path: &Path) -> String {
    let clean = strip_windows_verbatim_prefix(path);
    let mut s = clean.to_string_lossy().replace('\\', "/");
    while s.ends_with('/') && s.len() > 1 {
        s.pop();
    }
    if cfg!(windows) {
        s.to_ascii_lowercase()
    } else {
        s
    }
}

fn is_direct_child_key(parent_key: &str, child_key: &str) -> bool {
    let prefix = format!("{parent_key}/");
    if let Some(rest) = child_key.strip_prefix(&prefix) {
        !rest.is_empty() && !rest.contains('/')
    } else {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempGitRepo {
        root: PathBuf,
    }

    impl TempGitRepo {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("hexagents-ws-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).expect("create temp repo dir");
            run_git(&root, &["init"]).expect("git init");
            run_git(&root, &["config", "user.email", "test@hexagents.local"])
                .expect("git config email");
            run_git(&root, &["config", "user.name", "HexAgents Test"]).expect("git config name");
            fs::write(root.join("README.md"), "# HexAgents Test Repo\n").expect("write README");
            run_git(&root, &["add", "README.md"]).expect("git add");
            run_git(&root, &["commit", "-m", "chore: initial commit"]).expect("git commit");
            Self { root }
        }

        fn path(&self) -> &Path {
            &self.root
        }
    }

    impl Drop for TempGitRepo {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn concurrent_leases_isolate_file_writes() {
        let repo = TempGitRepo::new();
        let manager = GitWorktreeManager::new();

        let lease_a = manager
            .acquire_lease(repo.path(), "ws-1", "run-a", "hexagents/task-a")
            .expect("acquire lease A");
        let lease_b = manager
            .acquire_lease(repo.path(), "ws-1", "run-b", "hexagents/task-b")
            .expect("acquire lease B");

        assert_ne!(lease_a.path, lease_b.path);
        assert_ne!(lease_a.branch, lease_b.branch);

        let path_a = Path::new(&lease_a.path);
        let path_b = Path::new(&lease_b.path);
        assert!(path_a.exists());
        assert!(path_b.exists());

        fs::write(path_a.join("feature_a.txt"), "from agent A\n").expect("write A");
        fs::write(path_b.join("feature_b.txt"), "from agent B\n").expect("write B");

        // Changes stay strictly isolated between worktrees and the main repo.
        assert!(path_a.join("feature_a.txt").exists());
        assert!(!path_a.join("feature_b.txt").exists());
        assert!(path_b.join("feature_b.txt").exists());
        assert!(!path_b.join("feature_a.txt").exists());
        assert!(!repo.path().join("feature_a.txt").exists());
        assert!(!repo.path().join("feature_b.txt").exists());

        manager
            .release_lease(&lease_a.id, true)
            .expect("release lease A");
        manager
            .release_lease(&lease_b.id, true)
            .expect("release lease B");
        assert!(!path_a.exists());
        assert!(!path_b.exists());
        assert!(manager.active_leases().is_empty());
    }

    #[test]
    fn rejects_overlapping_lease_on_run_branch_or_path() {
        let repo = TempGitRepo::new();
        let manager = GitWorktreeManager::new();

        let lease = manager
            .acquire_lease(repo.path(), "ws-1", "run-dup", "hexagents/branch-1")
            .expect("initial lease");

        // Overlapping run_id
        let err_run = manager
            .acquire_lease(repo.path(), "ws-1", "run-dup", "hexagents/branch-2")
            .expect_err("duplicate run_id must fail");
        assert!(matches!(err_run, WorkspaceError::LeaseConflict(_)));

        // Overlapping branch_name
        let err_branch = manager
            .acquire_lease(repo.path(), "ws-1", "run-other", "hexagents/branch-1")
            .expect_err("duplicate branch_name must fail");
        assert!(matches!(err_branch, WorkspaceError::LeaseConflict(_)));

        // Release and verify clean removal
        manager
            .release_lease(&lease.id, true)
            .expect("release lease");
    }

    #[test]
    fn capture_diff_returns_redacted_diff_artifact() {
        let repo = TempGitRepo::new();
        let manager = GitWorktreeManager::new();

        let lease = manager
            .acquire_lease(repo.path(), "ws-1", "run-diff", "hexagents/diff-branch")
            .expect("acquire lease");

        let wt_path = Path::new(&lease.path);
        // Modify tracked file (unstaged) with a secret token.
        fs::write(
            wt_path.join("README.md"),
            "# HexAgents Test Repo\nOPENAI_API_KEY=sk-proj-secret1234567890abcdef\n",
        )
        .expect("modify README");
        // Create an untracked file containing a GitHub token.
        fs::write(
            wt_path.join("notes.txt"),
            "token=ghp_0123456789abcdef0123456789abcdef0123\nhello isolated world\n",
        )
        .expect("write untracked file");

        let artifact = manager.capture_diff(&lease).expect("capture diff");
        assert_eq!(artifact.run_id, "run-diff");
        assert_eq!(artifact.kind, ArtifactKind::Diff);
        assert!(artifact.content.contains("README.md"));
        assert!(artifact.content.contains("notes.txt"));
        assert!(artifact.content.contains("hello isolated world"));
        assert!(artifact.content.contains("[REDACTED]"));
        assert!(!artifact.content.contains("sk-proj-secret1234567890abcdef"));
        assert!(
            !artifact
                .content
                .contains("ghp_0123456789abcdef0123456789abcdef0123")
        );

        manager
            .release_lease(&lease.id, true)
            .expect("release lease");
    }

    #[test]
    fn cleanup_abandoned_removes_inactive_worktrees_and_preserves_active() {
        let repo = TempGitRepo::new();
        let manager = GitWorktreeManager::new();

        let active_lease = manager
            .acquire_lease(repo.path(), "ws-1", "run-active", "hexagents/active")
            .expect("acquire active lease");
        let abandoned_lease = manager
            .acquire_lease(repo.path(), "ws-1", "run-stale", "hexagents/stale")
            .expect("acquire stale lease");

        let cleaned = manager
            .cleanup_abandoned(repo.path(), &["run-active".to_string()])
            .expect("cleanup abandoned");

        assert_eq!(cleaned.len(), 1);
        assert!(Path::new(&active_lease.path).exists());
        assert!(!Path::new(&abandoned_lease.path).exists());
        assert_eq!(manager.active_leases().len(), 1);
        assert_eq!(manager.active_leases()[0].run_id, "run-active");

        manager
            .release_lease(&active_lease.id, true)
            .expect("release active lease");
    }
}

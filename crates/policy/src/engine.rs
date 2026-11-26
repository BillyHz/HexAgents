use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::PolicyError;

/// Category of protected action requiring explicit human approval.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProtectedActionKind {
    DestructiveGit,
    PackagePublish,
    RemoteExecution,
    PrivilegeEscalation,
    Custom(String),
}

impl ProtectedActionKind {
    pub fn as_str(&self) -> &str {
        match self {
            Self::DestructiveGit => "destructive_git",
            Self::PackagePublish => "package_publish",
            Self::RemoteExecution => "remote_execution",
            Self::PrivilegeEscalation => "privilege_escalation",
            Self::Custom(name) => name.as_str(),
        }
    }
}

/// Classification produced by [`PolicyEngine::evaluate_command`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum CommandDecision {
    Allow,
    RequireApproval {
        action: ProtectedActionKind,
        reason: String,
    },
    Deny {
        reason: String,
    },
}

/// Discrete permission that an adapter may declare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AdapterPermission {
    ReadWorkspace,
    WriteWorkspace,
    ExecuteShell,
    GitRead,
    GitWrite,
    NetworkAccess,
    SecretAccess,
}

impl AdapterPermission {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ReadWorkspace => "read_workspace",
            Self::WriteWorkspace => "write_workspace",
            Self::ExecuteShell => "execute_shell",
            Self::GitRead => "git_read",
            Self::GitWrite => "git_write",
            Self::NetworkAccess => "network_access",
            Self::SecretAccess => "secret_access",
        }
    }

    pub fn is_privileged(&self) -> bool {
        matches!(
            self,
            Self::WriteWorkspace
                | Self::ExecuteShell
                | Self::GitWrite
                | Self::NetworkAccess
                | Self::SecretAccess
        )
    }
}

/// Declared permissions and trust boundary for an agent adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterPermissions {
    pub adapter_key: String,
    pub trusted: bool,
    pub declared: BTreeSet<AdapterPermission>,
}

impl AdapterPermissions {
    /// Creates a trusted adapter permission declaration.
    pub fn trusted(
        adapter_key: impl Into<String>,
        declared: impl IntoIterator<Item = AdapterPermission>,
    ) -> Self {
        Self {
            adapter_key: adapter_key.into(),
            trusted: true,
            declared: declared.into_iter().collect(),
        }
    }

    /// Creates an untrusted adapter permission declaration (cannot perform privileged actions).
    pub fn untrusted(
        adapter_key: impl Into<String>,
        declared: impl IntoIterator<Item = AdapterPermission>,
    ) -> Self {
        Self {
            adapter_key: adapter_key.into(),
            trusted: false,
            declared: declared.into_iter().collect(),
        }
    }
}

/// Stateless security policy evaluator enforcing workspace confinement, command
/// classification, injection detection, and adapter permission boundaries.
#[derive(Debug, Default, Clone, Copy)]
pub struct PolicyEngine;

impl PolicyEngine {
    pub const fn new() -> Self {
        Self
    }

    /// Ensures `candidate_path` resolves strictly within `workspace_root`.
    ///
    /// Rejects:
    /// - Path traversal (`..`) above `workspace_root` (both `/` and `\` separators).
    /// - Cross-drive or UNC prefix escapes on Windows (e.g., `D:\...`, `\\server\share`).
    /// - Absolute paths outside `workspace_root`.
    /// - Symlinks on disk that resolve outside `workspace_root`.
    pub fn validate_path_within(
        &self,
        workspace_root: &Path,
        candidate_path: &Path,
    ) -> Result<PathBuf, PolicyError> {
        let root_str = workspace_root.display().to_string();
        let cand_str = candidate_path.display().to_string();

        if cand_str.contains('\0') {
            return Err(PolicyError::PathEscape {
                workspace_root: root_str,
                candidate: cand_str,
                reason: "path contains NUL byte".to_string(),
            });
        }

        // Guard against Windows UNC paths and cross-drive escapes explicitly, even
        // when tests run on non-Windows hosts or mix slash styles.
        if cand_str.starts_with(r"\\") || cand_str.starts_with("//") {
            return Err(PolicyError::PathEscape {
                workspace_root: root_str,
                candidate: cand_str,
                reason: "UNC or network path is not allowed".to_string(),
            });
        }

        let canonical_root = resolve_canonical_or_lexical(workspace_root);
        let root_drive = extract_windows_drive(&canonical_root.display().to_string());
        let cand_drive = extract_windows_drive(&cand_str);

        if let (Some(rd), Some(cd)) = (root_drive, cand_drive)
            && !rd.eq_ignore_ascii_case(&cd)
        {
            return Err(PolicyError::PathEscape {
                workspace_root: root_str,
                candidate: cand_str,
                reason: format!("cross-drive path escape ({cd}: != {rd}:)"),
            });
        }

        // Join relative candidates onto the workspace root; preserve absolute candidates for check.
        let joined = if candidate_path.is_absolute()
            || cand_str.starts_with('/')
            || cand_str.starts_with('\\')
            || cand_drive.is_some()
        {
            normalize_mixed_separators(candidate_path)
        } else {
            canonical_root.join(normalize_mixed_separators(candidate_path))
        };

        let normalized_candidate = resolve_canonical_or_lexical(&joined);

        let norm_root_cmp = strip_verbatim_prefix(&canonical_root);
        let norm_cand_cmp = strip_verbatim_prefix(&normalized_candidate);

        if !paths_within(&norm_root_cmp, &norm_cand_cmp) {
            return Err(PolicyError::PathEscape {
                workspace_root: root_str,
                candidate: cand_str,
                reason: format!(
                    "resolved path '{}' is outside workspace root '{}'",
                    norm_cand_cmp.display(),
                    norm_root_cmp.display()
                ),
            });
        }

        Ok(norm_cand_cmp)
    }

    /// Evaluates a structured command and argument vector against HexAgents policy.
    ///
    /// Rejects shell metacharacter injection with [`PolicyError::CommandInjection`],
    /// denies catastrophic commands, and gates destructive Git, publishing, remote
    /// execution, and privilege escalation behind explicit human approval.
    pub fn evaluate_command(
        &self,
        cmd: &str,
        args: &[&str],
    ) -> Result<CommandDecision, PolicyError> {
        let trimmed_cmd = cmd.trim();
        if trimmed_cmd.is_empty() {
            return Ok(CommandDecision::Deny {
                reason: "empty command is not allowed".to_string(),
            });
        }

        check_injection(trimmed_cmd)?;
        for arg in args {
            check_injection(arg)?;
        }

        // Extract basename of command (handles `/usr/bin/git` or `C:\...\git.exe`).
        let base_cmd = trimmed_cmd
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(trimmed_cmd)
            .to_ascii_lowercase();
        let base_cmd = base_cmd.strip_suffix(".exe").unwrap_or(&base_cmd);

        // Privilege escalation
        if matches!(base_cmd, "sudo" | "su" | "runas" | "doas" | "pkexec") {
            return Ok(CommandDecision::RequireApproval {
                action: ProtectedActionKind::PrivilegeEscalation,
                reason: format!("command '{base_cmd}' requests elevated privileges"),
            });
        }

        // Remote execution / transfer
        if matches!(base_cmd, "ssh" | "scp" | "sftp")
            || (base_cmd == "rsync" && args.iter().any(|a| a.contains(':')))
        {
            return Ok(CommandDecision::RequireApproval {
                action: ProtectedActionKind::RemoteExecution,
                reason: format!("command '{base_cmd}' performs remote execution or transfer"),
            });
        }

        // Catastrophic disk/root destruction
        if base_cmd == "mkfs" || base_cmd.starts_with("mkfs.") {
            return Ok(CommandDecision::Deny {
                reason: "filesystem formatting commands are denied".to_string(),
            });
        }
        if base_cmd == "rm" && is_catastrophic_rm(args) {
            return Ok(CommandDecision::Deny {
                reason: "recursive deletion of root or filesystem anchor is denied".to_string(),
            });
        }

        // Destructive Git operations
        if base_cmd == "git" {
            return Ok(classify_git_command(args));
        }

        // Package / release publishing
        if let Some(reason) = classify_publish_command(base_cmd, args) {
            return Ok(CommandDecision::RequireApproval {
                action: ProtectedActionKind::PackagePublish,
                reason,
            });
        }

        Ok(CommandDecision::Allow)
    }

    /// Enforces adapter permission declarations and trust boundaries.
    ///
    /// Security invariants:
    /// - `AdapterPermission::SecretAccess` is ALWAYS denied.
    /// - Untrusted adapters are NEVER granted privileged permissions.
    /// - Even trusted adapters must explicitly declare the requested permission.
    pub fn verify_adapter_permission(
        &self,
        perms: &AdapterPermissions,
        requested: AdapterPermission,
    ) -> Result<(), PolicyError> {
        if requested == AdapterPermission::SecretAccess {
            return Err(PolicyError::PermissionDenied {
                adapter_key: perms.adapter_key.clone(),
                permission: requested.as_str().to_string(),
            });
        }

        if !perms.trusted && requested.is_privileged() {
            return Err(PolicyError::PermissionDenied {
                adapter_key: perms.adapter_key.clone(),
                permission: requested.as_str().to_string(),
            });
        }

        if !perms.declared.contains(&requested) {
            return Err(PolicyError::PermissionDenied {
                adapter_key: perms.adapter_key.clone(),
                permission: requested.as_str().to_string(),
            });
        }

        Ok(())
    }
}

fn check_injection(token: &str) -> Result<(), PolicyError> {
    if token.contains('\0') || token.contains('\n') || token.contains('\r') {
        return Err(PolicyError::CommandInjection {
            token: "control character".to_string(),
        });
    }
    for meta in ["&&", "||", "$(", ";", "`", "|"] {
        if token.contains(meta) {
            return Err(PolicyError::CommandInjection {
                token: meta.to_string(),
            });
        }
    }
    Ok(())
}

fn is_catastrophic_rm(args: &[&str]) -> bool {
    let mut recursive = false;
    let mut targets_root = false;
    for arg in args {
        let trimmed = arg.trim();
        if trimmed == "-r"
            || trimmed == "-R"
            || trimmed == "--recursive"
            || (trimmed.starts_with('-')
                && !trimmed.starts_with("--")
                && (trimmed.contains('r') || trimmed.contains('R')))
        {
            recursive = true;
        }
        if matches!(trimmed, "/" | "/*" | r"\" | r"C:\" | r"C:/") {
            targets_root = true;
        }
    }
    recursive && targets_root
}

fn classify_git_command(args: &[&str]) -> CommandDecision {
    // Skip leading global flags like `-C <path>` or `--no-pager`.
    let mut idx = 0;
    while idx < args.len() {
        let a = args[idx];
        if matches!(a, "-C" | "-c" | "--git-dir" | "--work-tree") {
            idx += 2;
        } else if a.starts_with('-') {
            idx += 1;
        } else {
            break;
        }
    }

    let Some(&subcmd) = args.get(idx) else {
        return CommandDecision::Allow;
    };
    let rest = &args[idx + 1..];

    match subcmd {
        "push" => {
            let is_force = rest.iter().any(|a| {
                matches!(
                    *a,
                    "-f" | "--force" | "--force-with-lease" | "--force-if-includes"
                ) || a.starts_with("--force-with-lease=")
            });
            if is_force {
                CommandDecision::RequireApproval {
                    action: ProtectedActionKind::DestructiveGit,
                    reason: "git push --force can rewrite remote history".to_string(),
                }
            } else {
                CommandDecision::Allow
            }
        }
        "reset" => {
            if rest.contains(&"--hard") {
                CommandDecision::RequireApproval {
                    action: ProtectedActionKind::DestructiveGit,
                    reason: "git reset --hard discards uncommitted work".to_string(),
                }
            } else {
                CommandDecision::Allow
            }
        }
        "clean" => {
            let is_force = rest.iter().any(|a| {
                *a == "--force" || (a.starts_with('-') && !a.starts_with("--") && a.contains('f'))
            });
            if is_force {
                CommandDecision::RequireApproval {
                    action: ProtectedActionKind::DestructiveGit,
                    reason: "git clean -f permanently deletes untracked files".to_string(),
                }
            } else {
                CommandDecision::Allow
            }
        }
        "branch" => {
            if rest.contains(&"-D") {
                CommandDecision::RequireApproval {
                    action: ProtectedActionKind::DestructiveGit,
                    reason: "git branch -D force-deletes a branch regardless of merge status"
                        .to_string(),
                }
            } else {
                CommandDecision::Allow
            }
        }
        _ => CommandDecision::Allow,
    }
}

fn classify_publish_command(base_cmd: &str, args: &[&str]) -> Option<String> {
    let first = args.first().copied().unwrap_or("");
    match (base_cmd, first) {
        ("npm" | "pnpm" | "yarn", "publish") => Some(format!(
            "{base_cmd} publish publishes a package to a registry"
        )),
        ("cargo", "publish") => Some("cargo publish publishes a crate to crates.io".to_string()),
        ("gh", "release") => Some("gh release creates or modifies a public release".to_string()),
        ("twine", "upload") => Some("twine upload publishes a Python package".to_string()),
        _ => None,
    }
}

fn extract_windows_drive(raw: &str) -> Option<char> {
    let trimmed = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        Some((bytes[0] as char).to_ascii_uppercase())
    } else {
        None
    }
}

fn normalize_mixed_separators(path: &Path) -> PathBuf {
    let raw = path.display().to_string();
    #[cfg(not(windows))]
    {
        if raw.contains('\\') {
            return PathBuf::from(raw.replace('\\', "/"));
        }
    }
    PathBuf::from(raw)
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let raw = path.display().to_string();
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        PathBuf::from(stripped)
    } else {
        path.to_path_buf()
    }
}

/// Resolves symlinks for the longest existing ancestor and lexically normalizes
/// any remaining segments so both existing and non-existing paths are checked.
fn resolve_canonical_or_lexical(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }

    // Walk up until we find an existing ancestor to canonicalize (catches symlink escapes).
    let mut existing = path.to_path_buf();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    while !existing.exists() {
        if let Some(name) = existing.file_name() {
            tail.push(name.to_os_string());
        } else {
            break;
        }
        if !existing.pop() {
            break;
        }
    }

    let base = if existing.exists() {
        std::fs::canonicalize(&existing).unwrap_or(existing)
    } else {
        lexical_normalize(path)
    };

    if tail.is_empty() {
        return lexical_normalize(&base);
    }

    let mut rebuilt = base;
    for part in tail.into_iter().rev() {
        rebuilt.push(part);
    }
    lexical_normalize(&rebuilt)
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Prefix(prefix) => out.push(prefix.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

fn paths_within(root: &Path, candidate: &Path) -> bool {
    #[cfg(windows)]
    {
        let r_comps: Vec<String> = root
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        let c_comps: Vec<String> = candidate
            .components()
            .map(|c| c.as_os_str().to_string_lossy().to_ascii_lowercase())
            .collect();
        c_comps.len() >= r_comps.len() && c_comps[..r_comps.len()] == r_comps[..]
    }
    #[cfg(not(windows))]
    {
        candidate.starts_with(root)
    }
}

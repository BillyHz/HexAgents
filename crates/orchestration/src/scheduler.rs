use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use chrono::Utc;
use hexagents_domain::{
    Artifact, Event, Run, RunStatus, TaskStatus, WorktreeLease, redact_json_value, redact_secrets,
};
use hexagents_workspace::GitWorktreeManager;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::error::{OrchestrationError, Result};
use crate::graph::{GraphTask, TaskGraph};

/// Object-safe boxed future type returned by [`TaskExecutor::execute`].
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Execution context passed to a [`TaskExecutor`] for a single scheduled task run.
#[derive(Debug, Clone)]
pub struct TaskExecutionContext {
    pub workspace_id: String,
    pub run_id: String,
    pub task: GraphTask,
    /// Directory where the task should execute: the isolated worktree path for
    /// writing tasks, or the repository root for non-writing tasks.
    pub working_dir: PathBuf,
    /// Active exclusive worktree lease when `task.writes_code` is `true`.
    pub lease: Option<WorktreeLease>,
}

/// Successful execution output returned by a [`TaskExecutor`].
#[derive(Debug, Clone, Default)]
pub struct TaskExecutionOutput {
    pub summary: String,
    pub artifacts: Vec<Artifact>,
}

/// Pluggable async executor for orchestrated tasks.
///
/// Unit tests implement this deterministically without live LLMs; production
/// daemons wire it to `HerdrClient` and `AgentAdapter`.
pub trait TaskExecutor: Send + Sync {
    fn execute<'a>(
        &'a self,
        ctx: TaskExecutionContext,
    ) -> BoxFuture<'a, std::result::Result<TaskExecutionOutput, String>>;
}

/// Complete audit and execution report produced by [`BoundedScheduler::execute`].
#[derive(Debug, Clone)]
pub struct ScheduleReport {
    pub task_statuses: HashMap<String, TaskStatus>,
    pub runs: HashMap<String, Run>,
    pub artifacts: Vec<Artifact>,
    pub events: Vec<Event>,
}

impl ScheduleReport {
    /// Returns `true` if every task in the graph completed successfully.
    pub fn all_succeeded(&self) -> bool {
        self.task_statuses
            .values()
            .all(|status| *status == TaskStatus::Completed)
    }

    /// Returns the terminal status for a given task ID.
    pub fn status_of(&self, task_id: &str) -> Option<TaskStatus> {
        self.task_statuses.get(task_id).copied()
    }

    /// Returns all artifacts captured for the run associated with `task_id`.
    pub fn artifacts_for_task(&self, task_id: &str) -> Vec<&Artifact> {
        let Some(run) = self.runs.get(task_id) else {
            return Vec::new();
        };
        self.artifacts
            .iter()
            .filter(|art| art.run_id == run.id)
            .collect()
    }
}

struct TaskCompletion {
    task_id: String,
    run_id: String,
    is_seam_check: bool,
    lease: Option<WorktreeLease>,
    outcome: std::result::Result<TaskExecutionOutput, String>,
    diff_artifact: Option<Artifact>,
    release_error: Option<String>,
}

/// Concurrency-bounded DAG scheduler that manages exclusive Git worktree leases,
/// captures redacted diff artifacts, records ordered audit events, and propagates
/// upstream failures safely to downstream dependents.
#[derive(Debug, Clone)]
pub struct BoundedScheduler {
    max_parallelism: usize,
    worktree_manager: Arc<GitWorktreeManager>,
}

impl BoundedScheduler {
    /// Creates a scheduler enforcing at most `max_parallelism` concurrent tasks.
    pub fn new(max_parallelism: usize, worktree_manager: Arc<GitWorktreeManager>) -> Result<Self> {
        if max_parallelism == 0 {
            return Err(OrchestrationError::InvalidParallelism(0));
        }
        Ok(Self {
            max_parallelism,
            worktree_manager,
        })
    }

    /// Returns the configured maximum concurrency limit.
    pub fn max_parallelism(&self) -> usize {
        self.max_parallelism
    }

    /// Executes all tasks in `graph` respecting dependency order and `max_parallelism`.
    pub async fn execute(
        &self,
        workspace_id: impl Into<String>,
        repo_root: impl AsRef<Path>,
        graph: &TaskGraph,
        executor: Arc<dyn TaskExecutor>,
    ) -> Result<ScheduleReport> {
        graph.validate()?;

        let workspace_id = workspace_id.into();
        let repo_root = repo_root.as_ref().to_path_buf();

        let mut statuses: HashMap<String, TaskStatus> = graph
            .tasks()
            .map(|t| (t.id.clone(), TaskStatus::Pending))
            .collect();
        let mut runs: HashMap<String, Run> = HashMap::new();
        let mut artifacts: Vec<Artifact> = Vec::new();
        let mut events: Vec<Event> = Vec::new();
        let mut next_seq: i64 = 1;

        let semaphore = Arc::new(Semaphore::new(self.max_parallelism));
        let mut join_set: JoinSet<TaskCompletion> = JoinSet::new();
        let mut in_flight: usize = 0;

        loop {
            // 1. Propagate upstream failures/cancellations to any pending downstream tasks.
            let newly_cancelled = collect_blocked_by_failure(graph, &statuses);
            for (task_id, failed_dep) in newly_cancelled {
                statuses.insert(task_id.clone(), TaskStatus::Cancelled);
                push_event(
                    &mut events,
                    &mut next_seq,
                    Some(&workspace_id),
                    None,
                    "task.cancelled",
                    json!({
                        "task_id": task_id,
                        "reason": format!("upstream dependency '{failed_dep}' did not complete"),
                    }),
                );
            }

            // 2. Schedule ready tasks while concurrency budget allows.
            let ready = graph.ready_tasks(&statuses);
            for task_id in ready {
                if in_flight >= self.max_parallelism {
                    break;
                }

                let task = graph
                    .get(&task_id)
                    .expect("ready task exists in graph")
                    .clone();
                let mut run = Run::new(
                    workspace_id.clone(),
                    Some(task.id.clone()),
                    "orchestrator",
                    task.prompt.clone(),
                );
                let run_id = run.id.clone();

                statuses.insert(task.id.clone(), TaskStatus::InProgress);
                push_event(
                    &mut events,
                    &mut next_seq,
                    Some(&workspace_id),
                    Some(&run_id),
                    "task.scheduled",
                    json!({
                        "task_id": task.id,
                        "writes_code": task.writes_code,
                        "is_seam_check": task.is_seam_check,
                    }),
                );

                // Acquire an exclusive worktree lease for code-writing tasks before launch.
                let lease = if task.writes_code {
                    let branch_name =
                        format!("hexagents/{}-{}", sanitize_branch_segment(&task.id), run_id);
                    let manager = Arc::clone(&self.worktree_manager);
                    let repo_clone = repo_root.clone();
                    let ws_clone = workspace_id.clone();
                    let run_clone = run_id.clone();
                    let branch_clone = branch_name.clone();

                    let lease_res = tokio::task::spawn_blocking(move || {
                        manager.acquire_lease(&repo_clone, ws_clone, run_clone, branch_clone)
                    })
                    .await;

                    match lease_res {
                        Ok(Ok(acquired)) => {
                            push_event(
                                &mut events,
                                &mut next_seq,
                                Some(&workspace_id),
                                Some(&run_id),
                                "worktree.acquired",
                                json!({
                                    "task_id": task.id,
                                    "lease_id": acquired.id,
                                    "path": acquired.path,
                                    "branch": acquired.branch,
                                }),
                            );
                            Some(acquired)
                        }
                        Ok(Err(err)) => {
                            let msg = redact_secrets(&err.to_string());
                            run.status = RunStatus::Failed;
                            run.finished_at = Some(Utc::now());
                            run.error_message = Some(msg.clone());
                            runs.insert(task.id.clone(), run);
                            statuses.insert(task.id.clone(), TaskStatus::Failed);
                            push_event(
                                &mut events,
                                &mut next_seq,
                                Some(&workspace_id),
                                Some(&run_id),
                                "task.failed",
                                json!({
                                    "task_id": task.id,
                                    "error": msg,
                                }),
                            );
                            continue;
                        }
                        Err(join_err) => {
                            let msg = redact_secrets(&format!(
                                "worktree acquisition task panicked: {join_err}"
                            ));
                            run.status = RunStatus::Failed;
                            run.finished_at = Some(Utc::now());
                            run.error_message = Some(msg.clone());
                            runs.insert(task.id.clone(), run);
                            statuses.insert(task.id.clone(), TaskStatus::Failed);
                            push_event(
                                &mut events,
                                &mut next_seq,
                                Some(&workspace_id),
                                Some(&run_id),
                                "task.failed",
                                json!({
                                    "task_id": task.id,
                                    "error": msg,
                                }),
                            );
                            continue;
                        }
                    }
                } else {
                    None
                };

                runs.insert(task.id.clone(), run);

                let permit = Arc::clone(&semaphore)
                    .acquire_owned()
                    .await
                    .expect("scheduler semaphore closed unexpectedly");

                let working_dir = lease
                    .as_ref()
                    .map(|l| PathBuf::from(&l.path))
                    .unwrap_or_else(|| repo_root.clone());

                let ctx = TaskExecutionContext {
                    workspace_id: workspace_id.clone(),
                    run_id: run_id.clone(),
                    task: task.clone(),
                    working_dir,
                    lease: lease.clone(),
                };

                let exec = Arc::clone(&executor);
                let manager = Arc::clone(&self.worktree_manager);

                in_flight += 1;
                join_set.spawn(async move {
                    let _permit = permit;
                    let outcome = exec.execute(ctx).await;

                    let mut diff_artifact = None;
                    let mut release_error = None;

                    if let Some(ref active_lease) = lease {
                        // Capture diff before releasing the worktree on successful completion.
                        if outcome.is_ok() {
                            let mgr_diff = Arc::clone(&manager);
                            let lease_for_diff = active_lease.clone();
                            if let Ok(Ok(artifact)) = tokio::task::spawn_blocking(move || {
                                mgr_diff.capture_diff(&lease_for_diff)
                            })
                            .await
                            {
                                diff_artifact = Some(artifact);
                            }
                        }

                        // Always release the worktree lease on completion or failure.
                        let mgr_rel = Arc::clone(&manager);
                        let lease_id = active_lease.id.clone();
                        match tokio::task::spawn_blocking(move || {
                            mgr_rel.release_lease(&lease_id, true)
                        })
                        .await
                        {
                            Ok(Ok(())) => {}
                            Ok(Err(err)) => release_error = Some(err.to_string()),
                            Err(join_err) => {
                                release_error =
                                    Some(format!("worktree release panicked: {join_err}"))
                            }
                        }
                    }

                    TaskCompletion {
                        task_id: task.id,
                        run_id,
                        is_seam_check: task.is_seam_check,
                        lease,
                        outcome,
                        diff_artifact,
                        release_error,
                    }
                });
            }

            // 3. If no tasks are currently running, check if any newly cancelled tasks remain
            //    or if scheduling is completely finished.
            if in_flight == 0 {
                let remaining_cancelled = collect_blocked_by_failure(graph, &statuses);
                if remaining_cancelled.is_empty() {
                    break;
                }
                continue;
            }

            // 4. Await the next task completion and record ordered domain events.
            if let Some(joined) = join_set.join_next().await {
                in_flight -= 1;

                match joined {
                    Ok(completion) => {
                        if let Some(diff) = completion.diff_artifact {
                            artifacts.push(diff);
                        }

                        match completion.outcome {
                            Ok(output) => {
                                statuses.insert(completion.task_id.clone(), TaskStatus::Completed);
                                if let Some(run) = runs.get_mut(&completion.task_id) {
                                    run.status = RunStatus::Completed;
                                    run.finished_at = Some(Utc::now());
                                }
                                artifacts.extend(output.artifacts);

                                push_event(
                                    &mut events,
                                    &mut next_seq,
                                    Some(&workspace_id),
                                    Some(&completion.run_id),
                                    "task.completed",
                                    json!({
                                        "task_id": completion.task_id,
                                        "summary": output.summary,
                                    }),
                                );

                                if completion.is_seam_check {
                                    push_event(
                                        &mut events,
                                        &mut next_seq,
                                        Some(&workspace_id),
                                        Some(&completion.run_id),
                                        "seam_check.completed",
                                        json!({
                                            "task_id": completion.task_id,
                                            "summary": output.summary,
                                        }),
                                    );
                                }
                            }
                            Err(err_msg) => {
                                let redacted = redact_secrets(&err_msg);
                                statuses.insert(completion.task_id.clone(), TaskStatus::Failed);
                                if let Some(run) = runs.get_mut(&completion.task_id) {
                                    run.status = RunStatus::Failed;
                                    run.finished_at = Some(Utc::now());
                                    run.error_message = Some(redacted.clone());
                                }
                                push_event(
                                    &mut events,
                                    &mut next_seq,
                                    Some(&workspace_id),
                                    Some(&completion.run_id),
                                    "task.failed",
                                    json!({
                                        "task_id": completion.task_id,
                                        "error": redacted,
                                    }),
                                );
                            }
                        }

                        if let Some(lease) = completion.lease {
                            push_event(
                                &mut events,
                                &mut next_seq,
                                Some(&workspace_id),
                                Some(&completion.run_id),
                                "worktree.released",
                                json!({
                                    "task_id": completion.task_id,
                                    "lease_id": lease.id,
                                    "path": lease.path,
                                    "branch": lease.branch,
                                    "release_error": completion.release_error,
                                }),
                            );
                        }
                    }
                    Err(join_err) => {
                        return Err(OrchestrationError::ExecutionFailed {
                            task_id: "unknown".to_string(),
                            message: format!("scheduled worker panicked: {join_err}"),
                        });
                    }
                }
            }
        }

        Ok(ScheduleReport {
            task_statuses: statuses,
            runs,
            artifacts,
            events,
        })
    }
}

/// Finds all pending tasks that have at least one failed or cancelled upstream dependency.
fn collect_blocked_by_failure(
    graph: &TaskGraph,
    statuses: &HashMap<String, TaskStatus>,
) -> Vec<(String, String)> {
    let mut blocked = Vec::new();
    for task in graph.tasks() {
        let current = statuses
            .get(&task.id)
            .copied()
            .unwrap_or(TaskStatus::Pending);
        if current != TaskStatus::Pending {
            continue;
        }
        if let Some(failed_dep) = task.depends_on.iter().find(|dep| {
            matches!(
                statuses.get(*dep).copied(),
                Some(TaskStatus::Failed | TaskStatus::Cancelled)
            )
        }) {
            blocked.push((task.id.clone(), failed_dep.clone()));
        }
    }
    blocked
}

fn push_event(
    events: &mut Vec<Event>,
    next_seq: &mut i64,
    workspace_id: Option<&str>,
    run_id: Option<&str>,
    kind: &str,
    payload: serde_json::Value,
) {
    let redacted_payload = redact_json_value(&payload);
    let mut event = Event::new(
        workspace_id.map(ToOwned::to_owned),
        run_id.map(ToOwned::to_owned),
        None,
        kind,
        &redacted_payload,
    );
    event.seq = *next_seq;
    *next_seq += 1;
    events.push(event);
}

fn sanitize_branch_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "task".to_string()
    } else {
        trimmed.to_string()
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use hexagents_domain::ArtifactKind;
    use uuid::Uuid;

    use super::*;
    use crate::graph::SEAM_CHECK_TASK_ID;

    struct TempGitRepo {
        root: PathBuf,
    }

    impl TempGitRepo {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("hexagents-orch-test-{}", Uuid::new_v4()));
            fs::create_dir_all(&root).expect("create temp repo dir");
            run_git(&root, &["init"]);
            run_git(&root, &["config", "user.email", "test@hexagents.local"]);
            run_git(&root, &["config", "user.name", "HexAgents Test"]);
            fs::write(root.join("README.md"), "# Orchestration Test Repo\n").expect("write README");
            run_git(&root, &["add", "README.md"]);
            run_git(&root, &["commit", "-m", "chore: initial commit"]);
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

    fn run_git(cwd: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(args)
            .status()
            .expect("spawn git");
        assert!(status.success(), "git {:?} failed", args);
    }

    struct ConcurrencyTrackingExecutor {
        in_flight: Arc<AtomicUsize>,
        max_observed: Arc<AtomicUsize>,
    }

    impl TaskExecutor for ConcurrencyTrackingExecutor {
        fn execute<'a>(
            &'a self,
            ctx: TaskExecutionContext,
        ) -> BoxFuture<'a, std::result::Result<TaskExecutionOutput, String>> {
            let in_flight = Arc::clone(&self.in_flight);
            let max_observed = Arc::clone(&self.max_observed);
            Box::pin(async move {
                let current = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                max_observed.fetch_max(current, Ordering::SeqCst);

                tokio::time::sleep(Duration::from_millis(40)).await;

                in_flight.fetch_sub(1, Ordering::SeqCst);
                Ok(TaskExecutionOutput {
                    summary: format!("completed {}", ctx.task.id),
                    artifacts: Vec::new(),
                })
            })
        }
    }

    struct IsolatedWriterExecutor;

    impl TaskExecutor for IsolatedWriterExecutor {
        fn execute<'a>(
            &'a self,
            ctx: TaskExecutionContext,
        ) -> BoxFuture<'a, std::result::Result<TaskExecutionOutput, String>> {
            Box::pin(async move {
                if ctx.task.writes_code {
                    let lease = ctx
                        .lease
                        .as_ref()
                        .expect("writing task must receive an exclusive worktree lease");
                    let target_file = ctx.working_dir.join(format!("{}.txt", ctx.task.id));
                    fs::write(
                        &target_file,
                        format!(
                            "written by {} on branch {}\nAPI_KEY=sk-proj-1234567890abcdef\n",
                            ctx.task.id, lease.branch
                        ),
                    )
                    .map_err(|e| e.to_string())?;

                    // Brief sleep to guarantee overlap between the two parallel writing tasks.
                    tokio::time::sleep(Duration::from_millis(30)).await;

                    // Verify the sibling task's file does NOT exist in this isolated worktree.
                    let sibling = if ctx.task.id == "writer-a" {
                        "writer-b.txt"
                    } else {
                        "writer-a.txt"
                    };
                    if ctx.working_dir.join(sibling).exists() {
                        return Err(format!("isolation breach: found {sibling} in worktree"));
                    }
                }

                Ok(TaskExecutionOutput {
                    summary: format!("ok: {}", ctx.task.id),
                    artifacts: Vec::new(),
                })
            })
        }
    }

    struct FailingUpstreamExecutor {
        fail_task_id: String,
    }

    impl TaskExecutor for FailingUpstreamExecutor {
        fn execute<'a>(
            &'a self,
            ctx: TaskExecutionContext,
        ) -> BoxFuture<'a, std::result::Result<TaskExecutionOutput, String>> {
            let fail_id = self.fail_task_id.clone();
            Box::pin(async move {
                if ctx.task.id == fail_id {
                    Err("boom: token=ghp_0123456789abcdef0123456789abcdef0123".to_string())
                } else {
                    Ok(TaskExecutionOutput {
                        summary: format!("succeeded {}", ctx.task.id),
                        artifacts: Vec::new(),
                    })
                }
            })
        }
    }

    #[test]
    fn scheduler_rejects_zero_parallelism() {
        let manager = Arc::new(GitWorktreeManager::new());
        let err = BoundedScheduler::new(0, manager).unwrap_err();
        assert!(matches!(err, OrchestrationError::InvalidParallelism(0)));
    }

    #[tokio::test]
    async fn enforces_bounded_max_parallelism_with_atomic_counter() {
        let repo = TempGitRepo::new();
        let manager = Arc::new(GitWorktreeManager::new());
        let scheduler = BoundedScheduler::new(2, manager).expect("valid scheduler");

        let mut graph = TaskGraph::new();
        for i in 0..6 {
            graph
                .add_task(GraphTask::new(
                    format!("t-{i}"),
                    format!("Task {i}"),
                    "Run work",
                ))
                .unwrap();
        }

        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_observed = Arc::new(AtomicUsize::new(0));
        let executor = Arc::new(ConcurrencyTrackingExecutor {
            in_flight: Arc::clone(&in_flight),
            max_observed: Arc::clone(&max_observed),
        });

        let report = scheduler
            .execute("ws-par", repo.path(), &graph, executor)
            .await
            .expect("execute graph");

        assert!(report.all_succeeded());
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);
        assert!(
            max_observed.load(Ordering::SeqCst) <= 2,
            "max concurrent tasks {} exceeded limit 2",
            max_observed.load(Ordering::SeqCst)
        );
        assert_eq!(
            max_observed.load(Ordering::SeqCst),
            2,
            "expected scheduler to utilize both concurrency slots"
        );
    }

    #[tokio::test]
    async fn parallel_writing_tasks_use_isolated_worktrees_then_run_seam_check() {
        let repo = TempGitRepo::new();
        let manager = Arc::new(GitWorktreeManager::new());
        let scheduler = BoundedScheduler::new(2, Arc::clone(&manager)).expect("valid scheduler");

        let mut graph = TaskGraph::new();
        graph
            .add_task(GraphTask::new("writer-a", "Writer A", "Implement A").writes_code(true))
            .unwrap();
        graph
            .add_task(GraphTask::new("writer-b", "Writer B", "Implement B").writes_code(true))
            .unwrap();
        let graph = graph.with_seam_check().expect("append seam check");

        assert!(graph.get(SEAM_CHECK_TASK_ID).is_some());

        let report = scheduler
            .execute(
                "ws-iso",
                repo.path(),
                &graph,
                Arc::new(IsolatedWriterExecutor),
            )
            .await
            .expect("execute parallel writers");

        assert!(report.all_succeeded());
        assert_eq!(report.status_of("writer-a"), Some(TaskStatus::Completed));
        assert_eq!(report.status_of("writer-b"), Some(TaskStatus::Completed));
        assert_eq!(
            report.status_of(SEAM_CHECK_TASK_ID),
            Some(TaskStatus::Completed)
        );

        // Both writing tasks produced redacted diff artifacts containing their isolated files.
        let diffs_a = report.artifacts_for_task("writer-a");
        let diffs_b = report.artifacts_for_task("writer-b");
        assert_eq!(diffs_a.len(), 1);
        assert_eq!(diffs_b.len(), 1);
        assert_eq!(diffs_a[0].kind, ArtifactKind::Diff);
        assert!(diffs_a[0].content.contains("writer-a.txt"));
        assert!(!diffs_a[0].content.contains("writer-b.txt"));
        assert!(!diffs_a[0].content.contains("sk-proj-1234567890abcdef"));
        assert!(diffs_a[0].content.contains("[REDACTED]"));
        assert!(diffs_b[0].content.contains("writer-b.txt"));
        assert!(!diffs_b[0].content.contains("writer-a.txt"));

        // Worktree leases were cleanly released.
        assert!(manager.active_leases().is_empty());

        // Main repository remained untouched.
        assert!(!repo.path().join("writer-a.txt").exists());
        assert!(!repo.path().join("writer-b.txt").exists());

        // Verify event ordering: seam_check.completed occurs after both writers completed.
        let kinds: Vec<&str> = report.events.iter().map(|e| e.kind.as_str()).collect();
        assert!(kinds.contains(&"worktree.acquired"));
        assert!(kinds.contains(&"worktree.released"));
        assert!(kinds.contains(&"seam_check.completed"));

        let seam_sched_pos = report
            .events
            .iter()
            .position(|e| e.kind == "task.scheduled" && e.payload_json.contains(SEAM_CHECK_TASK_ID))
            .expect("seam-check scheduled event");
        let last_writer_done_pos = report
            .events
            .iter()
            .rposition(|e| {
                e.kind == "task.completed"
                    && (e.payload_json.contains("writer-a") || e.payload_json.contains("writer-b"))
            })
            .expect("writer completed event");
        assert!(
            seam_sched_pos > last_writer_done_pos,
            "seam-check must only be scheduled after all parallel writers complete"
        );

        // Event sequence numbers are strictly monotonic.
        for (idx, event) in report.events.iter().enumerate() {
            assert_eq!(event.seq, (idx + 1) as i64);
        }
    }

    #[tokio::test]
    async fn upstream_failure_cancels_dependents_while_independent_branch_completes() {
        let repo = TempGitRepo::new();
        let manager = Arc::new(GitWorktreeManager::new());
        let scheduler = BoundedScheduler::new(2, manager).expect("valid scheduler");

        let mut graph = TaskGraph::new();
        graph
            .add_task(GraphTask::new("bad-root", "Bad Root", "Will fail"))
            .unwrap();
        graph
            .add_task(
                GraphTask::new("downstream-1", "Downstream 1", "Blocked").depends_on(["bad-root"]),
            )
            .unwrap();
        graph
            .add_task(
                GraphTask::new("downstream-2", "Downstream 2", "Transitively blocked")
                    .depends_on(["downstream-1"]),
            )
            .unwrap();
        graph
            .add_task(GraphTask::new(
                "independent",
                "Independent",
                "Should succeed",
            ))
            .unwrap();

        let executor = Arc::new(FailingUpstreamExecutor {
            fail_task_id: "bad-root".to_string(),
        });

        let report = scheduler
            .execute("ws-fail", repo.path(), &graph, executor)
            .await
            .expect("execute graph");

        assert!(!report.all_succeeded());
        assert_eq!(report.status_of("bad-root"), Some(TaskStatus::Failed));
        assert_eq!(
            report.status_of("downstream-1"),
            Some(TaskStatus::Cancelled)
        );
        assert_eq!(
            report.status_of("downstream-2"),
            Some(TaskStatus::Cancelled)
        );
        assert_eq!(report.status_of("independent"), Some(TaskStatus::Completed));

        // Verify secret redaction in failed run error message.
        let failed_run = report.runs.get("bad-root").expect("bad-root run recorded");
        assert_eq!(failed_run.status, RunStatus::Failed);
        let err_msg = failed_run.error_message.as_deref().unwrap_or("");
        assert!(err_msg.contains("[REDACTED]"));
        assert!(!err_msg.contains("ghp_0123456789abcdef"));
    }
}

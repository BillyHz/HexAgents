use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use chrono::Utc;
use hexagents_domain::{Task, TaskStatus};
use serde::{Deserialize, Serialize};

use crate::error::{OrchestrationError, Result};

/// Canonical ID assigned to an automatically appended final integration check task.
pub const SEAM_CHECK_TASK_ID: &str = "seam-check";

/// Node within a [`TaskGraph`] representing a bounded unit of orchestrated work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GraphTask {
    pub id: String,
    pub title: String,
    pub prompt: String,
    pub depends_on: Vec<String>,
    /// When `true`, the scheduler acquires an exclusive [`hexagents_domain::WorktreeLease`]
    /// before executing this task.
    pub writes_code: bool,
    pub acceptance_criteria: Vec<String>,
    /// Marks this node as the final integration seam-check task.
    pub is_seam_check: bool,
}

impl GraphTask {
    /// Creates a new non-writing task with no dependencies.
    pub fn new(id: impl Into<String>, title: impl Into<String>, prompt: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            prompt: prompt.into(),
            depends_on: Vec::new(),
            writes_code: false,
            acceptance_criteria: Vec::new(),
            is_seam_check: false,
        }
    }

    /// Sets the upstream task IDs that must complete before this task becomes ready.
    pub fn depends_on<I, S>(mut self, deps: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.depends_on = deps.into_iter().map(Into::into).collect();
        self
    }

    /// Marks whether this task modifies repository files and requires an exclusive worktree lease.
    pub fn writes_code(mut self, writes_code: bool) -> Self {
        self.writes_code = writes_code;
        self
    }

    /// Sets explicit acceptance criteria for this task.
    pub fn acceptance_criteria<I, S>(mut self, criteria: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.acceptance_criteria = criteria.into_iter().map(Into::into).collect();
        self
    }

    /// Converts this graph node into a domain [`Task`] entity for persistence or display.
    pub fn to_domain_task(
        &self,
        workspace_id: impl Into<String>,
        objective_id: Option<String>,
        status: TaskStatus,
    ) -> Task {
        Task {
            id: self.id.clone(),
            objective_id,
            workspace_id: workspace_id.into(),
            title: self.title.clone(),
            prompt: self.prompt.clone(),
            acceptance_criteria: self.acceptance_criteria.clone(),
            dependencies: self.depends_on.clone(),
            status,
            created_at: Utc::now(),
        }
    }
}

/// Directed Acyclic Graph (DAG) of bounded tasks with dependency validation,
/// topological ordering, ready-set computation, and automatic seam-check insertion.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TaskGraph {
    tasks: BTreeMap<String, GraphTask>,
}

impl TaskGraph {
    /// Creates an empty task graph.
    pub fn new() -> Self {
        Self {
            tasks: BTreeMap::new(),
        }
    }

    /// Inserts a task into the graph, rejecting empty IDs, duplicates, and self-dependencies.
    pub fn add_task(&mut self, task: GraphTask) -> Result<&mut Self> {
        if task.id.trim().is_empty() {
            return Err(OrchestrationError::InvalidTask(
                "task ID must not be empty".to_string(),
            ));
        }
        if self.tasks.contains_key(&task.id) {
            return Err(OrchestrationError::DuplicateTaskId(task.id));
        }
        if task.depends_on.iter().any(|dep| dep == &task.id) {
            return Err(OrchestrationError::SelfDependency(task.id));
        }
        self.tasks.insert(task.id.clone(), task);
        Ok(self)
    }

    /// Returns a reference to a task by ID.
    pub fn get(&self, task_id: &str) -> Option<&GraphTask> {
        self.tasks.get(task_id)
    }

    /// Returns an iterator over all tasks in deterministic ID order.
    pub fn tasks(&self) -> impl Iterator<Item = &GraphTask> {
        self.tasks.values()
    }

    /// Number of tasks in the graph.
    pub fn len(&self) -> usize {
        self.tasks.len()
    }

    /// Returns `true` if the graph contains no tasks.
    pub fn is_empty(&self) -> bool {
        self.tasks.is_empty()
    }

    /// Validates that all dependencies exist and that the graph is acyclic (a valid DAG).
    pub fn validate(&self) -> Result<()> {
        let _ = self.topological_order()?;
        Ok(())
    }

    /// Computes a deterministic topological ordering of all task IDs.
    ///
    /// Returns [`OrchestrationError::UnknownDependency`] if any task references a missing ID,
    /// or [`OrchestrationError::CycleDetected`] if the graph contains a cycle.
    pub fn topological_order(&self) -> Result<Vec<String>> {
        let mut in_degree: HashMap<&str, usize> = HashMap::with_capacity(self.tasks.len());
        let mut dependents: HashMap<&str, Vec<&str>> = HashMap::with_capacity(self.tasks.len());

        for id in self.tasks.keys() {
            in_degree.insert(id.as_str(), 0);
            dependents.insert(id.as_str(), Vec::new());
        }

        for task in self.tasks.values() {
            let unique_deps: HashSet<&str> = task.depends_on.iter().map(String::as_str).collect();
            for dep in unique_deps {
                if !self.tasks.contains_key(dep) {
                    return Err(OrchestrationError::UnknownDependency {
                        task_id: task.id.clone(),
                        dependency_id: dep.to_string(),
                    });
                }
                dependents
                    .get_mut(dep)
                    .expect("dep exists")
                    .push(task.id.as_str());
                *in_degree.get_mut(task.id.as_str()).expect("task exists") += 1;
            }
        }

        // Use a BTreeSet for deterministic lexicographical tie-breaking.
        let mut ready: BTreeSet<&str> = in_degree
            .iter()
            .filter_map(|(&id, &deg)| (deg == 0).then_some(id))
            .collect();

        let mut order: Vec<String> = Vec::with_capacity(self.tasks.len());
        while let Some(next_id) = ready.pop_first() {
            order.push(next_id.to_string());
            if let Some(children) = dependents.get(next_id) {
                for &child in children {
                    let deg = in_degree.get_mut(child).expect("child exists");
                    *deg -= 1;
                    if *deg == 0 {
                        ready.insert(child);
                    }
                }
            }
        }

        if order.len() != self.tasks.len() {
            let mut cycle_nodes: Vec<String> = in_degree
                .into_iter()
                .filter_map(|(id, deg)| (deg > 0).then_some(id.to_string()))
                .collect();
            cycle_nodes.sort();
            return Err(OrchestrationError::CycleDetected(cycle_nodes));
        }

        Ok(order)
    }

    /// Returns all task IDs (in deterministic order) whose status is `Pending` or `Ready`
    /// and whose dependencies have all reached [`TaskStatus::Completed`].
    pub fn ready_tasks(&self, statuses: &HashMap<String, TaskStatus>) -> Vec<String> {
        let mut ready = Vec::new();
        for task in self.tasks.values() {
            let current = statuses
                .get(&task.id)
                .copied()
                .unwrap_or(TaskStatus::Pending);
            if !matches!(current, TaskStatus::Pending | TaskStatus::Ready) {
                continue;
            }

            let all_deps_done = task
                .depends_on
                .iter()
                .all(|dep| statuses.get(dep).copied() == Some(TaskStatus::Completed));

            if all_deps_done {
                ready.push(task.id.clone());
            }
        }
        ready
    }

    /// Ensures that any graph containing 2 or more parallel writing tasks includes
    /// a final `seam-check` task depending on all parallel writing leaves.
    ///
    /// - If fewer than 2 writing tasks can execute in parallel, returns `self` unchanged.
    /// - If a `seam-check` task already exists, ensures it depends on all writing leaves
    ///   and re-validates the DAG.
    /// - Otherwise, appends a new `seam-check` task (`writes_code: false`, `is_seam_check: true`)
    ///   depending on all writing leaves.
    pub fn with_seam_check(mut self) -> Result<Self> {
        self.validate()?;

        let writing_ids: Vec<String> = self
            .tasks
            .values()
            .filter(|t| t.writes_code)
            .map(|t| t.id.clone())
            .collect();

        if writing_ids.len() < 2 {
            return Ok(self);
        }

        // Compute ancestor sets for every task to detect whether any two writing tasks
        // are unordered (capable of executing in parallel).
        let ancestors = self.compute_ancestors();

        let mut has_parallel_writers = false;
        'outer: for i in 0..writing_ids.len() {
            for j in (i + 1)..writing_ids.len() {
                let a = &writing_ids[i];
                let b = &writing_ids[j];
                let a_before_b = ancestors.get(b).is_some_and(|set| set.contains(a));
                let b_before_a = ancestors.get(a).is_some_and(|set| set.contains(b));
                if !a_before_b && !b_before_a {
                    has_parallel_writers = true;
                    break 'outer;
                }
            }
        }

        if !has_parallel_writers {
            return Ok(self);
        }

        // Writing leaves: writing tasks that are not an ancestor of any other writing task.
        let mut writing_leaves: Vec<String> = writing_ids
            .iter()
            .filter(|candidate| {
                !writing_ids.iter().any(|other| {
                    other != *candidate
                        && ancestors
                            .get(other)
                            .is_some_and(|set| set.contains(*candidate))
                })
            })
            .cloned()
            .collect();
        writing_leaves.sort();

        // Check whether an explicit seam-check task is already present.
        let existing_seam_id = self
            .tasks
            .values()
            .find(|t| t.is_seam_check || t.id == SEAM_CHECK_TASK_ID)
            .map(|t| t.id.clone());

        if let Some(seam_id) = existing_seam_id {
            if let Some(seam_task) = self.tasks.get_mut(&seam_id) {
                seam_task.is_seam_check = true;
                for leaf in writing_leaves {
                    if leaf != seam_id && !seam_task.depends_on.contains(&leaf) {
                        seam_task.depends_on.push(leaf);
                    }
                }
            }
            self.validate()?;
            return Ok(self);
        }

        let seam_task = GraphTask {
            id: SEAM_CHECK_TASK_ID.to_string(),
            title: "Final seam check".to_string(),
            prompt: "Verify integration across all parallel writing tasks.".to_string(),
            depends_on: writing_leaves,
            writes_code: false,
            acceptance_criteria: vec![
                "All parallel writing branches complete without integration regressions."
                    .to_string(),
            ],
            is_seam_check: true,
        };

        self.add_task(seam_task)?;
        self.validate()?;
        Ok(self)
    }

    fn compute_ancestors(&self) -> HashMap<String, HashSet<String>> {
        let mut result: HashMap<String, HashSet<String>> = HashMap::with_capacity(self.tasks.len());
        for task_id in self.tasks.keys() {
            let mut visited = HashSet::new();
            let mut queue = VecDeque::new();
            if let Some(task) = self.tasks.get(task_id) {
                for dep in &task.depends_on {
                    if visited.insert(dep.clone()) {
                        queue.push_back(dep.clone());
                    }
                }
            }
            while let Some(curr) = queue.pop_front() {
                if let Some(node) = self.tasks.get(&curr) {
                    for dep in &node.depends_on {
                        if visited.insert(dep.clone()) {
                            queue.push_back(dep.clone());
                        }
                    }
                }
            }
            result.insert(task_id.clone(), visited);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_cycle_unknown_dependency_and_duplicate_id() {
        // Duplicate task ID
        let mut dup_graph = TaskGraph::new();
        dup_graph
            .add_task(GraphTask::new("t1", "Task 1", "Do 1"))
            .unwrap();
        let err = dup_graph
            .add_task(GraphTask::new("t1", "Task 1 dup", "Do 1"))
            .unwrap_err();
        assert!(matches!(err, OrchestrationError::DuplicateTaskId(_)));

        // Unknown dependency
        let mut missing_dep_graph = TaskGraph::new();
        missing_dep_graph
            .add_task(GraphTask::new("t1", "Task 1", "Do 1").depends_on(["ghost"]))
            .unwrap();
        let err = missing_dep_graph.validate().unwrap_err();
        assert!(matches!(err, OrchestrationError::UnknownDependency { .. }));

        // Cycle: a -> b -> c -> a
        let mut cyclic = TaskGraph::new();
        cyclic
            .add_task(GraphTask::new("a", "A", "A").depends_on(["c"]))
            .unwrap();
        cyclic
            .add_task(GraphTask::new("b", "B", "B").depends_on(["a"]))
            .unwrap();
        cyclic
            .add_task(GraphTask::new("c", "C", "C").depends_on(["b"]))
            .unwrap();
        let err = cyclic.validate().unwrap_err();
        assert!(matches!(err, OrchestrationError::CycleDetected(nodes) if nodes.len() == 3));
    }

    #[test]
    fn computes_topological_order_and_ready_tasks() {
        let mut graph = TaskGraph::new();
        graph
            .add_task(GraphTask::new("setup", "Setup", "Init"))
            .unwrap();
        graph
            .add_task(GraphTask::new("a", "A", "Do A").depends_on(["setup"]))
            .unwrap();
        graph
            .add_task(GraphTask::new("b", "B", "Do B").depends_on(["setup"]))
            .unwrap();
        graph
            .add_task(GraphTask::new("final", "Final", "Check").depends_on(["a", "b"]))
            .unwrap();

        let order = graph.topological_order().unwrap();
        assert_eq!(order, vec!["setup", "a", "b", "final"]);

        let mut statuses = HashMap::new();
        assert_eq!(graph.ready_tasks(&statuses), vec!["setup"]);

        statuses.insert("setup".to_string(), TaskStatus::Completed);
        assert_eq!(graph.ready_tasks(&statuses), vec!["a", "b"]);

        statuses.insert("a".to_string(), TaskStatus::Completed);
        statuses.insert("b".to_string(), TaskStatus::InProgress);
        assert!(graph.ready_tasks(&statuses).is_empty());

        statuses.insert("b".to_string(), TaskStatus::Completed);
        assert_eq!(graph.ready_tasks(&statuses), vec!["final"]);
    }

    #[test]
    fn with_seam_check_appends_node_for_parallel_writers_only() {
        // Sequential writers -> no seam-check appended.
        let mut seq_graph = TaskGraph::new();
        seq_graph
            .add_task(GraphTask::new("w1", "W1", "Write 1").writes_code(true))
            .unwrap();
        seq_graph
            .add_task(
                GraphTask::new("w2", "W2", "Write 2")
                    .writes_code(true)
                    .depends_on(["w1"]),
            )
            .unwrap();
        let seq_graph = seq_graph.with_seam_check().unwrap();
        assert!(seq_graph.get(SEAM_CHECK_TASK_ID).is_none());

        // Parallel writers -> seam-check appended depending on all writing leaves.
        let mut par_graph = TaskGraph::new();
        par_graph
            .add_task(GraphTask::new("w1", "W1", "Write 1").writes_code(true))
            .unwrap();
        par_graph
            .add_task(GraphTask::new("w2", "W2", "Write 2").writes_code(true))
            .unwrap();
        par_graph
            .add_task(
                GraphTask::new("w1b", "W1b", "Write 1b")
                    .writes_code(true)
                    .depends_on(["w1"]),
            )
            .unwrap();

        let par_graph = par_graph.with_seam_check().unwrap();
        let seam = par_graph
            .get(SEAM_CHECK_TASK_ID)
            .expect("seam-check must be appended");
        assert!(seam.is_seam_check);
        assert!(!seam.writes_code);
        assert_eq!(seam.depends_on, vec!["w1b", "w2"]);
    }
}

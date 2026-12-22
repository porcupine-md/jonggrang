//! SQLite ledger: tasks, leases, changesets, agents, events. See ARCHITECTURE.md.
use jg_proto::*;
use std::path::{Path, PathBuf};

/// `.jonggrang/state.db` under `root`. Shared with `jg_link::SqliteInbox`.
pub fn db_path(root: &Path) -> PathBuf {
    root.join(".jonggrang").join("state.db")
}

pub struct SqliteLedger {
    root: PathBuf,
}

impl SqliteLedger {
    /// Open (creating `.jonggrang/` and the schema if needed).
    pub fn open(root: &Path) -> Result<Self> {
        let _ = root;
        todo!("jg-core")
    }
}

/// Unified diff of every path the task touched: base -> current file.
pub fn task_diff(ledger: &dyn Ledger, task_id: &str) -> Result<String> {
    let _ = (ledger, task_id);
    todo!("jg-core")
}

/// Parse a plan file: a YAML list of NewTask, or `{ tasks: [...] }`.
pub fn parse_plan(yaml: &str) -> Result<Vec<NewTask>> {
    let _ = yaml;
    todo!("jg-core")
}

impl Ledger for SqliteLedger {
    fn root(&self) -> &Path {
        &self.root
    }
    fn add_task(&self, _t: NewTask) -> Result<Task> {
        todo!()
    }
    fn get_task(&self, _id: &str) -> Result<Task> {
        todo!()
    }
    fn list_tasks(&self, _s: Option<TaskStatus>) -> Result<Vec<Task>> {
        todo!()
    }
    fn ready_tasks(&self) -> Result<Vec<Task>> {
        todo!()
    }
    fn current_task(&self, _a: &str) -> Result<Option<Task>> {
        todo!()
    }
    fn next_task(&self, _a: &str) -> Result<Option<Task>> {
        todo!()
    }
    fn mark_running(&self, _id: &str) -> Result<Task> {
        todo!()
    }
    fn set_status(&self, _id: &str, _s: TaskStatus, _n: Option<&str>) -> Result<Task> {
        todo!()
    }
    fn finish(&self, _id: &str, _a: &str) -> Result<(Task, GateResult)> {
        todo!()
    }
    fn retry(&self, _id: &str) -> Result<Task> {
        todo!()
    }
    fn leases(&self) -> Result<Vec<Lease>> {
        todo!()
    }
    fn check_path(&self, _t: Option<&str>, _p: &str) -> Result<LeaseCheck> {
        todo!()
    }
    fn extend_lease(&self, _t: &str, _g: &str) -> Result<Lease> {
        todo!()
    }
    fn record_base(&self, _t: &str, _p: &str, _b: Option<String>) -> Result<()> {
        todo!()
    }
    fn touched(&self, _t: &str) -> Result<Vec<Touched>> {
        todo!()
    }
    fn register_agent(&self, _i: AgentInfo) -> Result<()> {
        todo!()
    }
    fn get_agent(&self, _n: &str) -> Result<AgentInfo> {
        todo!()
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        todo!()
    }
    fn heartbeat(&self, _n: &str, _s: Option<&str>, _c: Option<f32>) -> Result<()> {
        todo!()
    }
    fn emit(
        &self,
        _k: &str,
        _t: Option<&str>,
        _a: Option<&str>,
        _d: serde_json::Value,
    ) -> Result<i64> {
        todo!()
    }
    fn events_since(&self, _s: i64) -> Result<Vec<Event>> {
        todo!()
    }
}

//! In-memory Ledger and Inbox for policy tests.
#![allow(dead_code, clippy::type_complexity)]
use jg_proto::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

pub struct FakeLedger {
    pub root: PathBuf,
    pub tasks: RefCell<Vec<Task>>,
    pub leases: RefCell<Vec<Lease>>,
    pub agents: RefCell<Vec<AgentInfo>>,
    pub calls: RefCell<Vec<String>>,
    pub events: RefCell<Vec<(String, Option<String>, Option<String>, serde_json::Value)>>,
    pub bases: RefCell<Vec<(String, String, Option<String>)>>,
    pub heartbeats: RefCell<Vec<(String, Option<String>, Option<f32>)>>,
    /// Every call fails with Error::Other.
    pub fail: Cell<bool>,
    /// extend_lease returns Conflict.
    pub conflict_on_extend: Cell<bool>,
    /// What review_claims returns.
    pub claims: RefCell<Vec<ReviewClaim>>,
}

pub fn task(id: &str, assignee: Option<&str>, status: TaskStatus, paths: &[&str]) -> Task {
    Task {
        id: id.into(),
        title: format!("title {id}"),
        goal: String::new(),
        role: Role::Worker,
        paths: paths.iter().map(|s| s.to_string()).collect(),
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: None,
        preview: None,
        reviews: None,
        status,
        assignee: assignee.map(Into::into),
        note: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn glob_match(glob: &str, path: &str) -> bool {
    globset::GlobBuilder::new(glob)
        .literal_separator(true)
        .build()
        .map(|g| g.compile_matcher().is_match(path))
        .unwrap_or(false)
}

impl FakeLedger {
    pub fn new(root: &Path) -> Self {
        FakeLedger {
            root: root.to_path_buf(),
            tasks: RefCell::default(),
            leases: RefCell::default(),
            agents: RefCell::default(),
            calls: RefCell::default(),
            events: RefCell::default(),
            bases: RefCell::default(),
            heartbeats: RefCell::default(),
            fail: Cell::new(false),
            conflict_on_extend: Cell::new(false),
            claims: RefCell::default(),
        }
    }
    /// Add a task assigned to `agent`, with leases for its paths.
    pub fn with_task(self, t: Task) -> Self {
        if let Some(h) = &t.assignee {
            if t.status.is_active() {
                for p in &t.paths {
                    self.leases.borrow_mut().push(Lease {
                        glob: p.clone(),
                        task_id: t.id.clone(),
                        holder: h.clone(),
                        acquired_at: 0,
                    });
                }
            }
        }
        self.tasks.borrow_mut().push(t);
        self
    }
    fn call(&self, s: &str) -> Result<()> {
        self.calls.borrow_mut().push(s.to_string());
        if self.fail.get() {
            Err(Error::Other("db is down".into()))
        } else {
            Ok(())
        }
    }
    pub fn count(&self, name: &str) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| c.as_str() == name)
            .count()
    }
}

impl Ledger for FakeLedger {
    fn review_claims(&self) -> Result<Vec<ReviewClaim>> {
        Ok(self.claims.borrow().clone())
    }
    fn root(&self) -> &Path {
        &self.root
    }
    fn add_task(&self, _: NewTask) -> Result<Task> {
        unimplemented!()
    }
    fn get_task(&self, id: &str) -> Result<Task> {
        self.call("get_task")?;
        self.tasks
            .borrow()
            .iter()
            .find(|t| t.id == id)
            .cloned()
            .ok_or_else(|| Error::NotFound(id.into()))
    }
    fn list_tasks(&self, _: Option<TaskStatus>) -> Result<Vec<Task>> {
        self.call("list_tasks")?;
        Ok(self.tasks.borrow().clone())
    }
    fn ready_tasks(&self) -> Result<Vec<Task>> {
        unimplemented!()
    }
    fn current_task(&self, agent: &str) -> Result<Option<Task>> {
        self.call("current_task")?;
        Ok(self
            .tasks
            .borrow()
            .iter()
            .find(|t| t.assignee.as_deref() == Some(agent) && t.status.is_active())
            .cloned())
    }
    fn next_task(&self, _: &str) -> Result<Option<Task>> {
        unimplemented!()
    }
    fn mark_running(&self, id: &str) -> Result<Task> {
        self.call("mark_running")?;
        let mut ts = self.tasks.borrow_mut();
        let t = ts
            .iter_mut()
            .find(|t| t.id == id)
            .ok_or_else(|| Error::NotFound(id.into()))?;
        t.status = TaskStatus::Running;
        Ok(t.clone())
    }
    fn set_status(&self, _: &str, _: TaskStatus, _: Option<&str>) -> Result<Task> {
        unimplemented!()
    }
    fn finish(&self, _: &str, _: &str) -> Result<(Task, GateResult)> {
        unimplemented!()
    }
    fn retry(&self, _: &str) -> Result<Task> {
        unimplemented!()
    }
    fn leases(&self) -> Result<Vec<Lease>> {
        self.call("leases")?;
        Ok(self.leases.borrow().clone())
    }
    fn check_path(&self, task_id: Option<&str>, path: &str) -> Result<LeaseCheck> {
        self.call("check_path")?;
        for l in self.leases.borrow().iter() {
            if glob_match(&l.glob, path) {
                return Ok(if Some(l.task_id.as_str()) == task_id {
                    LeaseCheck::Own
                } else {
                    LeaseCheck::Other(l.clone())
                });
            }
        }
        Ok(LeaseCheck::Free)
    }
    fn extend_lease(&self, task_id: &str, glob: &str) -> Result<Lease> {
        self.call("extend_lease")?;
        if self.conflict_on_extend.get() {
            return Err(Error::Conflict(format!(
                "`{glob}` overlaps t9 leased by task t9 (w9)"
            )));
        }
        let holder = self.get_task(task_id)?.assignee.unwrap_or_default();
        let l = Lease {
            glob: glob.into(),
            task_id: task_id.into(),
            holder,
            acquired_at: 0,
        };
        self.leases.borrow_mut().push(l.clone());
        Ok(l)
    }
    fn record_base(&self, task_id: &str, path: &str, base: Option<String>) -> Result<()> {
        self.call("record_base")?;
        self.bases
            .borrow_mut()
            .push((task_id.into(), path.into(), base));
        Ok(())
    }
    fn touched(&self, _: &str) -> Result<Vec<Touched>> {
        unimplemented!()
    }
    fn register_agent(&self, info: AgentInfo) -> Result<()> {
        self.call("register_agent")?;
        self.agents.borrow_mut().push(info);
        Ok(())
    }
    fn get_agent(&self, name: &str) -> Result<AgentInfo> {
        self.call("get_agent")?;
        self.agents
            .borrow()
            .iter()
            .find(|a| a.name == name)
            .cloned()
            .ok_or_else(|| Error::NotFound(name.into()))
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        self.call("list_agents")?;
        Ok(self.agents.borrow().clone())
    }
    fn heartbeat(&self, name: &str, status: Option<&str>, ctx: Option<f32>) -> Result<()> {
        self.call("heartbeat")?;
        self.heartbeats
            .borrow_mut()
            .push((name.into(), status.map(Into::into), ctx));
        Ok(())
    }
    fn emit(
        &self,
        kind: &str,
        task: Option<&str>,
        agent: Option<&str>,
        data: serde_json::Value,
    ) -> Result<i64> {
        self.call("emit")?;
        let mut ev = self.events.borrow_mut();
        ev.push((
            kind.into(),
            task.map(Into::into),
            agent.map(Into::into),
            data,
        ));
        Ok(ev.len() as i64)
    }
    fn events_since(&self, seq: i64) -> Result<Vec<Event>> {
        self.call("events_since")?;
        Ok(self
            .events
            .borrow()
            .iter()
            .enumerate()
            .map(|(i, (kind, task, agent, data))| Event {
                seq: i as i64 + 1,
                at: 0,
                kind: kind.clone(),
                task_id: task.clone(),
                agent: agent.clone(),
                data: data.clone(),
            })
            .filter(|e| e.seq > seq)
            .collect())
    }
    fn mem_context(&self, paths: &[String], _: usize) -> Result<Option<String>> {
        self.call("mem_context")?;
        Ok(paths
            .iter()
            .any(|p| p.starts_with("a/"))
            .then(|| "Project memory for these paths (fake)".into()))
    }
}

#[derive(Default)]
pub struct FakeInbox {
    pub msgs: RefCell<Vec<Message>>,
    pub acked: RefCell<Vec<i64>>,
}

impl FakeInbox {
    pub fn with(msgs: &[(&str, &str, &str)]) -> Self {
        let i = FakeInbox::default();
        for (from, to, body) in msgs {
            i.send(from, to, body).unwrap();
        }
        i
    }
}

impl Inbox for FakeInbox {
    fn send(&self, from: &str, to: &str, body: &str) -> Result<Message> {
        let mut m = self.msgs.borrow_mut();
        let msg = Message {
            id: m.len() as i64 + 1,
            from: from.into(),
            to: to.into(),
            body: body.into(),
            at: 0,
            read: false,
        };
        m.push(msg.clone());
        Ok(msg)
    }
    fn unread(&self, to: &str) -> Result<Vec<Message>> {
        Ok(self
            .msgs
            .borrow()
            .iter()
            .filter(|m| m.to == to && !m.read)
            .cloned()
            .collect())
    }
    fn ack(&self, ids: &[i64]) -> Result<()> {
        for m in self.msgs.borrow_mut().iter_mut() {
            if ids.contains(&m.id) {
                m.read = true;
            }
        }
        self.acked.borrow_mut().extend_from_slice(ids);
        Ok(())
    }
    fn history(&self, _: &str, _: usize) -> Result<Vec<Message>> {
        unimplemented!()
    }
}

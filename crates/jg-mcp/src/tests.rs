use super::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

// ───────────── fakes ─────────────

pub(crate) type Beat = (String, Option<String>, Option<f32>);
/// (by, learnings, task status at the time) of one mem_add call.
pub(crate) type MemCall = (MemBy, Vec<Learning>, Option<TaskStatus>);

#[derive(Default)]
pub(crate) struct FakeLedger {
    pub(crate) root: PathBuf,
    pub(crate) tasks: RefCell<Vec<Task>>,
    pub(crate) leases: RefCell<Vec<Lease>>,
    pub(crate) agents: RefCell<Vec<AgentInfo>>,
    pub(crate) events: RefCell<Vec<(String, Option<String>, Value)>>,
    pub(crate) heartbeats: RefCell<Vec<Beat>>,
    pub(crate) gate_passes: Cell<bool>,
    /// (by, learnings, task status at the time) per mem_add call.
    pub(crate) mem_added: RefCell<Vec<MemCall>>,
    /// Commit fields passed to finish_with (last call).
    pub(crate) commit: RefCell<Option<CommitFields>>,
    /// What stray_paths reports.
    pub(crate) stray: RefCell<Vec<String>>,
    /// allow_stray passed to finish_opts (last call).
    pub(crate) allow_stray: RefCell<Option<String>>,
}

pub(crate) fn task(id: &str, status: TaskStatus) -> Task {
    Task {
        id: id.into(),
        title: format!("title {id}"),
        goal: String::new(),
        role: Role::Worker,
        paths: vec![format!("src/{id}/**")],
        deps: vec![],
        agent: None,
        profile: None,
        graph: None,
        accept: Some("cargo test".into()),
        preview: None,
        reviews: None,
        status,
        assignee: None,
        note: None,
        created_at: 0,
        updated_at: 0,
    }
}

impl FakeLedger {
    pub(crate) fn new() -> Self {
        let l = FakeLedger::default();
        l.gate_passes.set(true);
        l
    }
    pub(crate) fn with_tasks(tasks: Vec<Task>) -> Self {
        let l = Self::new();
        *l.tasks.borrow_mut() = tasks;
        l
    }
    fn find(&self, id: &str) -> Result<usize> {
        self.tasks
            .borrow()
            .iter()
            .position(|t| t.id == id)
            .ok_or_else(|| Error::NotFound(format!("task {id}")))
    }
}

impl Ledger for FakeLedger {
    fn root(&self) -> &Path {
        &self.root
    }
    fn add_task(&self, t: NewTask) -> Result<Task> {
        let n = self.tasks.borrow().len() + 1;
        let task = Task {
            id: t.id.unwrap_or(format!("t{n}")),
            title: t.title,
            goal: t.goal,
            role: t.role,
            paths: t.paths,
            deps: t.deps,
            agent: t.agent,
            profile: None,
            graph: t.graph,
            accept: t.accept,
            preview: t.preview,
            reviews: None,
            status: TaskStatus::Queued,
            assignee: None,
            note: None,
            created_at: 0,
            updated_at: 0,
        };
        self.tasks.borrow_mut().push(task.clone());
        Ok(task)
    }
    fn get_task(&self, id: &str) -> Result<Task> {
        let i = self.find(id)?;
        Ok(self.tasks.borrow()[i].clone())
    }
    fn list_tasks(&self, status: Option<TaskStatus>) -> Result<Vec<Task>> {
        Ok(self
            .tasks
            .borrow()
            .iter()
            .filter(|t| status.is_none_or(|s| t.status == s))
            .cloned()
            .collect())
    }
    fn ready_tasks(&self) -> Result<Vec<Task>> {
        self.list_tasks(Some(TaskStatus::Queued))
    }
    fn current_task(&self, agent: &str) -> Result<Option<Task>> {
        Ok(self
            .tasks
            .borrow()
            .iter()
            .find(|t| t.status.is_active() && t.assignee.as_deref() == Some(agent))
            .cloned())
    }
    fn next_task(&self, agent: &str) -> Result<Option<Task>> {
        if self.current_task(agent)?.is_some() {
            return Err(Error::Refused("already has a task".into()));
        }
        let mut tasks = self.tasks.borrow_mut();
        let done: Vec<String> = tasks
            .iter()
            .filter(|t| t.status == TaskStatus::Done)
            .map(|t| t.id.clone())
            .collect();
        let Some(t) = tasks
            .iter_mut()
            .find(|t| t.status == TaskStatus::Queued && t.deps.iter().all(|d| done.contains(d)))
        else {
            return Ok(None);
        };
        t.status = TaskStatus::Claimed;
        t.assignee = Some(agent.into());
        for g in &t.paths {
            self.leases.borrow_mut().push(Lease {
                glob: g.clone(),
                task_id: t.id.clone(),
                holder: agent.into(),
                acquired_at: 0,
            });
        }
        Ok(Some(t.clone()))
    }
    fn mark_running(&self, id: &str) -> Result<Task> {
        self.set_status(id, TaskStatus::Running, None)
    }
    fn set_status(&self, id: &str, status: TaskStatus, note: Option<&str>) -> Result<Task> {
        let i = self.find(id)?;
        let mut tasks = self.tasks.borrow_mut();
        let t = &mut tasks[i];
        t.status = status;
        t.note = note.map(str::to_string);
        if !status.is_active() {
            self.leases.borrow_mut().retain(|l| l.task_id != id);
        }
        Ok(t.clone())
    }
    fn finish_with(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
    ) -> Result<(Task, GateResult)> {
        *self.commit.borrow_mut() = Some(commit.clone());
        self.finish(id, agent)
    }
    fn stray_paths(&self, _: &str) -> Result<Vec<String>> {
        Ok(self.stray.borrow().clone())
    }
    fn finish_opts(
        &self,
        id: &str,
        agent: &str,
        commit: &CommitFields,
        allow_stray: Option<&str>,
    ) -> Result<(Task, GateResult)> {
        *self.allow_stray.borrow_mut() = allow_stray.map(str::to_string);
        self.finish_with(id, agent, commit)
    }
    fn finish(&self, id: &str, _agent: &str) -> Result<(Task, GateResult)> {
        let passed = self.gate_passes.get();
        let out = if passed {
            "ok".to_string()
        } else {
            (1..=300).map(|i| format!("line {i}\n")).collect()
        };
        let status = if passed {
            TaskStatus::Done
        } else {
            TaskStatus::Review
        };
        let t = self.set_status(id, status, Some("gate"))?;
        Ok((
            t,
            GateResult {
                passed,
                output: out,
                ..Default::default()
            },
        ))
    }
    fn retry(&self, id: &str) -> Result<Task> {
        self.set_status(id, TaskStatus::Queued, None)
    }
    /// Minimal: done target -> Ready, own task -> Refused, else waiting.
    fn wait_task(
        &self,
        agent: &str,
        on: Option<&str>,
        path: Option<&str>,
        reason: &str,
    ) -> Result<WaitResult> {
        let cur = self
            .current_task(agent)?
            .ok_or_else(|| Error::Refused("no current task".into()))?;
        if let Some(on) = on {
            if on == cur.id {
                return Err(Error::Refused(format!("{on} is your own task")));
            }
            if self.get_task(on)?.status == TaskStatus::Done {
                return Ok(WaitResult::Ready {
                    message: format!("{on} is already done: continue."),
                });
            }
        }
        let i = self.find(&cur.id)?;
        self.tasks.borrow_mut()[i].status = TaskStatus::Waiting;
        self.events.borrow_mut().push((
            "task.waiting".into(),
            Some(cur.id.clone()),
            json!({"on": on, "path": path, "reason": reason}),
        ));
        Ok(WaitResult::Waiting {
            wait: Wait {
                task_id: cur.id,
                agent: agent.into(),
                on_task: on.map(str::to_string),
                on_path: path.map(str::to_string),
                reason: reason.into(),
                since: 0,
                on_status: None,
            },
        })
    }
    fn leases(&self) -> Result<Vec<Lease>> {
        Ok(self.leases.borrow().clone())
    }
    fn check_path(&self, _: Option<&str>, _: &str) -> Result<LeaseCheck> {
        Ok(LeaseCheck::Free)
    }
    fn extend_lease(&self, task_id: &str, glob: &str) -> Result<Lease> {
        if let Some(l) = self
            .leases
            .borrow()
            .iter()
            .find(|l| l.glob == glob && l.task_id != task_id)
        {
            return Err(Error::Conflict(format!("{glob} held by {}", l.task_id)));
        }
        let t = self.get_task(task_id)?;
        let l = Lease {
            glob: glob.into(),
            task_id: task_id.into(),
            holder: t.assignee.unwrap_or_default(),
            acquired_at: 0,
        };
        self.leases.borrow_mut().push(l.clone());
        Ok(l)
    }
    fn record_base(&self, _: &str, _: &str, _: Option<String>) -> Result<()> {
        Ok(())
    }
    fn touched(&self, _: &str) -> Result<Vec<Touched>> {
        Ok(vec![])
    }
    fn register_agent(&self, info: AgentInfo) -> Result<()> {
        self.agents.borrow_mut().push(info);
        Ok(())
    }
    fn get_agent(&self, name: &str) -> Result<AgentInfo> {
        self.agents
            .borrow()
            .iter()
            .find(|a| a.id == name || a.name == name || a.aliases.iter().any(|x| x == name))
            .cloned()
            .ok_or_else(|| Error::NotFound(name.into()))
    }
    fn rename_agent(&self, who: &str, new_name: &str) -> Result<AgentInfo> {
        let mut agents = self.agents.borrow_mut();
        let a = agents
            .iter_mut()
            .find(|a| a.id == who || a.name == who || a.aliases.iter().any(|x| x == who))
            .ok_or_else(|| Error::NotFound(who.into()))?;
        if a.name != new_name {
            let old = std::mem::replace(&mut a.name, new_name.to_string());
            if !a.aliases.contains(&old) {
                a.aliases.push(old);
            }
        }
        Ok(a.clone())
    }
    fn list_agents(&self) -> Result<Vec<AgentInfo>> {
        Ok(self.agents.borrow().clone())
    }
    fn heartbeat(&self, name: &str, status: Option<&str>, ctx: Option<f32>) -> Result<()> {
        self.heartbeats
            .borrow_mut()
            .push((name.into(), status.map(str::to_string), ctx));
        Ok(())
    }
    fn emit(&self, kind: &str, _: Option<&str>, agent: Option<&str>, data: Value) -> Result<i64> {
        let mut ev = self.events.borrow_mut();
        ev.push((kind.into(), agent.map(str::to_string), data));
        Ok(ev.len() as i64)
    }
    fn events_since(&self, _: i64) -> Result<Vec<Event>> {
        Ok(vec![])
    }
    fn mem_add(&self, by: &MemBy, ls: &[Learning]) -> Result<Vec<MemNode>> {
        if ls.iter().any(|l| l.kind == "diary") {
            return Err(Error::Invalid("kind \"diary\" is not allowed".into()));
        }
        let st = by
            .task
            .as_deref()
            .and_then(|t| self.get_task(t).ok())
            .map(|t| t.status);
        self.mem_added
            .borrow_mut()
            .push((by.clone(), ls.to_vec(), st));
        Ok(ls
            .iter()
            .enumerate()
            .map(|(i, l)| MemNode {
                id: format!("01MEM{i}"),
                kind: l.kind.clone(),
                title: l.title.clone(),
                body: l.body.clone(),
                by: by.clone(),
                ..Default::default()
            })
            .collect())
    }
    fn mem_search(&self, q: Option<&str>, p: Option<&str>, limit: usize) -> Result<Vec<MemHit>> {
        let n = |id: &str, title: &str| MemNode {
            id: id.into(),
            kind: "gotcha".into(),
            title: title.into(),
            about: vec![p.unwrap_or("src/**").into()],
            ..Default::default()
        };
        Ok(vec![
            MemHit {
                node: n("01A", &format!("hit for {:?} limit {limit}", q)),
                via: None,
            },
            MemHit {
                node: n("01B", "neighbour"),
                via: Some("01A".into()),
            },
        ])
    }
    fn mem_get(&self, id: &str) -> Result<MemView> {
        if id != "01A" {
            return Err(Error::NotFound(format!("memory node {id}")));
        }
        let n = |id: &str| MemNode {
            id: id.into(),
            kind: "decision".into(),
            title: format!("node {id}"),
            ..Default::default()
        };
        Ok(MemView {
            node: n("01A"),
            head: true,
            superseded_by: vec![],
            chain: vec![n("019")],
            links: vec![n("01B")],
        })
    }
    fn mem_context(&self, paths: &[String], _max: usize) -> Result<Option<String>> {
        Ok(paths
            .iter()
            .any(|p| p.starts_with("src/t1"))
            .then(|| "Project memory for these paths (fake): - gotcha: careful".into()))
    }
}

#[derive(Default)]
pub(crate) struct FakeInbox {
    pub(crate) msgs: RefCell<Vec<Message>>,
}

impl Inbox for FakeInbox {
    fn send(&self, from: &str, to: &str, body: &str) -> Result<Message> {
        let mut msgs = self.msgs.borrow_mut();
        let m = Message {
            id: msgs.len() as i64 + 1,
            from: from.into(),
            to: to.into(),
            body: body.into(),
            at: 0,
            read: false,
        };
        msgs.push(m.clone());
        Ok(m)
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
        Ok(())
    }
    fn history(&self, _: &str, _: usize) -> Result<Vec<Message>> {
        Ok(self.msgs.borrow().clone())
    }
}

// ───────────── harness ─────────────

pub(crate) fn ident(agent: Option<&str>, role: Option<Role>) -> Identity {
    Identity {
        agent: agent.map(str::to_string),
        role,
        root: PathBuf::from("/tmp/proj"),
    }
}

pub(crate) fn worker() -> Identity {
    ident(Some("worker-1"), Some(Role::Worker))
}

pub(crate) fn run_raw(
    input: &str,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
) -> Vec<Value> {
    let mut inp = std::io::Cursor::new(input.as_bytes().to_vec());
    let mut out = Vec::new();
    serve(&mut inp, &mut out, id, ledger, inbox, deliver).unwrap();
    String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).expect("each output line is JSON"))
        .collect()
}

pub(crate) fn run(
    msgs: &[Value],
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
) -> Vec<Value> {
    let input: String = msgs.iter().map(|m| format!("{m}\n")).collect();
    run_raw(&input, id, ledger, inbox, None)
}

pub(crate) fn call_msg(name: &str, args: Value) -> Value {
    json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}})
}

/// Call one tool, return (text, isError).
pub(crate) fn call_with(
    name: &str,
    args: Value,
    id: &Identity,
    ledger: &dyn Ledger,
    inbox: &dyn Inbox,
    deliver: Option<Deliver>,
) -> (String, bool) {
    let input = format!("{}\n", call_msg(name, args));
    let out = run_raw(&input, id, ledger, inbox, deliver);
    assert_eq!(out.len(), 1, "{out:?}");
    let r = &out[0]["result"];
    assert_eq!(r["content"][0]["type"], "text", "{out:?}");
    (
        r["content"][0]["text"].as_str().unwrap().to_string(),
        r["isError"].as_bool().unwrap(),
    )
}

pub(crate) fn call(
    name: &str,
    args: Value,
    id: &Identity,
    l: &dyn Ledger,
    i: &dyn Inbox,
) -> (String, bool) {
    call_with(name, args, id, l, i, None)
}

// ───────────── protocol ─────────────

#[test]
fn initialize_negotiates_version() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    for (req, want) in [
        ("2025-06-18", "2025-06-18"),
        ("2025-03-26", "2025-03-26"),
        ("2024-11-05", "2024-11-05"),
        ("1999-01-01", "2025-06-18"),
    ] {
        let out = run(
            &[
                json!({"jsonrpc":"2.0","id":7,"method":"initialize","params":{
                "protocolVersion":req,"capabilities":{},"clientInfo":{"name":"t","version":"0"}}}),
            ],
            &worker(),
            &l,
            &i,
        );
        assert_eq!(out.len(), 1);
        let r = &out[0]["result"];
        assert_eq!(out[0]["id"], 7);
        assert_eq!(out[0]["jsonrpc"], "2.0");
        assert_eq!(r["protocolVersion"], want);
        assert_eq!(r["capabilities"], json!({"tools":{}}));
        assert_eq!(r["serverInfo"]["name"], "jonggrang");
        assert_eq!(r["serverInfo"]["version"], env!("CARGO_PKG_VERSION"));
        let ins = r["instructions"].as_str().unwrap();
        assert!(ins.contains("worker-1") && ins.contains("worker"));
        assert!(
            ins.contains("task_next") && ins.contains("link_send") && ins.contains("task_done")
        );
    }
    // Missing params entirely still works.
    let out = run(
        &[json!({"jsonrpc":"2.0","id":1,"method":"initialize"})],
        &worker(),
        &l,
        &i,
    );
    assert_eq!(out[0]["result"]["protocolVersion"], "2025-06-18");
}

#[test]
fn full_handshake_notifications_get_no_reply() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let out = run(
        &[
            json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":1}}),
            json!({"jsonrpc":"2.0","method":"some/unknown/notification"}),
            json!({"jsonrpc":"2.0","id":"p","method":"ping"}),
        ],
        &worker(),
        &l,
        &i,
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0]["id"], 1);
    assert_eq!(out[1]["id"], "p");
    assert_eq!(out[1]["result"], json!({}));
}

#[test]
fn parse_error_and_unknown_method() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let input = format!(
        "{{not json\n\n{}\n{}\n",
        json!({"jsonrpc":"2.0","id":3,"method":"resources/list"}),
        json!({"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"nope","arguments":{}}}),
    );
    let out = run_raw(&input, &worker(), &l, &i, None);
    assert_eq!(out.len(), 3, "{out:?}");
    assert_eq!(out[0]["id"], Value::Null);
    assert_eq!(out[0]["error"]["code"], -32700);
    assert_eq!(out[1]["id"], 3);
    assert_eq!(out[1]["error"]["code"], -32601);
    assert_eq!(out[2]["error"]["code"], -32602);
}

#[test]
fn invalid_request_and_client_responses() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let out = run(
        &[
            json!([1, 2]),
            json!({"jsonrpc":"2.0","id":9}),
            json!({"jsonrpc":"2.0","id":10,"result":{}}),
        ],
        &worker(),
        &l,
        &i,
    );
    assert_eq!(out.len(), 2, "{out:?}");
    assert_eq!(out[0]["error"]["code"], -32600);
    assert_eq!(out[1]["error"]["code"], -32600);
    assert_eq!(out[1]["id"], 9);
}

#[test]
fn output_is_flushed_per_reply() {
    struct Counting {
        buf: Vec<u8>,
        flushes: usize,
    }
    impl Write for Counting {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.buf.extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            self.flushes += 1;
            Ok(())
        }
    }
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let input = format!(
        "{}\n{}\n",
        json!({"jsonrpc":"2.0","id":1,"method":"ping"}),
        json!({"jsonrpc":"2.0","id":2,"method":"ping"})
    );
    let mut inp = std::io::Cursor::new(input.into_bytes());
    let mut out = Counting {
        buf: vec![],
        flushes: 0,
    };
    serve(&mut inp, &mut out, &worker(), &l, &i, None).unwrap();
    assert_eq!(out.flushes, 2);
}

const ALL_TOOLS: &[&str] = &[
    "task_next",
    "task_current",
    "task_get",
    "task_list",
    "task_done",
    "task_block",
    "task_wait",
    "task_add",
    "lease_list",
    "lease_extend",
    "link_send",
    "link_inbox",
    "link_list",
    "mem_search",
    "mem_get",
    "mem_add",
    "heartbeat",
];

#[test]
fn tools_list_has_all_tools_with_valid_schemas() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let out = run(
        &[json!({"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}})],
        &worker(),
        &l,
        &i,
    );
    let tools = out[0]["result"]["tools"].as_array().unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    // Core tools, then each feature module's tools in `tool_defs` order.
    let expected: Vec<&str> = [
        ALL_TOOLS,
        crate::tests_agent::TOOLS,
        crate::tests_review::TOOLS,
        crate::tests_handoff::TOOLS,
        crate::tests_note::TOOLS,
        crate::tests_lease::TOOLS,
        crate::tests_cancel::TOOLS,
        crate::tests_pane::TOOLS,
    ]
    .concat();
    assert_eq!(names, expected);
    for t in tools {
        assert!(!t["description"].as_str().unwrap().is_empty());
        let s = &t["inputSchema"];
        assert_eq!(s["type"], "object", "{t}");
        let props = s["properties"].as_object().unwrap();
        for (k, p) in props {
            assert!(p["type"].is_string(), "{k} in {t}");
            assert!(
                p["description"].as_str().is_some_and(|d| !d.is_empty()),
                "{k}"
            );
        }
        for r in s["required"].as_array().unwrap() {
            assert!(props.contains_key(r.as_str().unwrap()), "{t}");
        }
    }
    // Every listed tool is dispatchable (no -32602 unknown tool).
    for n in &expected {
        let out = run(&[call_msg(n, json!({}))], &worker(), &l, &i);
        assert!(out[0]["result"].is_object(), "{n}: {out:?}");
    }
}

#[test]
fn caller_required() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let anon = ident(None, Some(Role::Worker));
    for n in [
        "task_next",
        "task_current",
        "task_done",
        "task_block",
        "lease_extend",
        "link_send",
        "link_inbox",
        "heartbeat",
    ] {
        let args = json!({"reason":"x","glob":"a","to":"b","message":"m"});
        let (t, err) = call(n, args, &anon, &l, &i);
        assert!(err, "{n}");
        assert!(t.starts_with("JG_AGENT not set"), "{n}: {t}");
    }
}

// ───────────── tasks ─────────────

#[test]
fn task_next_claims_and_explains() {
    let l = FakeLedger::with_tasks(vec![task("t1", TaskStatus::Queued)]);
    let i = FakeInbox::default();
    let (t, err) = call("task_next", json!({}), &worker(), &l, &i);
    assert!(!err, "{t}");
    assert!(t.contains("Claimed task t1"));
    assert!(t.contains("\"id\": \"t1\""));
    assert!(t.contains("src/t1/**"));
    assert!(t.contains("cargo test"));
    assert!(t.contains("task_done"));
    assert!(!t.contains("created_at"));
    assert_eq!(l.leases.borrow().len(), 1);

    // Second call returns the current task instead of a ledger refusal.
    let (t, err) = call("task_next", json!({}), &worker(), &l, &i);
    assert!(!err);
    assert!(t.contains("already have task t1"));
}

#[test]
fn task_next_none_ready_shows_counts() {
    let mut blocked_dep = task("t2", TaskStatus::Queued);
    blocked_dep.deps = vec!["t1".into()];
    let l = FakeLedger::with_tasks(vec![task("t1", TaskStatus::Blocked), blocked_dep]);
    let i = FakeInbox::default();
    let (t, err) = call("task_next", json!({}), &worker(), &l, &i);
    assert!(!err);
    assert!(t.starts_with("no task ready"), "{t}");
    assert!(t.contains("1 queued, 1 blocked"), "{t}");
}

#[test]
fn task_current_get_list() {
    let mut t1 = task("t1", TaskStatus::Running);
    t1.assignee = Some("worker-1".into());
    let l = FakeLedger::with_tasks(vec![t1, task("t2", TaskStatus::Queued)]);
    let i = FakeInbox::default();
    let w = worker();

    let (t, err) = call("task_current", json!({}), &w, &l, &i);
    assert!(
        !err && t.contains("\"t1\"") && t.contains("leased paths"),
        "{t}"
    );
    let other = ident(Some("worker-9"), Some(Role::Worker));
    let (t, err) = call("task_current", json!({}), &other, &l, &i);
    assert!(!err && t.starts_with("no current task"));

    let (t, err) = call("task_get", json!({"id":"t2"}), &w, &l, &i);
    assert!(!err && t.contains("title t2"));
    let (t, err) = call("task_get", json!({"id":"t99"}), &w, &l, &i);
    assert!(err && t.contains("not found"), "{t}");
    let (t, err) = call("task_get", json!({}), &w, &l, &i);
    assert!(err && t.contains("`id`"));

    let (t, err) = call("task_list", json!({}), &w, &l, &i);
    let v: Value = serde_json::from_str(&t).unwrap();
    assert!(!err);
    assert_eq!(v.as_array().unwrap().len(), 2);
    assert_eq!(v[0]["assignee"], "worker-1");
    let (t, _) = call("task_list", json!({"status":"queued"}), &w, &l, &i);
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1);
    let (t, _) = call("task_list", json!({"status":"done"}), &w, &l, &i);
    assert_eq!(t, "no tasks");
    let (t, err) = call("task_list", json!({"status":"bogus"}), &w, &l, &i);
    assert!(err && t.contains("invalid status"));
}

pub(crate) fn running_for(agent: &str) -> FakeLedger {
    let mut t1 = task("t1", TaskStatus::Running);
    t1.assignee = Some(agent.into());
    let l = FakeLedger::with_tasks(vec![t1]);
    l.leases.borrow_mut().push(Lease {
        glob: "src/t1/**".into(),
        task_id: "t1".into(),
        holder: agent.into(),
        acquired_at: 0,
    });
    l
}

#[test]
fn task_done_passes() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let (t, err) = call("task_done", json!({}), &worker(), &l, &i);
    assert!(!err, "{t}");
    assert!(
        t.contains("gate passed") && t.contains("t1") && t.contains("done"),
        "{t}"
    );
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Done);
}

#[test]
fn task_done_gate_fails_shows_summary_capped() {
    let l = running_for("worker-1");
    l.gate_passes.set(false);
    let i = FakeInbox::default();
    let (t, err) = call("task_done", json!({"id":"t1"}), &worker(), &l, &i);
    assert!(err);
    assert!(t.contains("gate failed") && t.contains("review"), "{t}");
    assert!(t.contains("summary") && t.contains("line 300"), "{t}");
    assert!(
        !t.contains("line 100\n"),
        "an output longer than the summary cap keeps only its end"
    );
}

#[test]
fn task_done_refused_with_unread_messages() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    i.send("lead", "worker-1", "please also handle X").unwrap();
    let (t, err) = call("task_done", json!({}), &worker(), &l, &i);
    assert!(err);
    assert!(t.contains("refused"));
    assert!(t.contains("[Link: 1 message(s) received]"));
    assert!(t.contains("From \"lead\":\nplease also handle X"));
    // Not finished, messages acked.
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);
    assert!(i.unread("worker-1").unwrap().is_empty());
    // Second attempt succeeds.
    let (_, err) = call("task_done", json!({}), &worker(), &l, &i);
    assert!(!err);
}

#[test]
fn task_done_without_current_task() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let (t, err) = call("task_done", json!({}), &worker(), &l, &i);
    assert!(err && t.contains("no current task"));
}

#[test]
fn task_block() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let (t, err) = call("task_block", json!({}), &worker(), &l, &i);
    assert!(err && t.contains("`reason`"));
    let (t, err) = call(
        "task_block",
        json!({"reason":"need API key"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err, "{t}");
    let task = l.get_task("t1").unwrap();
    assert_eq!(task.status, TaskStatus::Blocked);
    assert_eq!(task.note.as_deref(), Some("need API key"));
    assert!(l.leases.borrow().is_empty());
}

/// The role is the agent's ledger row, not the role the caller was given
/// (a spoofed `JG_ROLE=lead` on a worker).
#[test]
fn the_ledger_row_overrides_a_claimed_role() {
    let l = FakeLedger::new();
    l.register_agent(AgentInfo {
        id: "worker-1".into(),
        name: "worker-1".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
    let i = FakeInbox::default();
    let spoof = ident(Some("worker-1"), Some(Role::Lead));
    let args = json!({"title":"x","goal":"y","paths":["a"]});
    let (t, err) = call("task_add", args, &spoof, &l, &i);
    assert!(err && t.contains("only the lead"), "{t}");
    assert!(l.tasks.borrow().is_empty());
}

#[test]
fn task_add_lead_only() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let args = json!({"title":"POST /todos","goal":"endpoint","paths":["src/todos/**"],
        "deps":["t0"],"agent":"pi","accept":"npm test","role":"reviewer"});
    let (t, err) = call("task_add", args.clone(), &worker(), &l, &i);
    assert!(err && t.contains("only the lead"), "{t}");
    assert!(l.tasks.borrow().is_empty());

    let lead = ident(Some("lead"), Some(Role::Lead));
    let (t, err) = call("task_add", args, &lead, &l, &i);
    assert!(!err, "{t}");
    assert!(t.starts_with("added task t1"));
    let task = l.get_task("t1").unwrap();
    assert_eq!(task.paths, vec!["src/todos/**"]);
    assert_eq!(task.deps, vec!["t0"]);
    assert_eq!(task.agent.as_deref(), Some("pi"));
    assert_eq!(task.accept.as_deref(), Some("npm test"));
    assert_eq!(task.role, Role::Reviewer);

    let (t, err) = call("task_add", json!({"goal":"x"}), &lead, &l, &i);
    assert!(err && t.contains("`title`"));
    let (t, err) = call(
        "task_add",
        json!({"title":"x","role":"boss"}),
        &lead,
        &l,
        &i,
    );
    assert!(err && t.contains("invalid role"));
    let (t, err) = call("task_add", json!({"title":"x","paths":[1]}), &lead, &l, &i);
    assert!(err && t.contains("list of strings"));
}

#[test]
fn task_add_warns_when_a_task_looks_too_big() {
    let d = tempfile::tempdir().unwrap();
    std::fs::write(d.path().join("Cargo.toml"), "").unwrap();
    let l = jg_core::SqliteLedger::open(d.path()).unwrap();
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let paths: Vec<String> = (0..9).map(|n| format!("src/f{n}.rs")).collect();
    let (t, err) = call(
        "task_add",
        json!({"id": "big", "title": "x", "paths": paths}),
        &lead,
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert!(t.starts_with("added task big"), "{t}");
    assert!(
        t.contains("task big may be too big") && t.contains("9 lease globs"),
        "{t}"
    );
    assert!(t.contains("task_split"), "{t}");
    assert!(l.get_task("big").is_ok());
    let (t, err) = call(
        "task_add",
        json!({"id": "small", "title": "x", "paths": ["src/a.rs"]}),
        &lead,
        &l,
        &i,
    );
    assert!(!err && !t.contains("too big"), "{t}");
}

#[test]
fn task_add_takes_a_profile() {
    let d = tempfile::tempdir().unwrap();
    let l = jg_core::SqliteLedger::open(d.path()).unwrap();
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let (t, err) = call(
        "task_add",
        json!({"id": "deep-work", "title": "x", "profile": "deep"}),
        &lead,
        &l,
        &i,
    );
    assert!(!err && t.contains("\"profile\": \"deep\""), "{t}");
    assert_eq!(
        l.get_task("deep-work").unwrap().profile.as_deref(),
        Some("deep")
    );
    let (t, err) = call(
        "task_add",
        json!({"title": "y", "profile": "a b"}),
        &lead,
        &l,
        &i,
    );
    assert!(err && t.contains("profile"), "{t}");
}

#[test]
fn task_add_takes_an_explicit_id() {
    // The real ledger: it validates ids and refuses duplicates, as `task add --id`.
    let d = tempfile::tempdir().unwrap();
    let l = jg_core::SqliteLedger::open(d.path()).unwrap();
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let (t, err) = call(
        "task_add",
        json!({"id": "hidden-show", "title": "Show hidden agents"}),
        &lead,
        &l,
        &i,
    );
    assert!(!err && t.starts_with("added task hidden-show"), "{t}");
    assert_eq!(
        l.get_task("hidden-show").unwrap().title,
        "Show hidden agents"
    );

    let (t, err) = call(
        "task_add",
        json!({"id": "hidden-show", "title": "again"}),
        &lead,
        &l,
        &i,
    );
    assert!(err && t.contains("task hidden-show already exists"), "{t}");
    let (t, err) = call(
        "task_add",
        json!({"id": "-bad id", "title": "x"}),
        &lead,
        &l,
        &i,
    );
    assert!(err && t.contains("is invalid"), "{t}");

    // Omitted (or blank): the next t<N>.
    for args in [
        json!({"title": "plain"}),
        json!({"id": " ", "title": "blank"}),
    ] {
        let (t, err) = call("task_add", args, &lead, &l, &i);
        assert!(!err, "{t}");
        let id = t
            .strip_prefix("added task ")
            .unwrap()
            .lines()
            .next()
            .unwrap();
        assert!(
            id.starts_with('t') && id[1..].chars().all(|c| c.is_ascii_digit()),
            "{t}"
        );
    }
    assert_eq!(l.list_tasks(None).unwrap().len(), 3);
}

// ───────────── leases ─────────────

#[test]
fn lease_list_and_extend() {
    let l = running_for("worker-1");
    l.leases.borrow_mut().push(Lease {
        glob: "docs/**".into(),
        task_id: "t9".into(),
        holder: "worker-2".into(),
        acquired_at: 0,
    });
    let i = FakeInbox::default();
    let (t, err) = call("lease_list", json!({}), &worker(), &l, &i);
    assert!(!err);
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v[0]["mine"], true);
    assert!(v[1].get("mine").is_none());

    let (t, err) = call(
        "lease_extend",
        json!({"glob":"Cargo.toml"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err && t.contains("t1") && t.contains("Cargo.toml"), "{t}");
    let (t, err) = call("lease_extend", json!({"glob":"docs/**"}), &worker(), &l, &i);
    assert!(err && t.contains("conflict"), "{t}");

    let idle = ident(Some("worker-3"), Some(Role::Worker));
    let (t, err) = call("lease_extend", json!({"glob":"x"}), &idle, &l, &i);
    assert!(err && t.contains("no current task"));

    let empty = FakeLedger::new();
    let (t, _) = call("lease_list", json!({}), &worker(), &empty, &i);
    assert_eq!(t, "no leases held");
}

// ───────────── link ─────────────

#[test]
fn link_send_calls_deliver_and_emits_event() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let seen: RefCell<Vec<(String, String)>> = RefCell::new(vec![]);
    let ok = |to: &str, text: &str| -> Result<()> {
        seen.borrow_mut().push((to.into(), text.into()));
        Ok(())
    };
    let (t, err) = call_with(
        "link_send",
        json!({"to":"worker-2","message":"I need src/a.rs"}),
        &worker(),
        &l,
        &i,
        Some(&ok),
    );
    assert!(!err && t.contains("delivered"), "{t}");
    let seen = seen.borrow();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].0, "worker-2");
    assert_eq!(
        seen[0].1,
        "[Link: 1 message(s) received]\n\nFrom \"worker-1\":\nI need src/a.rs\n"
    );
    assert_eq!(i.unread("worker-2").unwrap().len(), 1);
    let ev = l.events.borrow();
    assert_eq!(ev.len(), 1);
    assert_eq!(ev[0].0, "link.sent");
    assert_eq!(ev[0].1.as_deref(), Some("worker-1"));
    assert_eq!(ev[0].2["to"], "worker-2");
}

#[test]
fn link_send_deliver_failure_or_absent_is_queued() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let fail = |_: &str, _: &str| -> Result<()> { Err(Error::Other("busy".into())) };
    let (t, err) = call_with(
        "link_send",
        json!({"to":"lead","message":"hi"}),
        &worker(),
        &l,
        &i,
        Some(&fail),
    );
    assert!(!err);
    assert!(
        t.contains("queued; will be delivered on their next tool call"),
        "{t}"
    );
    let (t, err) = call(
        "link_send",
        json!({"to":"lead","message":"hi"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err && t.contains("queued"));
    assert_eq!(i.unread("lead").unwrap().len(), 2);

    let (t, err) = call("link_send", json!({"to":"lead"}), &worker(), &l, &i);
    assert!(err && t.contains("`message`"));
    let (t, err) = call(
        "link_send",
        json!({"to":"worker-1","message":"x"}),
        &worker(),
        &l,
        &i,
    );
    assert!(err && t.contains("yourself"));
}

#[test]
fn link_inbox_reads_and_acks() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let (t, err) = call("link_inbox", json!({}), &worker(), &l, &i);
    assert!(!err);
    assert_eq!(t, "inbox empty");
    i.send("lead", "worker-1", "a").unwrap();
    i.send("worker-2", "worker-1", "b").unwrap();
    i.send("lead", "worker-2", "not yours").unwrap();
    let (t, _) = call("link_inbox", json!({}), &worker(), &l, &i);
    assert!(t.starts_with("[Link: 2 message(s) received]"));
    assert!(!t.contains("not yours"));
    let (t, _) = call("link_inbox", json!({}), &worker(), &l, &i);
    assert_eq!(t, "inbox empty");
}

#[test]
fn link_list_marks_me_and_tasks() {
    let l = running_for("worker-1");
    for (n, r) in [("lead", Role::Lead), ("worker-1", Role::Worker)] {
        l.register_agent(AgentInfo {
            id: n.into(),
            name: n.into(),
            aliases: vec![],
            role: r,
            kind: "claude".into(),
            pane_id: None,
            status: "working".into(),
            context_used: Some(0.4213),
            last_seen: 0,
        })
        .unwrap();
    }
    let i = FakeInbox::default();
    let (t, err) = call("link_list", json!({}), &worker(), &l, &i);
    assert!(!err);
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v[0]["name"], "lead");
    assert_eq!(v[0]["task"], Value::Null);
    assert!(v[0].get("me").is_none());
    assert_eq!(v[1]["task"], "t1");
    assert_eq!(v[1]["me"], true);
    assert_eq!(v[1]["context_used"], 0.42);

    let (t, _) = call("link_list", json!({}), &worker(), &FakeLedger::new(), &i);
    assert_eq!(t, "no agents registered");
}

/// Fake candi: pane `w:p1` is alive and idle, every other pane is closed.
pub(crate) struct FakeProbe;
impl jg_runtime::PaneProbe for FakeProbe {
    fn probe_pane(&self, pane_id: &str) -> Result<bool> {
        Ok(pane_id == "w:p1")
    }
    fn probe_status(&self, _: &str) -> Result<String> {
        Ok("idle".into())
    }
}

/// `link_list` statuses: (name, pane) agents all "working" in the ledger.
pub(crate) fn listed_statuses(probe: Option<Probe>) -> Vec<(String, String)> {
    let l = FakeLedger::new();
    for (n, pane) in [
        ("lead", Some("w:p1")),
        ("worker-1", Some("w:p2")),
        ("worker-2", None),
    ] {
        l.register_agent(AgentInfo {
            id: n.into(),
            name: n.into(),
            aliases: vec![],
            role: Role::Worker,
            kind: "claude".into(),
            pane_id: pane.map(Into::into),
            status: "working".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    let input = format!("{}\n", call_msg("link_list", json!({})));
    let mut inp = std::io::Cursor::new(input.into_bytes());
    let mut out = Vec::new();
    let i = FakeInbox::default();
    serve_live(&mut inp, &mut out, &worker(), &l, &i, None, probe).unwrap();
    let reply: Value = serde_json::from_slice(&out).unwrap();
    let text = reply["result"]["content"][0]["text"].as_str().unwrap();
    let rows: Value = serde_json::from_str(text).unwrap();
    rows.as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["name"].as_str().unwrap().to_string(),
                r["status"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

pub(crate) fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// A closed pane shows `gone`, a live one candi's status; no pane recorded
/// keeps the ledger's status, as on the board.
#[test]
fn link_list_uses_runtime_liveness() {
    let probe = || Some(Box::new(FakeProbe) as Box<dyn jg_runtime::PaneProbe>);
    assert_eq!(
        listed_statuses(Some(&probe)),
        pairs(&[
            ("lead", "idle"),
            ("worker-1", "gone"),
            ("worker-2", "working")
        ])
    );
}

/// candi unreachable (probe gives nothing) or no probe at all: ledger statuses.
#[test]
fn link_list_without_runtime_shows_ledger() {
    let ledger_only = pairs(&[
        ("lead", "working"),
        ("worker-1", "working"),
        ("worker-2", "working"),
    ]);
    let unreachable = || None;
    assert_eq!(listed_statuses(Some(&unreachable)), ledger_only);
    assert_eq!(listed_statuses(None), ledger_only);
}

#[test]
fn heartbeat_validates_and_records() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let (t, err) = call(
        "heartbeat",
        json!({"context_used":0.5,"status":"working"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err);
    assert_eq!(t, "ok");
    let (t, err) = call("heartbeat", json!({"context_used":0.9}), &worker(), &l, &i);
    // High use is recorded but refuses nothing: compaction is the harness's job.
    assert!(!err, "{t}");
    assert_eq!(t, "ok");
    let (_, err) = call("heartbeat", json!({}), &worker(), &l, &i);
    assert!(!err);
    let (t, err) = call("heartbeat", json!({"context_used":1.5}), &worker(), &l, &i);
    assert!(err && t.contains("between 0 and 1"));
    let (_, err) = call(
        "heartbeat",
        json!({"context_used":"half"}),
        &worker(),
        &l,
        &i,
    );
    assert!(err);
    let hb = l.heartbeats.borrow();
    assert_eq!(hb.len(), 3);
    assert_eq!(
        hb[0],
        ("worker-1".into(), Some("working".into()), Some(0.5))
    );
    assert_eq!(hb[2], ("worker-1".into(), None, None));
}

#[test]
fn tail_is_char_safe() {
    let s = "é".repeat(5000);
    let t = tail(&s, 40, 2000);
    assert_eq!(t.chars().count(), 2001);
}

/// D10: a non-assignee's task_done must not consume its own inbox.
#[test]
fn task_done_by_non_assignee_keeps_inbox() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    i.send("lead", "worker-2", "for worker-2").unwrap();
    let w2 = ident(Some("worker-2"), Some(Role::Worker));
    let (t, err) = call("task_done", json!({"id":"t1"}), &w2, &l, &i);
    assert!(err && t.contains("assigned to worker-1"), "{t}");
    assert_eq!(i.unread("worker-2").unwrap().len(), 1);
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);
}

/// D7: sending to an unregistered agent is stored but warns.
#[test]
fn link_send_unknown_agent_warns() {
    let l = FakeLedger::new();
    let i = FakeInbox::default();
    let (t, err) = call(
        "link_send",
        json!({"to":"ghost","message":"hi"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err && t.contains("no such agent yet"), "{t}");
    assert_eq!(i.unread("ghost").unwrap().len(), 1);
    l.register_agent(AgentInfo {
        id: "worker-2".into(),
        name: "worker-2".into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "pi".into(),
        pane_id: None,
        status: "idle".into(),
        context_used: None,
        last_seen: 0,
    })
    .unwrap();
    let (t, _) = call(
        "link_send",
        json!({"to":"worker-2","message":"hi"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!t.contains("no such agent"), "{t}");
}

// ───────────── project memory ─────────────

#[test]
fn task_next_attaches_project_memory() {
    let l = FakeLedger::with_tasks(vec![task("t1", TaskStatus::Queued)]);
    let i = FakeInbox::default();
    let (t, err) = call("task_next", json!({}), &worker(), &l, &i);
    assert!(!err, "{t}");
    assert!(t.contains("Project memory for these paths (fake)"), "{t}");
    let (t, _) = call("task_current", json!({}), &worker(), &l, &i);
    assert!(t.contains("Project memory for these paths"), "{t}");
}

#[test]
fn task_done_records_learnings_before_finishing() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let learnings = json!([
        {"kind": "decision", "title": "Use SQLite", "body": "one file", "about": ["src/t1/**"]},
        {"kind": "gotcha", "title": "IDs are strings", "body": "not ints"},
    ]);
    let (t, err) = call(
        "task_done",
        json!({"learnings": learnings}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert!(t.contains("Recorded 2 memory node(s)"), "{t}");
    let added = l.mem_added.borrow();
    assert_eq!(added.len(), 1);
    let (by, ls, status) = &added[0];
    assert_eq!(by.task.as_deref(), Some("t1"));
    assert_eq!(by.agent.as_deref(), Some("worker-1"));
    assert_eq!(ls[0].about, vec!["src/t1/**"]);
    // Written while the task was still running, i.e. before the commit.
    assert_eq!(*status, Some(TaskStatus::Running));
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Done);
}

#[test]
fn task_done_passes_commit_fields() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let commit = json!({
        "context": "t1", "what": "w", "why": "y", "tradeoff": "t", "caveats": "none"
    });
    let (t, err) = call("task_done", json!({"commit": commit}), &worker(), &l, &i);
    assert!(!err, "{t}");
    let c = l.commit.borrow().clone().unwrap();
    assert_eq!(c.what.as_deref(), Some("w"));
    assert_eq!(c.caveats.as_deref(), Some("none"));
    // Without `commit`: empty fields (the plain message).
    let l = running_for("worker-1");
    let (_, err) = call("task_done", json!({}), &worker(), &l, &i);
    assert!(!err);
    assert!(l.commit.borrow().clone().unwrap().is_empty());
}

#[test]
fn task_done_bad_commit_refuses_without_finishing() {
    let i = FakeInbox::default();
    for bad in [json!("text"), json!({"whatever": "x"}), json!({"what": 3})] {
        let l = running_for("worker-1");
        let (t, err) = call("task_done", json!({"commit": bad}), &worker(), &l, &i);
        assert!(err, "{bad}: {t}");
        assert!(t.contains("commit"), "{t}");
        assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);
    }
}

/// Stray files refuse task_done before the learnings are written and
/// before the gate; allow_stray with a reason passes it to finish_opts.
#[test]
fn task_done_refuses_stray_files_unless_allowed() {
    let i = FakeInbox::default();
    let l = running_for("worker-1");
    *l.stray.borrow_mut() = vec!["gen/out.rs".into()];
    let learnings = json!([{"kind": "fact", "title": "x", "body": "y"}]);
    let (t, err) = call(
        "task_done",
        json!({"learnings": learnings, "allow_stray": " "}),
        &worker(),
        &l,
        &i,
    );
    assert!(err, "{t}");
    assert!(
        t.contains("task_done refused") && t.contains("gen/out.rs"),
        "{t}"
    );
    assert!(
        t.contains("lease_extend") && t.contains("allow_stray"),
        "{t}"
    );
    assert!(l.mem_added.borrow().is_empty());
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);

    let (t, err) = call(
        "task_done",
        json!({"learnings": learnings, "allow_stray": "the human's edit"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert_eq!(l.mem_added.borrow().len(), 1);
    assert_eq!(l.allow_stray.borrow().as_deref(), Some("the human's edit"));
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Done);
}

#[test]
fn task_done_schema_has_commit_fields() {
    let tools = tool_defs();
    let td = tools.iter().find(|t| t["name"] == "task_done").unwrap();
    let props = &td["inputSchema"]["properties"]["commit"]["properties"];
    for k in ["context", "what", "why", "tradeoff", "caveats"] {
        assert!(props[k].is_object(), "{k}: {td}");
    }
}

#[test]
fn task_done_bad_learnings_refuse_without_finishing() {
    let i = FakeInbox::default();
    for bad in [
        json!("not a list"),
        json!([{"kind": "fact", "title": "x"}]),
        json!([{"kind": "fact", "title": "x", "body": "y", "extra": 1}]),
        json!([{"kind": "diary", "title": "x", "body": "y"}]),
    ] {
        let l = running_for("worker-1");
        let (t, err) = call("task_done", json!({"learnings": bad}), &worker(), &l, &i);
        assert!(err, "{bad}: {t}");
        assert!(t.contains("learnings"), "{t}");
        assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);
    }
}

#[test]
fn mem_tools() {
    let l = running_for("worker-1");
    let i = FakeInbox::default();
    let w = worker();
    let (t, err) = call(
        "mem_search",
        json!({"query": "sqlite", "path": "src/a.rs", "limit": 3}),
        &w,
        &l,
        &i,
    );
    assert!(!err, "{t}");
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v[0]["id"], "01A");
    assert!(v[0]["title"].as_str().unwrap().contains("limit 3"));
    assert_eq!(v[1]["linked_from"], "01A");
    let (t, err) = call("mem_search", json!({"limit": 0}), &w, &l, &i);
    assert!(err && t.contains("limit"), "{t}");

    let (t, err) = call("mem_get", json!({"id": "01A"}), &w, &l, &i);
    assert!(!err, "{t}");
    let v: Value = serde_json::from_str(&t).unwrap();
    assert_eq!(v["head"], true);
    assert_eq!(v["older_versions"][0]["id"], "019");
    assert_eq!(v["linked"][0]["id"], "01B");
    let (t, err) = call("mem_get", json!({"id": "nope"}), &w, &l, &i);
    assert!(err && t.contains("not found"), "{t}");

    let (t, err) = call(
        "mem_add",
        json!({"kind": "convention", "title": "Errors via thiserror", "body": "always"}),
        &w,
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert!(t.contains("committed with task t1"), "{t}");
    assert_eq!(l.mem_added.borrow()[0].0.task.as_deref(), Some("t1"));
    // No current task: refused.
    let other = ident(Some("worker-9"), Some(Role::Worker));
    let (t, err) = call(
        "mem_add",
        json!({"kind": "fact", "title": "x", "body": "y"}),
        &other,
        &l,
        &i,
    );
    assert!(err && t.contains("no current task"), "{t}");
}

#[test]
fn task_wait_tool() {
    let l = running_for("worker-1");
    l.tasks.borrow_mut().push(task("t2", TaskStatus::Running));
    let mut done = task("t3", TaskStatus::Done);
    done.note = Some("abc123".into());
    l.tasks.borrow_mut().push(done);
    let i = FakeInbox::default();
    // Needs a target.
    let (t, err) = call("task_wait", json!({"reason": "x"}), &worker(), &l, &i);
    assert!(err && t.contains("`on`") && t.contains("`path`"), "{t}");
    // Nothing to wait for: carry on, still running.
    let (t, err) = call(
        "task_wait",
        json!({"on": "t3", "reason": "x"}),
        &worker(),
        &l,
        &i,
    );
    assert!(
        !err && t.contains("not waiting") && t.contains("t3 is already done"),
        "{t}"
    );
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Running);
    // Own task: refused, as an error result.
    let (t, err) = call(
        "task_wait",
        json!({"on": "t1", "reason": "x"}),
        &worker(),
        &l,
        &i,
    );
    assert!(err && t.contains("your own task"), "{t}");
    // Waits; leases kept; told to stop.
    let (t, err) = call(
        "task_wait",
        json!({"on": "t2", "reason": "needs the store"}),
        &worker(),
        &l,
        &i,
    );
    assert!(!err, "{t}");
    assert!(
        t.contains("task t1 is now waiting on t2") && t.contains("End your turn"),
        "{t}"
    );
    // Waiting on a task: hinted that its WIP cannot fail the isolated gate.
    assert!(
        t.contains("your gate runs isolated")
            && t.contains("other tasks' WIP doesn't affect it")
            && t.contains("call task_done instead"),
        "{t}"
    );
    assert_eq!(l.get_task("t1").unwrap().status, TaskStatus::Waiting);
    assert_eq!(l.leases.borrow().len(), 1);
    assert!(l
        .events
        .borrow()
        .iter()
        .any(|e| e.0 == "task.waiting" && e.2["reason"] == "needs the store"));
    // task_next while waiting: no new task, told to stop.
    let (t, err) = call("task_next", json!({}), &worker(), &l, &i);
    assert!(
        !err && t.contains("is waiting") && t.contains("End your turn"),
        "{t}"
    );
    // Without a current task.
    let l = FakeLedger::new();
    let (t, err) = call(
        "task_wait",
        json!({"on": "t2", "reason": "x"}),
        &worker(),
        &l,
        &i,
    );
    assert!(err && t.contains("no current task"), "{t}");
}

#[test]
fn agent_rename_is_lead_only_and_tells_the_team() {
    let l = FakeLedger::new();
    for (n, r) in [("lead", Role::Lead), ("worker-1", Role::Worker)] {
        l.register_agent(AgentInfo {
            id: n.into(),
            name: n.into(),
            aliases: vec![],
            role: r,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
    }
    let i = FakeInbox::default();
    let lead = ident(Some("lead"), Some(Role::Lead));
    let (t, err) = call(
        "agent_rename",
        json!({"agent": "worker-1", "name": "w1b"}),
        &worker(),
        &l,
        &i,
    );
    assert!(err && t.contains("only the lead"), "{t}");
    assert!(i.msgs.borrow().is_empty());
    let (t, err) = call(
        "agent_rename",
        json!({"agent": "worker-1", "name": "w1b"}),
        &lead,
        &l,
        &i,
    );
    assert!(!err, "{t}");
    let bodies: Vec<String> = i.msgs.borrow().iter().map(|m| m.body.clone()).collect();
    assert!(
        bodies.iter().any(|b| {
            b.contains("worker-1 is now w1b") && b.contains("messages to worker-1 still arrive")
        }),
        "{bodies:?}"
    );
    assert!(
        bodies
            .iter()
            .any(|b| b.contains("You were renamed") && b.contains("w1b")),
        "{bodies:?}"
    );
    assert_eq!(l.get_agent("worker-1").unwrap().name, "w1b");
}

//! `task *`, `lease list`, `diff`, `agent register`.
use crate::project::Project;
use crate::style::*;
use crate::TaskCmd;
use anyhow::{bail, Context};
use clap::Args;
use jg_proto::*;
use serde_json::{json, Value};
use std::io::IsTerminal;

pub mod revert;

/// The repo's commit convention lines for `task done`: rendered into the
/// task commit after the goal as `Context:` … `Caveats:`.
#[derive(Args, Default)]
pub struct CommitArgs {
    /// Commit `Context:` line: the task, plan or problem this answers.
    #[arg(long)]
    pub context: Option<String>,
    /// Commit `What:` line: what changed.
    #[arg(long)]
    pub what: Option<String>,
    /// Commit `Why:` line: why it changed this way.
    #[arg(long)]
    pub why: Option<String>,
    /// Commit `Tradeoff:` line: what was given up and why.
    #[arg(long)]
    pub tradeoff: Option<String>,
    /// Commit `Caveats:` line: limits, follow-ups, risks.
    #[arg(long)]
    pub caveats: Option<String>,
}

impl From<CommitArgs> for CommitFields {
    fn from(c: CommitArgs) -> Self {
        CommitFields {
            context: c.context,
            what: c.what,
            why: c.why,
            tradeoff: c.tradeoff,
            caveats: c.caveats,
        }
    }
}

#[derive(Args)]
pub struct AddArgs {
    #[arg(long)]
    pub title: String,
    #[arg(long, default_value = "")]
    pub goal: String,
    /// Lease globs, comma separated.
    #[arg(long, value_delimiter = ',')]
    pub paths: Vec<String>,
    /// Dependency task ids, comma separated.
    #[arg(long, value_delimiter = ',')]
    pub deps: Vec<String>,
    /// Route to an agent kind: claude | pi.
    #[arg(long)]
    pub agent: Option<String>,
    /// Route to agents started with this jonggrang.yaml profile.
    #[arg(long)]
    pub profile: Option<String>,
    /// Gate command run from the project root by `task done`.
    #[arg(long)]
    pub accept: Option<String>,
    /// Review lanes this task needs, comma separated (e.g. `code,security`),
    /// instead of the team's `review:` block.
    #[arg(long, value_delimiter = ',')]
    pub reviews: Option<Vec<String>>,
    /// lead | worker | reviewer.
    #[arg(long, default_value = "worker")]
    pub role: String,
    /// Explicit id (default: t<N>).
    #[arg(long)]
    pub id: Option<String>,
}

pub fn print_json(v: &impl serde::Serialize) {
    println!(
        "{}",
        serde_json::to_string_pretty(v).unwrap_or_else(|_| "null".into())
    );
}

/// The agent a task command acts for ([`crate::identity::acting_agent`]):
/// an agent ancestor wins over `--agent` and `JG_AGENT`.
fn agent_required(p: &Project, flag: Option<String>) -> anyhow::Result<String> {
    crate::identity::acting_agent(p, flag).context("no agent: pass --agent <name> or set JG_AGENT")
}

pub fn run(p: &Project, cmd: TaskCmd, json: bool) -> anyhow::Result<i32> {
    let l = &p.ledger;
    match cmd {
        TaskCmd::Import(a) => crate::github::import(p, a, json),
        TaskCmd::Add(a) => {
            crate::identity::require_lead(p, None, "task add")?;
            let role = Role::parse(&a.role).context("--role must be lead, worker or reviewer")?;
            if let Some(prof) = a.profile.as_deref() {
                let team = crate::team::Team::load_or_default(&p.root)?;
                if !team.is_profile(prof) {
                    anyhow::bail!(
                        "unknown profile {prof:?}: the team's profiles are {}",
                        if team.profiles.is_empty() {
                            "none".to_string()
                        } else {
                            team.profiles.keys().cloned().collect::<Vec<_>>().join(", ")
                        }
                    );
                }
            }
            let size = jg_core::tasksize::size_warnings(&p.root, &a.paths, &a.goal);
            let nt = NewTask {
                id: a.id,
                title: a.title,
                goal: a.goal,
                role,
                paths: a.paths,
                deps: a.deps,
                agent: a.agent,
                profile: a.profile,
                graph: None,
                accept: a.accept,
                preview: None,
                reviews: a.reviews.map(|v| {
                    v.into_iter()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                }),
            };
            // An agent running `task add` (a pi lead does) is named on the
            // task.added event, as with the MCP `task_add`.
            let by = std::env::var("JG_AGENT").ok().filter(|a| !a.is_empty());
            let t = l.add_task_by(nt, by.as_deref())?;
            let warning = jg_core::tasksize::warning_text(&t.id, &size);
            if json {
                let mut v = serde_json::to_value(named(l, &t))?;
                if !size.is_empty() {
                    v["size_warnings"] = json!(size);
                }
                print_json(&v);
            } else {
                println!("{} {}  {}", green("+"), bold(&t.id), t.title);
            }
            // Never a refusal: the task is added; the lead decides.
            if let Some(w) = warning {
                eprintln!("{}", yellow(&w));
            }
            Ok(0)
        }
        TaskCmd::List { status } => {
            let st = match status {
                Some(s) => Some(TaskStatus::parse(&s).with_context(|| {
                    format!("unknown status {s:?}: queued, claimed, running, review, blocked, done")
                })?),
                None => None,
            };
            let tasks = l.list_tasks(st)?;
            // Ready as task_next sees it: deps done and no other task's lease
            // in the way (those show `waits lease: <task>`).
            let (ready, held) = crate::board::claimable(&l.ready_tasks()?, &l.leases()?);
            if json {
                let v: Vec<Value> = tasks
                    .iter()
                    .map(|t| {
                        with_ready(
                            &named(l, t),
                            ready.contains(&t.id),
                            held.get(&t.id).map(String::as_str),
                        )
                    })
                    .collect();
                print_json(&v);
            } else if tasks.is_empty() {
                println!("{}", dim("no tasks"));
            } else {
                let id_w = id_width(tasks.iter().map(|t| t.id.as_str()));
                for t in &tasks {
                    let lease = held.get(&t.id).map(String::as_str);
                    println!(
                        "{}",
                        task_line(&named(l, t), ready.contains(&t.id), lease, id_w)
                    );
                }
            }
            Ok(0)
        }
        TaskCmd::Get { id } => {
            if jg_core::peertask::split_proxy(&id).is_some() {
                let (v, st) = peer_task(l, &id)?;
                if json {
                    print_json(&v);
                } else {
                    print_peer_task(&v, st);
                }
                return Ok(0);
            }
            let t = l.get_task(&id)?;
            let (ready, held) = crate::board::claimable(&l.ready_tasks()?, &l.leases()?);
            let lease = held.get(&t.id).map(String::as_str);
            let ready = ready.contains(&t.id);
            if json {
                print_json(&with_ready(&named(l, &t), ready, lease));
            } else {
                print_task(
                    &named(l, &t),
                    ready,
                    lease,
                    &l.touched(&t.id).unwrap_or_default(),
                );
                if let Some(g) = l.last_gate_rerun(&t.id).ok().flatten() {
                    println!("    {} {}", dim("gate run"), jg_core::gate::rerun_line(&g));
                }
            }
            Ok(0)
        }
        TaskCmd::Next { who } => {
            let me = agent_required(p, who.agent)?;
            if let Some(t) = l.current_task(&me)? {
                if json {
                    print_json(&named(l, &t));
                } else {
                    println!(
                        "{} {} already has {}; finish it first",
                        yellow("!"),
                        me,
                        bold(&t.id)
                    );
                    print_task(&named(l, &t), false, None, &[]);
                }
                return Ok(0);
            }
            match l.next_task(&me)? {
                Some(t) => {
                    if json {
                        print_json(&with_memory(p, &named(l, &t)));
                    } else {
                        println!("{} {} claimed {}", green("✔"), me, bold(&t.id));
                        print_task(&named(l, &t), false, None, &[]);
                        print_memory(p, &t);
                    }
                }
                None => {
                    if json {
                        println!("null");
                    } else {
                        println!("{}", dim("no task ready for you"));
                    }
                }
            }
            Ok(0)
        }
        TaskCmd::Current { who } => {
            let me = agent_required(p, who.agent)?;
            match l.current_task(&me)? {
                Some(t) if json => print_json(&with_memory(p, &named(l, &t))),
                Some(t) => {
                    print_task(
                        &named(l, &t),
                        false,
                        None,
                        &l.touched(&t.id).unwrap_or_default(),
                    );
                    print_memory(p, &t);
                }
                None if json => println!("null"),
                None => println!("{}", dim(&format!("{me} has no current task"))),
            }
            Ok(0)
        }
        TaskCmd::Done {
            id,
            learnings,
            allow_stray,
            commit,
            who,
        } => {
            let opts = DoneOpts {
                learnings,
                allow_stray,
                commit: commit.into(),
            };
            let code = done(p, id, opts, who.agent, json)?;
            crate::github::sync_quiet(p);
            Ok(code)
        }
        TaskCmd::Block { reason, who } => {
            let me = agent_required(p, who.agent)?;
            if reason.trim().is_empty() {
                bail!("a reason is required");
            }
            let cur = l
                .current_task(&me)?
                .with_context(|| format!("{me} has no current task"))?;
            let t = l.set_status(&cur.id, TaskStatus::Blocked, Some(&reason))?;
            if json {
                print_json(&named(l, &t));
            } else {
                println!(
                    "{} {} blocked: {}  {}",
                    red("■"),
                    bold(&t.id),
                    reason,
                    dim("(leases released)")
                );
            }
            Ok(0)
        }
        TaskCmd::Handoff { note, to, who } => {
            let me = agent_required(p, who.agent)?;
            let cur = l
                .current_task(&me)?
                .with_context(|| format!("{me} has no current task"))?;
            let note = match note.filter(|n| !n.trim().is_empty()) {
                Some(n) => n,
                None => l
                    .task_note(&cur.id)?
                    .map(|n| n.text)
                    .filter(|n| !n.trim().is_empty())
                    .with_context(|| {
                        format!(
                            "task {} has no checkpoint note to reuse: pass --note",
                            cur.id
                        )
                    })?,
            };
            let done = l.handoff_task(&me, &note, to.as_deref())?;
            if let Some(a) = &done.to {
                p.inbox.send(
                    &me,
                    &a.id,
                    &format!(
                        "{} handed you task {} without finishing it. Touched files stayed with \
                         the task; you get its leases when you claim it. Note: {}\nCall \
                         task_next — you are offered it first.",
                        done.from_name,
                        done.task.id,
                        note.trim()
                    ),
                )?;
            }
            if json {
                print_json(&named(l, &done.task));
            } else {
                let whom = done
                    .to
                    .as_ref()
                    .map(|a| format!("to {}", a.name))
                    .unwrap_or_else(|| "back to the queue".into());
                println!(
                    "{} {} handed off {whom}  {}",
                    yellow("⇄"),
                    bold(&done.task.id),
                    dim("(leases released; restart fresh before the next claim)")
                );
            }
            Ok(0)
        }
        TaskCmd::Wait {
            on,
            path,
            reason,
            who,
        } => {
            let me = agent_required(p, who.agent)?;
            if on.is_none() && path.is_none() {
                bail!("give --on <task> and/or --path <path>");
            }
            let r = l.wait_task(&me, on.as_deref(), path.as_deref(), &reason)?;
            if json {
                print_json(&r);
                return Ok(0);
            }
            match r {
                WaitResult::Ready { message } => {
                    println!("{} not waiting: {message}", green("▶"))
                }
                WaitResult::Waiting { wait } => {
                    let what = [
                        wait.on_task.clone(),
                        wait.on_path.as_ref().map(|p| format!("`{p}`")),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" and ");
                    println!(
                        "{} {} waiting on {what}  {}",
                        blue("◔"),
                        bold(&wait.task_id),
                        dim("(leases kept; end your turn, you will be woken)")
                    );
                }
            }
            Ok(0)
        }
        TaskCmd::Retry { id } => {
            crate::identity::require_lead(p, None, "task retry")?;
            let t = l.retry(&id)?;
            if json {
                print_json(&named(l, &t));
            } else {
                println!("{} {} queued again", cyan("↺"), bold(&t.id));
            }
            Ok(0)
        }
        TaskCmd::Cancel {
            id,
            reason,
            replaced_by,
            who,
        } => {
            let code = cancel(p, &id, &reason, replaced_by.as_deref(), who.agent, json)?;
            crate::github::sync_quiet(p);
            Ok(code)
        }
        TaskCmd::Revert(a) => revert::run(p, a, json),
    }
}

/// `task cancel`: lead (or a human, no agent set) only. The assignee of an
/// active task gets a link message, delivered at once when candi runs.
fn cancel(
    p: &Project,
    id: &str,
    reason: &str,
    replaced_by: Option<&str>,
    agent: Option<String>,
    json: bool,
) -> anyhow::Result<i32> {
    let by =
        crate::identity::require_lead(p, agent, "task cancel")?.unwrap_or_else(|| "human".into());
    let r = p.ledger.cancel_task_with(id, &by, reason, replaced_by)?;
    let names = AgentNames::of(&p.ledger);
    let mut told = None;
    if let Some(a) = &r.assignee {
        let body = jg_core::cancel::assignee_notice(&r.task, names.name(&by));
        let msg = p.inbox.send(crate::engine::JONGGRANG, &a.id, &body)?;
        let _ = p.ledger.emit(
            "link.sent",
            None,
            Some(crate::engine::JONGGRANG),
            json!({"to": a.id, "message_id": msg.id}),
        );
        if let Some(h) = crate::link::candi_at(&p.root) {
            let _ = crate::link::deliver_pending(&h, p, &a.id);
        }
        told = Some(a.name.clone());
    }
    if json {
        print_json(&json!({
            "task": named(&p.ledger, &r.task),
            "from": r.from.as_str(),
            "released": r.released,
            "assignee": told,
            "blocked": r.blocked,
            "replaced_by": r.replaced_by,
            "kept_memory": r.kept_memory,
            "left_dirty": r.left_dirty,
        }));
        return Ok(0);
    }
    println!(
        "{} {} cancelled (was {}): {}",
        dim("⊘"),
        bold(&r.task.id),
        r.from.as_str(),
        r.task.note.as_deref().unwrap_or("")
    );
    if r.released > 0 {
        println!("  {}", dim(&format!("{} lease(s) released", r.released)));
    }
    if let Some(n) = told {
        println!("  {}", dim(&format!("{n} is idle now and was told")));
    }
    for b in &r.blocked {
        println!(
            "  {} {} blocked: {}",
            red("■"),
            bold(b),
            jg_core::cancel::dep_note(id)
        );
    }
    if let Some(line) = jg_core::cancel::kept_memory_line(&r) {
        println!("  {}", dim(&line));
    }
    Ok(0)
}

/// `task done`: refused while the agent has unread link messages (the batch
/// is shown and acknowledged); exit 1 when the gate fails.
struct DoneOpts {
    learnings: Option<String>,
    allow_stray: Option<String>,
    commit: CommitFields,
}

fn done(
    p: &Project,
    id: Option<String>,
    opts: DoneOpts,
    agent: Option<String>,
    json: bool,
) -> anyhow::Result<i32> {
    let DoneOpts {
        learnings,
        allow_stray,
        commit,
    } = opts;
    let allow_stray = allow_stray.filter(|r| !r.trim().is_empty());
    let l = &p.ledger;
    let me = agent_required(p, agent)?;
    let learnings = parse_learnings(learnings.as_deref())?;
    let id = match id {
        Some(id) => id,
        None => {
            l.current_task(&me)?
                .with_context(|| format!("{me} has no current task"))?
                .id
        }
    };
    // Refuse a non-assignee before touching the caller's inbox. `me` may
    // be an id, a name or an alias: compare ids.
    let t = l.get_task(&id)?;
    let my_id = canon_agent(l, &me);
    if t.assignee.as_deref() != Some(my_id.as_str()) {
        let names = AgentNames::of(l);
        bail!(
            "task {id} is assigned to {}, not {}",
            t.assignee
                .as_deref()
                .map(|a| names.name(a))
                .unwrap_or("nobody"),
            names.name(&my_id)
        );
    }
    if !t.status.is_active() {
        bail!("task {id} is {}, not claimed/running", t.status.as_str());
    }
    if let Some(batch) = jg_link::take_batch(
        &p.inbox,
        &me,
        jg_link::BATCH_MAX_MSGS,
        jg_link::BATCH_MAX_CHARS,
    )? {
        let msg = "task done refused: you had unread link messages (now marked read). \
                   Act on them, then run task done again.";
        if json {
            print_json(&json!({"refused": msg, "task": id, "messages": batch}));
        } else {
            println!("{} {msg}\n\n{batch}", red("✗"));
        }
        return Ok(1);
    }
    // Before the learnings are written: a refusal must leave nothing behind.
    if allow_stray.is_none() {
        let stray = l.stray_paths(&id)?;
        if !stray.is_empty() {
            let msg = format!(
                "task done refused: {}",
                jg_core::stray::refusal(&id, &stray)
            );
            if json {
                print_json(&json!({"refused": msg, "task": id, "stray": stray}));
            } else {
                println!("{} {msg}", red("✗"));
            }
            return Ok(1);
        }
    }
    // Written (and recorded as touched) before finish, so the task's commit
    // includes them.
    let nodes = if learnings.is_empty() {
        vec![]
    } else {
        let by = MemBy {
            agent: Some(me.clone()),
            task: Some(id.clone()),
            branch: None,
        };
        l.mem_add(&by, &learnings)
            .context("learnings refused; nothing was finished")?
    };
    if !json {
        for n in &nodes {
            println!(
                "{} {} {}  {}",
                green("+"),
                crate::memory::kind_glyph(&n.kind),
                bold(&n.title),
                dim(&format!("memory {}", n.id))
            );
        }
        if let Some(a) = &t.accept {
            eprintln!("{} {} gate: {}", dim("…"), bold(&id), dim(a));
        }
    }
    let (t, gate) = l.finish_opts(&id, &me, &commit, allow_stray.as_deref())?;
    if !json {
        if let Some(i) = &gate.isolated {
            println!(
                "  {} gate run: {}",
                dim("…"),
                jg_core::gate::isolated_line(i)
            );
        }
    }
    if json {
        print_json(&json!({"task": t, "gate": gate, "memory": nodes}));
    } else if gate.passed {
        let commit = t
            .note
            .as_deref()
            .map(|c| format!("  commit {}", cyan(c)))
            .unwrap_or_default();
        println!(
            "{} {} done{commit}  {}",
            green("✔"),
            bold(&t.id),
            dim("(leases released)")
        );
        for p in &gate.left_out {
            println!("  {} not committed: {p}", yellow("⚠"));
        }
    } else {
        println!(
            "{} {} gate failed: task is now {}\n{}",
            red("✗"),
            bold(&t.id),
            red(t.status.as_str()),
            tail(&gate.output, 170)
        );
    }
    Ok(if gate.passed { 0 } else { 1 })
}

/// `--learnings`: a JSON list, or `@FILE` holding one.
fn parse_learnings(arg: Option<&str>) -> anyhow::Result<Vec<Learning>> {
    let Some(a) = arg.map(str::trim).filter(|a| !a.is_empty()) else {
        return Ok(vec![]);
    };
    let text = match a.strip_prefix('@') {
        Some(f) => std::fs::read_to_string(f).with_context(|| format!("read {f}"))?,
        None => a.to_string(),
    };
    serde_json::from_str(&text).context(
        "--learnings must be a JSON list of {kind, title, body, about?, links?, supersedes?}",
    )
}

/// Task JSON plus its project memory (`memory`, when any matches).
fn with_memory(p: &Project, t: &Task) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    if let Ok(Some(m)) = p
        .ledger
        .mem_context(&t.paths, jg_core::memory::CONTEXT_CHARS)
    {
        v["memory"] = json!(m);
    }
    v
}

fn print_memory(p: &Project, t: &Task) {
    if let Ok(Some(m)) = p
        .ledger
        .mem_context(&t.paths, jg_core::memory::CONTEXT_CHARS)
    {
        println!();
        for line in m.lines() {
            println!("    {}", dim(line));
        }
    }
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.trim_end().lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// `t` with its assignee (an agent id) shown by the agent's current name.
fn named(l: &dyn Ledger, t: &Task) -> Task {
    let mut t = t.clone();
    if let Some(a) = &t.assignee {
        t.assignee = Some(AgentNames::of(l).name(a).to_string());
    }
    t
}

/// `ready`: task_next would hand it out now. `lease`: the task whose lease
/// blocks this dep-ready one.
fn with_ready(t: &Task, ready: bool, lease: Option<&str>) -> Value {
    let mut v = serde_json::to_value(t).unwrap_or(Value::Null);
    if let Value::Object(m) = &mut v {
        m.insert("ready".into(), json!(ready));
        if let Some(h) = lease {
            m.insert("waits_lease".into(), json!(h));
        }
    }
    v
}

fn task_line(t: &Task, ready: bool, lease: Option<&str>, id_w: usize) -> String {
    let icon = status_color(t.status, status_icon(t.status));
    let st = status_color(t.status, &format!("{:<9}", t.status.as_str()));
    let who = t
        .assignee
        .as_deref()
        .map(magenta)
        .unwrap_or_else(|| dim("—"));
    let extra = if t.status == TaskStatus::Queued {
        if ready {
            cyan("ready")
        } else if let Some(h) = lease {
            yellow(&format!("waits lease: {h}"))
        } else {
            dim(&format!("waits {}", t.deps.join(",")))
        }
    } else {
        String::new()
    };
    format!(
        "{icon} {} {st} {}  {}  {extra}",
        bold(&id_cell(&t.id, id_w)),
        pad(&trunc(&t.title, 34), 34),
        pad(&who, 10)
    )
}

fn print_task(t: &Task, ready: bool, lease: Option<&str>, touched: &[Touched]) {
    println!("{}", task_line(t, ready, lease, id_width([t.id.as_str()])));
    let kv = |k: &str, v: String| println!("    {} {v}", dim(&format!("{k:<8}")));
    if !t.goal.trim().is_empty() {
        kv("goal", t.goal.trim().to_string());
    }
    if !t.paths.is_empty() {
        kv("paths", t.paths.join("  "));
    }
    if !t.deps.is_empty() {
        kv("deps", t.deps.join(", "));
    }
    if let Some(a) = &t.agent {
        kv("route", a.clone());
    }
    if t.role != Role::Worker {
        kv("role", t.role.as_str().into());
    }
    if let Some(a) = &t.accept {
        kv("gate", a.clone());
    }
    if let Some(r) = &t.reviews {
        kv(
            "reviews",
            if r.is_empty() {
                "none".into()
            } else {
                r.join(", ")
            },
        );
    }
    if let Some(n) = &t.note {
        kv("note", tail(n, 6));
    }
    if !touched.is_empty() {
        kv(
            "touched",
            touched
                .iter()
                .map(|x| x.path.as_str())
                .collect::<Vec<_>>()
                .join("  "),
        );
    }
}

pub fn lease_list(p: &Project, json: bool) -> anyhow::Result<i32> {
    // Holders are agent ids: show their current names.
    let names = AgentNames::of(&p.ledger);
    let leases: Vec<Lease> = p
        .ledger
        .leases()?
        .into_iter()
        .map(|mut l| {
            l.holder = names.name(&l.holder).to_string();
            l
        })
        .collect();
    if json {
        print_json(&leases);
    } else if leases.is_empty() {
        println!("{}", dim("no leases held"));
    } else {
        let w = leases
            .iter()
            .map(|l| l.glob.chars().count())
            .max()
            .unwrap_or(0);
        let id_w = id_width(leases.iter().map(|l| l.task_id.as_str()));
        for l in &leases {
            println!(
                "{}  {}  {}  {}",
                pad(&l.glob, w),
                bold(&id_cell(&l.task_id, id_w)),
                magenta(&pad(&l.holder, 10)),
                dim(&ago(l.acquired_at))
            );
        }
    }
    Ok(0)
}

pub fn diff(p: &Project, id: &str, json: bool) -> anyhow::Result<i32> {
    let td = jg_core::task_diff(&p.ledger, id)?;
    if json {
        print_json(&json!({
            "task": id,
            "source": td.source.as_str(),
            "commit": td.commit,
            "untouched": td.untouched,
            "diff": td.text,
        }));
        return Ok(0);
    }
    let d = &td.text;
    if let Some(c) = &td.commit {
        println!("{}", dim(&format!("{id}: commit {c}")));
    }
    if d.is_empty() {
        println!("{}", dim(&format!("{id}: no changes")));
        return Ok(0);
    }
    // On a terminal: the full-screen diff viewer (the same one the board
    // and `jonggrang files` use). Piped, or with --json: plain text.
    if std::io::stdout().is_terminal() && std::io::stdin().is_terminal() {
        let title = p
            .ledger
            .get_task(id)
            .map(|t| format!("{id} · {}", t.title))
            .unwrap_or_else(|_| id.to_string());
        let mut text = String::new();
        if let Some(c) = &td.commit {
            text.push_str(&format!("commit {c}\n\n"));
        }
        text.push_str(d);
        let sink = crate::link::review_sink(&p.root);
        jg_view::diffview::run_review("DIFF", &title, &text, Some((Some(id.to_string()), sink)))?;
        return Ok(0);
    }
    let color = color_on() && std::io::stdout().is_terminal();
    for line in d.lines() {
        if !color {
            println!("{line}");
        } else if line.starts_with("untouched under lease: ") {
            println!("{}", magenta(line));
        } else if line.starts_with("+++") || line.starts_with("---") {
            println!("{}", bold(line));
        } else if line.starts_with('+') {
            println!("{}", green(line));
        } else if line.starts_with('-') {
            println!("{}", red(line));
        } else if line.starts_with("@@") {
            println!("{}", cyan(line));
        } else {
            println!("{line}");
        }
    }
    Ok(0)
}

pub fn register(
    p: &Project,
    name: String,
    role: &str,
    kind: String,
    pane: Option<String>,
    json: bool,
) -> anyhow::Result<i32> {
    let role = Role::parse(role).context("--role must be lead, worker or reviewer")?;
    // A new agent gets a fresh id (a1, a2, …); a known name (or id or
    // alias) updates that agent.
    let info = AgentInfo {
        id: String::new(),
        name,
        aliases: vec![],
        role,
        kind,
        pane_id: pane,
        status: "idle".into(),
        context_used: None,
        last_seen: now(),
    };
    p.ledger.register_agent(info.clone())?;
    let info = p.ledger.get_agent(&info.name)?;
    p.ledger.emit(
        "agent.registered",
        None,
        Some(&info.id),
        json!({"role": role.as_str(), "kind": info.kind}),
    )?;
    if json {
        print_json(&info);
    } else {
        println!(
            "{} registered {} ({}, {})",
            green("✔"),
            bold(&info.name),
            info.kind,
            role.as_str()
        );
    }
    Ok(0)
}

/// `task get id@peer`: the proxy of a task delegated to a peer's board, as
/// MCP `task_get` shows it.
pub fn peer_task(l: &jg_core::SqliteLedger, id: &str) -> anyhow::Result<(Value, TaskStatus)> {
    let Some(pt) = l.peer_task_get(id)? else {
        bail!("there is no peer task {id} (`jonggrang status --peers` lists them)");
    };
    let t = pt.as_task();
    let opt = |s: &str| {
        if s.is_empty() {
            Value::Null
        } else {
            json!(s)
        }
    };
    let v = json!({
        "id": t.id,
        "peer": pt.peer_name,
        "title": t.title,
        "status": t.status.as_str(),
        "remote_status": pt.status,
        "remote_id": opt(&pt.local_id),
        "reason": opt(&pt.reason),
        "accept": t.accept,
        "result": pt.result,
        "summary": pt.summary(),
    });
    Ok((v, t.status))
}

fn print_peer_task(v: &Value, st: TaskStatus) {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    println!(
        "{}  {}  {}",
        bold(&s("id")),
        status_color(st, &s("status")),
        s("title")
    );
    println!("    {} {}", dim("peer"), s("peer"));
    println!("    {} {}", dim("there"), s("remote_status"));
    for k in ["remote_id", "reason", "accept"] {
        if let Some(x) = v[k].as_str() {
            println!("    {} {x}", dim(&k.replace('_', " ")));
        }
    }
    println!("    {}", s("summary"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(id: &str, title: &str) -> Task {
        Task {
            id: id.into(),
            title: title.into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec![],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
            status: TaskStatus::Running,
            assignee: Some("worker-1".into()),
            note: None,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn task_lines_align_for_long_ids() {
        let tasks = [
            t("t1", "Short id"),
            t("memory-bash-guard", "Long id"),
            t("an-id-that-is-far-too-long-to-show", "Cut id"),
        ];
        let id_w = id_width(tasks.iter().map(|t| t.id.as_str()));
        assert_eq!(id_w, ID_MAX);
        let lines: Vec<String> = tasks
            .iter()
            .map(|t| task_line(t, false, None, id_w))
            .collect();
        let col = |l: &str, s: &str| l.find(s).map(|b| l[..b].chars().count());
        for (l, t) in lines.iter().zip(&tasks) {
            assert_eq!(col(l, "running"), col(&lines[0], "running"), "{lines:#?}");
            assert_eq!(col(l, &t.title), col(&lines[0], "Short id"), "{lines:#?}");
        }
        assert!(lines[2].contains("an-id-that-is-far-t…"), "{}", lines[2]);
    }
}

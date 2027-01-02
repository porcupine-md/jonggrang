//! Restart a pane in place: `agent restart NAME` on an agent whose harness
//! quit to a shell (same pane), `--force` on one still running, `--resume`
//! (Claude: the agent's own last conversation) and `--pane PANE` for any
//! pane jonggrang started (an agent, the board, a viewer).
use super::*;

/// `meta` key holding the command jonggrang typed into a viewer pane.
fn launch_key(pane: &str) -> String {
    format!("pane.launch:{pane}")
}

/// Record that jonggrang started `command` in `pane` (a viewer: `files`,
/// `git`, `changes`, `issues`), so `agent restart --pane` can run it again.
/// Best effort: a project without a ledger records nothing.
pub(crate) fn record_pane_launch(root: &std::path::Path, pane: &str, command: &str, title: &str) {
    if let Ok(p) = crate::project::open(root) {
        let v = json!({"kind": "viewer", "command": command, "title": title, "at": now()});
        let _ = p.ledger.set_meta(&launch_key(pane), &v.to_string());
    }
}

/// What runs in a pane now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaneState {
    /// The pane is closed.
    Gone,
    /// Only a shell: what jonggrang started there has quit.
    Shell,
    /// Something besides the shell runs: these pids (empty: unknown).
    Running(Vec<u32>),
}

/// How `agent restart` brings a pane back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Revive {
    /// The pane is gone: relaunch the agent in a new pane (home tab).
    NewPane,
    /// The harness quit to a shell: start it again in that same pane.
    SamePane,
    /// It still runs and `--force` was given: stop it, then the same pane.
    StopThenSamePane,
    /// It still runs: refuse without `--force`.
    Refuse,
}

/// The same-pane decision, pure.
pub(crate) fn decide(state: &PaneState, force: bool) -> Revive {
    match state {
        PaneState::Gone => Revive::NewPane,
        PaneState::Shell => Revive::SamePane,
        PaneState::Running(_) if force => Revive::StopThenSamePane,
        PaneState::Running(_) => Revive::Refuse,
    }
}

/// How `--pane` brings a viewer (files, git, changes, issues) back. A
/// viewer runs through `exec`: stopping it closes its pane, and its tab
/// with it when that was the tab's only pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ViewerRestart {
    /// It quit to a shell: run it there again.
    Here,
    /// It still runs (`--force`): open the new viewer beside it first, so
    /// the tab stays, then stop the old one (its pane closes).
    BesideThenStop,
    /// The pane is gone: open the viewer in a new tab of its name.
    NewTab,
    /// It still runs: refuse without `--force`.
    Refuse,
}

/// The viewer's [`ViewerRestart`] for `revive`, pure.
pub(crate) fn viewer_restart(revive: &Revive) -> ViewerRestart {
    match revive {
        Revive::SamePane => ViewerRestart::Here,
        Revive::StopThenSamePane => ViewerRestart::BesideThenStop,
        Revive::NewPane => ViewerRestart::NewTab,
        Revive::Refuse => ViewerRestart::Refuse,
    }
}

/// The env a viewer pane gets: the board's (project root, candi socket and
/// session), as `up` and `tab new` give it.
fn viewer_spec(p: &Project, r: &Running) -> PaneSpec {
    let rt: Value = std::fs::read_to_string(crate::link::runtime_file(&p.root))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    orchestrate::board_spec(p, rt["session"].as_str(), r.h.socket_path())
}

/// Start viewer `command` in the fresh pane `pane`: title, launch record.
fn start_viewer(
    p: &Project,
    r: &Running,
    pane: &str,
    command: &str,
    title: &str,
) -> anyhow::Result<()> {
    r.h.run_in_pane(pane, command)?;
    let _ = r.h.set_title(pane, title);
    record_pane_launch(&p.root, pane, command, title);
    Ok(())
}

/// Restart the viewer in `pane` the [`ViewerRestart`] way; returns the pane
/// it runs in afterwards.
fn restart_viewer(
    p: &Project,
    r: &Running,
    pane: &str,
    how: ViewerRestart,
    command: &str,
    title: &str,
) -> anyhow::Result<String> {
    let title = if title.is_empty() { "viewer" } else { title };
    match how {
        ViewerRestart::Refuse => {
            bail!("viewer {title} still runs in pane {pane}: add --force to restart it")
        }
        ViewerRestart::Here => {
            r.h.run_in_pane(pane, command)?;
            Ok(pane.to_string())
        }
        ViewerRestart::BesideThenStop => {
            let new =
                r.h.split_ratio(pane, "right", &viewer_spec(p, r), 0.5)
                    .with_context(|| format!("open a pane beside {pane}"))?;
            match stop_program(&r.h, pane) {
                // Not run through `exec`: its shell stays; the new pane
                // takes its place.
                Ok(PaneState::Shell) => {
                    let _ = r.h.close_pane(pane);
                }
                Ok(_) => {}
                Err(e) => {
                    let _ = r.h.close_pane(&new);
                    return Err(e);
                }
            }
            start_viewer(p, r, &new, command, title)?;
            let _ = p.ledger.take_meta(&launch_key(pane));
            let _ = r.h.focus_pane(&new);
            Ok(new)
        }
        ViewerRestart::NewTab => {
            let (_, new) = orchestrate::tab_with_env(&r.h, &r.ws, title, &viewer_spec(p, r))?;
            start_viewer(p, r, &new, command, title)?;
            let _ = p.ledger.take_meta(&launch_key(pane));
            Ok(new)
        }
    }
}

/// The foreground processes of a pane as `(pid, name)`, or `None` when the
/// pane is closed. An unavailable process list is an empty one.
fn foreground(h: &Candi, pane: &str) -> Option<Vec<(u32, String)>> {
    match h.call("pane.process_info", json!({ "pane_id": pane })) {
        Ok(r) => Some(
            r["process_info"]["foreground_processes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| Some((x["pid"].as_u64()? as u32, x["name"].as_str()?.to_string())))
                .collect(),
        ),
        Err(_) => h.pane_exists(pane).ok().filter(|x| *x).map(|_| vec![]),
    }
}

/// [`PaneState`] from the foreground processes ([`foreground`]).
pub(crate) fn state_of(procs: Option<&[(u32, String)]>) -> PaneState {
    match procs {
        None => PaneState::Gone,
        Some([]) => PaneState::Running(vec![]),
        Some(v) if v.iter().all(|(_, n)| orchestrate::is_shell(n)) => PaneState::Shell,
        Some(v) => PaneState::Running(
            v.iter()
                .filter(|(_, n)| !orchestrate::is_shell(n))
                .map(|(pid, _)| *pid)
                .collect(),
        ),
    }
}

pub(crate) fn pane_state(h: &Candi, pane: &str) -> PaneState {
    state_of(foreground(h, pane).as_deref())
}

/// Stop what runs in `pane` besides its shell: SIGTERM, then SIGKILL after
/// 5s. Returns the state afterwards (Shell, or Gone when the program had
/// replaced the shell).
fn stop_program(h: &Candi, pane: &str) -> anyhow::Result<PaneState> {
    let signal = |sig: i32| -> anyhow::Result<()> {
        let PaneState::Running(pids) = pane_state(h, pane) else {
            return Ok(());
        };
        if pids.is_empty() {
            bail!("cannot tell what runs in pane {pane} (no process list)");
        }
        for pid in pids {
            // SAFETY: kill(2) on a pid candi reported for this pane.
            unsafe { libc::kill(pid as i32, sig) };
        }
        Ok(())
    };
    for sig in [libc::SIGTERM, libc::SIGKILL] {
        signal(sig)?;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            match pane_state(h, pane) {
                PaneState::Running(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
                done => return Ok(done),
            }
        }
    }
    bail!("pane {pane}: its program did not stop")
}

/// The harness args to resume `name`'s own conversation: its recorded
/// session (claude `--resume <id>`, codex `resume <id>`, opencode/pi
/// `--session …`; see [`super::resume`]). Never `--continue`: several
/// agents share this folder, so the newest conversation there may be
/// another agent's.
pub(crate) fn resume_args(
    name: &str,
    kind: &str,
    base: &[String],
    session: Option<&jg_proto::AgentSession>,
) -> anyhow::Result<Vec<String>> {
    if !jg_hook::resume::RESUMABLE.contains(&kind) {
        bail!(
            "--resume works for {} agents only; {name} runs {kind}: restart it without --resume",
            jg_hook::resume::RESUMABLE.join("/")
        );
    }
    let Some(s) = session else {
        bail!(
            "no {kind} session recorded for {name} yet (its hooks have not reported one): \
             restart it without --resume for a fresh one"
        );
    };
    super::resume::resume_argv(kind, base, s).with_context(|| {
        format!(
            "{name}'s recorded session ({} {}) cannot be resumed by {kind}: restart it without --resume",
            s.harness, s.value
        )
    })
}

/// The note a resumed agent gets instead of its kickoff.
pub(crate) fn resumed_note(name: &str, task: Option<&str>) -> String {
    match task {
        Some(t) => format!(
            "[jonggrang] {name}: you were restarted and this conversation was resumed. \
             Task {t} and its leases are still yours: call task_current, then continue it."
        ),
        None => format!(
            "[jonggrang] {name}: you were restarted and this conversation was resumed. \
             Continue where you left off (task_next when you have no task)."
        ),
    }
}

/// Options of a single-agent restart.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct One {
    pub resume: bool,
    pub force: bool,
    pub dry_run: bool,
}

/// One line for `--dry-run` and the menu's confirmation, and whether the
/// menu must ask first (something still runs there).
fn plan_lines(what: &str, revive: &Revive) -> (Vec<String>, bool) {
    match revive {
        Revive::NewPane => (
            vec![format!("Restart {what} in a new pane (its pane is gone)")],
            false,
        ),
        Revive::SamePane => (
            vec![format!("Restart {what} in its pane (it quit to a shell)")],
            false,
        ),
        Revive::StopThenSamePane | Revive::Refuse => (
            vec![format!(
                "Restart {what}: it still runs and loses its current state \
                 (an agent keeps its task and leases)"
            )],
            true,
        ),
    }
}

fn print_plan(what: &str, revive: &Revive, json: bool) {
    let (lines, confirm) = plan_lines(what, revive);
    if json {
        print_json(
            &json!({"dry_run": true, "changes": true, "confirm": confirm,
            "what": what, "lines": lines}),
        );
    } else {
        println!("{} agent restart would:", bold("plan"));
        for l in lines {
            println!("  {l}");
        }
    }
}

/// `agent restart NAME [--resume] [--force]`.
pub(crate) fn restart_agent(p: &Project, agent: &str, o: One, json: bool) -> anyhow::Result<i32> {
    let info = p
        .ledger
        .get_agent(agent)
        .with_context(|| format!("no agent {agent:?}"))?;
    let r = running(p)?;
    let state = match info.pane_id.as_deref() {
        Some(pane) if info.status != "gone" || r.h.pane_exists(pane).unwrap_or(false) => {
            pane_state(&r.h, pane)
        }
        _ => PaneState::Gone,
    };
    let revive = decide(&state, o.force);
    if o.dry_run {
        print_plan(&format!("agent {}", info.name), &revive, json);
        return Ok(0);
    }
    // Check --resume before touching anything.
    let resume = if o.resume {
        let src = p.ledger.agent_session(&info.id)?;
        Some(resume_args(&info.name, &info.kind, &[], src.as_ref())?)
    } else {
        None
    };
    match revive {
        Revive::Refuse => bail!(
            "{}'s harness still runs in pane {}: `jonggrang agent restart {} --force` restarts it \
             (it loses its current context; its task and leases stay its own)",
            info.name,
            info.pane_id.as_deref().unwrap_or("?"),
            info.name
        ),
        Revive::NewPane if resume.is_none() => return restart_one(p, &info.name, json),
        _ => {}
    }
    let pane = info.pane_id.clone();
    let mut same = matches!(revive, Revive::SamePane | Revive::StopThenSamePane);
    if revive == Revive::StopThenSamePane {
        let pane = pane.as_deref().unwrap_or_default();
        same = stop_program(&r.h, pane)? == PaneState::Shell;
    }
    let back = if same {
        let pane = pane.unwrap_or_default();
        relaunch_here(p, &r, &info, &pane, resume.is_some(), json)?
    } else {
        // Gone, or the harness had replaced the shell: a new pane.
        let gone = AgentInfo {
            pane_id: None,
            status: "gone".into(),
            ..info.clone()
        };
        p.ledger.register_agent(gone.clone())?;
        let team = crate::placement::live_team(p)?;
        if resume.is_none() {
            restart_fresh_if_full(p, &info);
        }
        let b = relaunch(p, &r, &team, &gone, json)?;
        if resume.is_some() {
            // relaunch started it fresh: resume needs the same-pane path.
            eprintln!(
                "  {} {}: its pane was gone, so it started fresh in pane {} (no chat to resume there)",
                yellow("!"),
                info.name,
                b.pane
            );
        }
        b
    };
    if revive == Revive::StopThenSamePane && !o.resume {
        if let Some(t) = &back.task {
            p.inbox.send(
                JONGGRANG,
                &info.id,
                &format!(
                    "▶ resume {}: you were restarted with a fresh context. Task {t} and its \
                     leases are still yours: call task_current, then continue it.",
                    info.name
                ),
            )?;
        }
    }
    let how = if o.resume { " (chat resumed)" } else { "" };
    let text = match &back.task {
        Some(t) => format!("{} restarted{how}, still on task {t}", info.name),
        None => format!("{} restarted{how}", info.name),
    };
    announce(p, &text);
    if json {
        print_json(
            &json!({"id": info.id, "name": info.name, "role": info.role.as_str(),
            "harness": info.kind, "tab": back.tab, "pane_id": back.pane, "task": back.task,
            "same_pane": same, "resumed": o.resume && same}),
        );
    } else {
        println!(
            "{} {text} in tab {}, pane {}",
            green("✔"),
            back.tab,
            back.pane
        );
    }
    Ok(0)
}

/// Start `info` again in its own `pane`, whose shell is the only thing
/// running: same id, name, harness, model, role, env (the pane's shell
/// keeps it) and tab. Fresh: its kickoff (the lead's for the lead).
/// `resume`: `--resume <its session>` and a short note instead.
fn relaunch_here(
    p: &Project,
    r: &Running,
    info: &AgentInfo,
    pane: &str,
    resume: bool,
    json: bool,
) -> anyhow::Result<Back> {
    let team = crate::placement::live_team(p)?;
    let model = p.ledger.agent_model(&info.id)?;
    // The mode it was launched with (`up --ask` is kept): never escalate.
    let yolo = orchestrate::relaunch_yolo(p, Some(&info.id))?;
    let launch = orchestrate::agent_launch(
        &info.kind,
        &model,
        yolo,
        team.ask.allow_jonggrang_tools,
        &p.root,
        &team.env_passthrough,
    )?;
    let args = if resume {
        let src = p.ledger.agent_session(&info.id)?;
        resume_args(&info.name, &info.kind, &launch.args, src.as_ref())?
    } else {
        launch.args.clone()
    };
    let tab = home_tab(p, &team, info).unwrap_or_else(|| {
        team_tab(&team, None)
            .map(|t| t.name.clone())
            .unwrap_or_default()
    });
    let m = Member {
        id: info.id.clone(),
        name: info.name.clone(),
        role: info.role,
        kind: info.kind.clone(),
        tab: tab.clone(),
        model,
    };
    let hname = orchestrate::candi_name(&r.h, &r.ws, &p.name(), &m.name);
    p.ledger.register_agent(AgentInfo {
        pane_id: Some(pane.to_string()),
        status: "starting".into(),
        // A fresh session starts empty: the old session's context use would
        // make next_task refuse it ("context at the limit") until its first
        // heartbeat. A resumed session keeps it.
        context_used: if resume { info.context_used } else { None },
        last_seen: now(),
        ..info.clone()
    })?;
    let task = p.ledger.current_task(&info.id)?.map(|t| t.id);
    if !resume {
        let _ = p.ledger.forget_agent_session(&info.id);
    }
    let kickoff = if resume {
        resumed_note(&info.name, task.as_deref())
    } else if m.role == Role::Lead {
        orchestrate::kickoff_text_for(&m, team.max_agents)
    } else {
        orchestrate::kickoff_text(&m)
    };
    crate::engine::set_kickoff(p, &m.id, &kickoff, &hname)?;
    orchestrate::record_launch_mode(p, &m.id, &m.kind, yolo)?;
    // The pane still shows the old exit message: count it so readiness
    // does not take it for this launch's.
    let seen = orchestrate::launch_exits(&r.h.read(pane, 30).unwrap_or_default(), resume);
    orchestrate::start_when_shell_ready(&r.h, pane, &hname, &m.kind, &args, &launch.scrub)
        .with_context(|| format!("start {} in {pane}", m.name))?;
    let st = orchestrate::settle(
        &r.h,
        pane,
        &m.name,
        std::time::Duration::from_secs(if json { 45 } else { 60 }),
        yolo,
        seen,
        resume,
    );
    if st == "exited" && resume {
        let text = r.h.read(pane, 30).unwrap_or_default();
        if super::resume::resume_failed(&text) {
            let _ = p.ledger.forget_agent_session(&info.id);
            let _ = p.ledger.emit(
                "agent.resume_failed",
                task.as_deref(),
                Some(&info.id),
                json!({"name": info.name, "harness": info.kind, "not_found": true}),
            );
            bail!(
                "{} could not resume its conversation ({} no longer has the session): run \
                 `jonggrang agent restart {}` without --resume for a fresh one",
                m.name,
                m.kind,
                m.name
            );
        }
    }
    if st == "exited" {
        bail!(
            "{} quit again right after starting: see its pane {pane}",
            m.name
        );
    }
    let now_info = p.ledger.get_agent(&m.id)?;
    let t = p.ledger.current_task(&m.id)?;
    let _ =
        r.h.set_title(pane, &crate::engine::pane_title(&now_info, t.as_ref()));
    let _ = p.ledger.emit(
        "agent.restarted",
        task.as_deref(),
        Some(&info.id),
        json!({"name": info.name, "role": info.role.as_str(), "harness": info.kind,
               "tab": tab, "pane": pane, "candi_name": hname, "task": task,
               "same_pane": true, "resumed": resume}),
    );
    Ok(Back {
        tab,
        pane: pane.to_string(),
        task,
    })
}

/// What `--pane` names: an agent, the board or a recorded viewer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaneKind {
    Agent(String),
    Board,
    Viewer { command: String, title: String },
}

/// Which jonggrang-started pane `pane` is, pure. `agents`: (pane, name) of
/// the ledger's agents; `board`: the recorded board pane; `viewer`: the
/// recorded launch of the pane.
pub(crate) fn pane_kind(
    pane: &str,
    agents: &[(String, String)],
    board: Option<&str>,
    viewer: Option<&Value>,
) -> Option<PaneKind> {
    if let Some((_, name)) = agents.iter().find(|(p, _)| p == pane) {
        return Some(PaneKind::Agent(name.clone()));
    }
    if board == Some(pane) {
        return Some(PaneKind::Board);
    }
    let v = viewer?;
    Some(PaneKind::Viewer {
        command: v["command"].as_str()?.to_string(),
        title: v["title"].as_str().unwrap_or_default().to_string(),
    })
}

/// The launch record of a viewer pane that has none (started before
/// `pane.launch` was recorded): one of `names` (its label, its title) is a
/// viewer tab name `up` uses, and the command is the one `up` types there.
pub(crate) fn viewer_fallback(
    names: &[String],
    exe: &std::path::Path,
    root: &std::path::Path,
) -> Option<Value> {
    use crate::files::{View, CHANGES_TAB, FILES_TAB, GIT_TAB, ISSUES_TAB};
    let (view, title) = names.iter().find_map(|n| match n.trim() {
        FILES_TAB => Some((View::Files, FILES_TAB)),
        GIT_TAB => Some((View::Git, GIT_TAB)),
        CHANGES_TAB => Some((View::Changes, CHANGES_TAB)),
        ISSUES_TAB => Some((View::Issues, ISSUES_TAB)),
        _ => None,
    })?;
    let command = crate::files::view_command(exe, root, None, view);
    Some(json!({"kind": "viewer", "command": command, "title": title}))
}

/// The label of `pane`'s tab when `pane` is that tab's first pane (layout
/// order, as candi lists them): the viewer pane `up` opens a viewer tab
/// with, not a shell split off it later. `panes`: (pane id, tab id) of the
/// workspace in list order; `tabs`: (tab id, label).
pub(crate) fn tab_name_of_first_pane(
    pane: &str,
    panes: &[(String, String)],
    tabs: &[(String, String)],
) -> Option<String> {
    let (_, tab) = panes.iter().find(|(p, _)| p == pane)?;
    let (first, _) = panes.iter().find(|(_, t)| t == tab)?;
    if first != pane {
        return None;
    }
    let (_, label) = tabs.iter().find(|(t, _)| t == tab)?;
    Some(label.clone())
}

/// `agent restart --pane PANE`: put the pane back to what jonggrang
/// started in it.
pub(crate) fn restart_pane(p: &Project, pane: &str, o: One, json: bool) -> anyhow::Result<i32> {
    let agents: Vec<(String, String)> = p
        .ledger
        .list_agents()?
        .into_iter()
        .filter_map(|a| Some((a.pane_id?, a.name)))
        .collect();
    let board = crate::link::board_pane(&p.root);
    let viewer = p
        .ledger
        .get_meta(&launch_key(pane))?
        .and_then(|s| serde_json::from_str::<Value>(&s).ok());
    // Teams started before pane.launch existed: a viewer pane is known by
    // the title/label `up` gave it, else (candi reports no title for them)
    // by its tab's name when it is that tab's first pane; its command is
    // rebuilt the way `up` types it. Agents and the board never get here.
    let known = agents.iter().any(|(a, _)| a == pane) || board.as_deref() == Some(pane);
    let viewer = viewer.or_else(|| {
        if known {
            return None;
        }
        let r = running(p).ok()?;
        let info = r.h.call("pane.get", json!({ "pane_id": pane })).ok()?;
        let mut names = [&info["pane"]["label"], &info["pane"]["title"]]
            .into_iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect::<Vec<_>>();
        let has_agent = info["pane"]["agent"]
            .as_str()
            .is_some_and(|a| !a.is_empty());
        if let Some(ws) = info["pane"]["workspace_id"].as_str().filter(|_| !has_agent) {
            let pairs = |v: &Value, key: &str, a: &str, b: &str| -> Vec<(String, String)> {
                v[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| Some((x[a].as_str()?.to_string(), x[b].as_str()?.to_string())))
                    .collect()
            };
            let list = r.h.call("pane.list", json!({ "workspace_id": ws }));
            let tabs = r.h.call("tab.list", json!({ "workspace_id": ws }));
            if let (Ok(list), Ok(tabs)) = (list, tabs) {
                let panes = pairs(&list, "panes", "pane_id", "tab_id");
                let tabs = pairs(&tabs, "tabs", "tab_id", "label");
                names.extend(tab_name_of_first_pane(pane, &panes, &tabs));
            }
        }
        viewer_fallback(&names, &crate::files::self_exe(), &p.root)
    });
    let kind = pane_kind(pane, &agents, board.as_deref(), viewer.as_ref())
        .with_context(|| format!("pane {pane} was not started by jonggrang: nothing to restart"))?;
    let (command, what, viewer_title) = match kind {
        PaneKind::Agent(name) => return restart_agent(p, &name, o, json),
        _ if o.resume => bail!("--resume is for claude agent panes; pane {pane} is not an agent"),
        PaneKind::Board => {
            let exe = crate::files::self_exe().display().to_string();
            (
                format!("exec {} board", orchestrate::sh_quote(&exe)),
                "the board".to_string(),
                None,
            )
        }
        PaneKind::Viewer { command, title } => (command, format!("viewer {title}"), Some(title)),
    };
    let r = running(p)?;
    let revive = decide(&pane_state(&r.h, pane), o.force);
    if o.dry_run {
        print_plan(&what, &revive, json);
        return Ok(0);
    }
    let placed = if let Some(title) = viewer_title {
        restart_viewer(p, &r, pane, viewer_restart(&revive), &command, &title)?
    } else {
        let state = match revive {
            Revive::Refuse => bail!("{what} still runs in pane {pane}: add --force to restart it"),
            Revive::StopThenSamePane => stop_program(&r.h, pane)?,
            Revive::SamePane => PaneState::Shell,
            Revive::NewPane => PaneState::Gone,
        };
        if state == PaneState::Shell {
            r.h.run_in_pane(pane, &command)?;
            pane.to_string()
        } else {
            // `exec` had replaced the shell: the pane closed with it. Layout
            // reset reopens the board where the team file places it.
            crate::placement::reset::run(p, false, json)?;
            crate::link::board_pane(&p.root).unwrap_or_default()
        }
    };
    let _ = p.ledger.emit(
        "pane.restarted",
        None,
        None,
        json!({"pane": placed, "what": what}),
    );
    if json {
        print_json(&json!({"pane_id": placed, "what": what, "restarted": true}));
    } else {
        println!("{} restarted {what} in pane {placed}", green("✔"));
    }
    Ok(0)
}

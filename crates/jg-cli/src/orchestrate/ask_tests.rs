//! `up --ask` survives every relaunch (docs/security.md "--ask is kept
//! across restarts"). Each relaunch path ends in one of two launch sites,
//! `agentcmd::launch` (`agent add`, `agent restart` of a gone agent) and
//! `revive::relaunch_here` (`agent restart` in the agent's own pane); the
//! board's restarts (fresh_after_task, restart_fresh_above,
//! auto_restart_stale, the watchdog reclaim), the lead's MCP tools and the
//! operator API all run `jonggrang agent restart|add`. Both sites take
//! `yolo` from [`relaunch_yolo`] and record it with [`record_launch_mode`].
//! Test names contain `harness` so the task gates pick them up.
use super::*;
use jg_proto::{AgentInfo, Role};

fn project() -> (tempfile::TempDir, crate::project::Project) {
    let d = tempfile::tempdir().unwrap();
    let p = crate::project::open_unchecked(d.path()).unwrap();
    for (name, role) in [("lead", Role::Lead), ("worker-1", Role::Worker)] {
        p.ledger
            .register_agent(AgentInfo {
                id: String::new(),
                name: name.into(),
                aliases: vec![],
                role,
                kind: "claude".into(),
                pane_id: Some("p1".into()),
                status: "idle".into(),
                context_used: None,
                last_seen: 0,
            })
            .unwrap();
    }
    (d, p)
}

/// The launch args a relaunch of `id` gets (`None`: a new agent).
fn relaunch_args(p: &crate::project::Project, id: Option<&str>) -> Vec<String> {
    let yolo = relaunch_yolo(p, id).unwrap();
    let h = tempfile::tempdir().unwrap();
    let bin = std::path::Path::new("/opt/jg/jonggrang");
    agent_launch_with(
        "claude",
        &jg_core::AgentModel::default(),
        yolo,
        true,
        &p.root,
        bin,
        h.path(),
    )
    .unwrap()
    .args
}

fn asks(args: &[String]) -> bool {
    !args.iter().any(|a| a == "--dangerously-skip-permissions")
        && args
            .windows(2)
            .any(|w| w[0] == "--permission-mode" && w[1] == "default")
}

/// `up --ask` as it records the team and its members.
fn up_ask(p: &crate::project::Project) {
    p.ledger.set_team_ask(true).unwrap();
    for id in ["a1", "a2"] {
        record_launch_mode(p, id, "claude", false).unwrap();
    }
}

#[test]
fn ask_harness_agent_restart_keeps_ask() {
    // `agent restart NAME` (fresh_after_task, restart_fresh_above,
    // auto_restart_stale, the watchdog reclaim, agent_restart from the
    // lead's MCP tools and the operator API): same id.
    let (_d, p) = project();
    up_ask(&p);
    assert!(asks(&relaunch_args(&p, Some("a2"))));
    assert!(asks(&relaunch_args(&p, Some("a1"))), "the lead too");
}

#[test]
fn ask_harness_agent_add_keeps_ask() {
    // `agent add` of a new agent (the lead's agent_add, autoscale, the
    // operator's agent_add): a new id, the team's mode.
    let (_d, p) = project();
    up_ask(&p);
    assert!(asks(&relaunch_args(&p, None)));
    assert!(asks(&relaunch_args(&p, Some("a9"))));
}

#[test]
fn ask_harness_agent_add_reusing_a_gone_agent_keeps_ask() {
    let (_d, p) = project();
    up_ask(&p);
    let w = p.ledger.get_agent("a2").unwrap();
    p.ledger
        .register_agent(AgentInfo {
            status: "gone".into(),
            pane_id: None,
            ..w
        })
        .unwrap();
    assert!(asks(&relaunch_args(&p, Some("a2"))));
}

#[test]
fn ask_harness_restart_after_down_keeps_the_agents_own_ask() {
    // `down` forgets the team's mode; an agent launched with --ask still
    // comes back asking (`agent restart` of a gone agent).
    let (_d, p) = project();
    up_ask(&p);
    p.ledger.clear_team_ask().unwrap();
    assert!(asks(&relaunch_args(&p, Some("a2"))));
    assert!(!asks(&relaunch_args(&p, None)), "a new agent: default");
}

#[test]
fn ask_harness_old_team_without_a_record_keeps_ask() {
    // A team an older jonggrang started with --ask, restarted onto the new
    // binary (auto_restart_stale): its hooks reported `default`.
    let (_d, p) = project();
    p.ledger
        .record_agent_runtime("a2", None, Some("default"))
        .unwrap();
    assert!(asks(&relaunch_args(&p, Some("a2"))));
}

#[test]
fn ask_harness_automated_team_stays_automated() {
    let (_d, p) = project();
    p.ledger.set_team_ask(false).unwrap();
    for id in ["a1", "a2"] {
        record_launch_mode(&p, id, "claude", true).unwrap();
    }
    let a = relaunch_args(&p, Some("a2"));
    assert!(
        a.iter().any(|x| x == "--dangerously-skip-permissions"),
        "{a:?}"
    );
    assert!(!asks(&relaunch_args(&p, None)));
}

#[test]
fn ask_harness_relaunch_resets_the_reported_permission_mode() {
    // team_status shows the truth after a restart, not the old session's.
    let (_d, p) = project();
    p.ledger
        .record_agent_runtime("a2", None, Some("plan"))
        .unwrap();
    record_launch_mode(&p, "a2", "claude", false).unwrap();
    let rt = p.ledger.agent_runtime("a2").unwrap();
    assert_eq!(rt.permission_mode.as_deref(), Some("default"));
    record_launch_mode(&p, "a2", "claude", true).unwrap();
    let rt = p.ledger.agent_runtime("a2").unwrap();
    assert_eq!(rt.permission_mode.as_deref(), Some("bypassPermissions"));
    // A harness whose launch args do not fix it: unknown until its hook.
    record_launch_mode(&p, "a2", "codex", false).unwrap();
    assert_eq!(p.ledger.agent_runtime("a2").unwrap().permission_mode, None);
    assert!(p.ledger.agent_ask("a2").unwrap());
}

/// Every site that builds harness launch args takes its `yolo` from the
/// recorded mode: no call passes a literal `true`. A new launch site must
/// be added here on purpose (and go through `relaunch_yolo`).
#[test]
fn ask_harness_every_launch_site_reads_the_recorded_mode() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut sites = Vec::new();
    let mut stack = vec![src.clone()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            if !name.ends_with(".rs") || name.contains("test") {
                continue;
            }
            let text = std::fs::read_to_string(&path).unwrap();
            let body = text.split("#[cfg(test)]\nmod tests").next().unwrap();
            for (i, _) in body.match_indices("agent_launch(") {
                if body[..i].ends_with("fn ") {
                    continue;
                }
                let call: String = body[i..].chars().take(200).collect();
                let rel = path.strip_prefix(&src).unwrap().display().to_string();
                sites.push(rel.clone());
                let args = call.split_once('(').unwrap().1;
                let yolo = args.split(',').nth(2).unwrap().trim();
                assert_eq!(yolo, "yolo", "{rel}: {call}");
            }
        }
    }
    sites.sort();
    assert_eq!(sites, ["agentcmd.rs", "agentcmd/revive.rs"], "{sites:?}");
    let rs = std::fs::read_to_string(src.join("agentcmd.rs")).unwrap();
    let rv = std::fs::read_to_string(src.join("agentcmd/revive.rs")).unwrap();
    for t in [&rs, &rv] {
        assert!(t.contains("orchestrate::relaunch_yolo(p, Some("));
        assert!(t.contains("orchestrate::record_launch_mode(p, &m.id, &m.kind, yolo)"));
    }
    // `up` builds its launches from the (kept) ask mode.
    let up = std::fs::read_to_string(src.join("orchestrate.rs")).unwrap();
    assert!(up.contains("let ask = a.ask || kept;"));
    assert_eq!(up.matches("a.ask").count(), 2, "up must use the kept mode");
}

use super::*;
use jg_proto::Role;

fn task(id: &str, status: TaskStatus) -> Task {
    let mut t: Task = serde_json::from_value(json!({
        "id": id, "title": id, "goal": "", "role": "worker", "paths": [], "deps": [],
        "agent": null, "graph": null, "accept": null, "preview": null,
        "status": "queued", "assignee": null, "note": null,
        "created_at": 0, "updated_at": 0,
    }))
    .unwrap();
    t.status = status;
    t
}

fn agent(id: &str, name: &str, status: &str, pane: Option<&str>, seen: i64) -> AgentInfo {
    AgentInfo {
        id: id.into(),
        name: name.into(),
        aliases: vec![],
        role: Role::Worker,
        kind: "claude".into(),
        pane_id: pane.map(Into::into),
        status: status.into(),
        context_used: None,
        last_seen: seen,
    }
}

fn lease(glob: &str, task: &str, holder: &str) -> Lease {
    Lease {
        glob: glob.into(),
        task_id: task.into(),
        holder: holder.into(),
        acquired_at: 0,
    }
}

#[test]
fn doctor_finds_stuck_leases_and_says_what_frees_them() {
    let tasks = vec![
        task("ok", TaskStatus::Running),
        task("rev", TaskStatus::Review),
        task("done", TaskStatus::Done),
        task("orphan", TaskStatus::Running),
    ];
    let agents = vec![
        agent("a2", "worker-1", "working", Some("p2"), 0),
        agent("a3", "worker-2", "gone", None, 0),
    ];
    let leases = vec![
        lease("src/**", "ok", "a2"),
        lease("docs/**", "rev", "a2"),
        lease("a.rs", "done", "a2"),
        lease("b.rs", "done", "a2"),
        lease("lib/**", "orphan", "a3"),
        lease("x/**", "nosuch", "a2"),
    ];
    let c = lease_checks(&tasks, &leases, &agents);
    let fix = |glob: &str| {
        c.iter()
            .find(|c| c.detail.contains(glob))
            .unwrap_or_else(|| panic!("{glob} in {c:?}"))
            .fix
            .clone()
            .unwrap()
    };
    assert_eq!(c.len(), 4, "{c:?}");
    assert!(c.iter().all(|c| c.level == Level::Warn));
    assert!(
        !c.iter().any(|c| c.detail.contains("src/**")),
        "running is fine"
    );
    assert_eq!(fix("docs/**"), "jonggrang task retry rev");
    assert!(c
        .iter()
        .any(|c| c.detail.contains("a.rs, b.rs held by done")));
    assert_eq!(fix("a.rs"), "jonggrang lease release --task done");
    assert!(fix("lib/**").starts_with("jonggrang agent restart worker-2"));
    assert!(fix("x/**").starts_with("jonggrang lease release --task "));

    // Nothing stuck: one ok line.
    let c = lease_checks(&tasks, &leases[..1], &agents);
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].level, Level::Ok);
    assert!(lease_checks(&tasks, &[], &agents).is_empty());
}

#[test]
fn doctor_lists_gone_and_stale_agents() {
    let now = 100_000;
    let agents = vec![
        agent("a1", "lead", "idle", Some("p1"), now - 5 * STALE_SECS),
        agent(
            "a2",
            "worker-1",
            "working",
            Some("p2"),
            now - STALE_SECS - 1,
        ),
        agent("a3", "worker-2", "working", Some("p3"), now - 10),
        agent("a4", "worker-3", "gone", None, 0),
    ];
    let c = agent_checks(&agents, now);
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[0].name, "gone agents");
    assert!(c[0].detail.contains("worker-3"));
    assert!(c[0]
        .fix
        .as_deref()
        .unwrap()
        .contains("jonggrang agent prune"));
    assert_eq!(c[1].name, "stale agent");
    assert_eq!(c[1].level, Level::Warn);
    assert!(c[1].detail.starts_with("worker-1 "), "{c:?}");
}

#[test]
fn doctor_report_hides_home_and_lists_levels() {
    let home = Path::new("/home/me");
    assert_eq!(
        shorten_home("/home/me/x and /home/me", Some(home)),
        "~/x and ~"
    );
    assert_eq!(shorten_home("/home/meadow/x", Some(home)), "/home/meadow/x");
    assert_eq!(shorten_home("/home/me/x", None), "/home/me/x");
    assert_eq!(shorten_home("/x", Some(Path::new("/"))), "/x");
    let checks = vec![
        check(
            "jonggrang",
            Level::Info,
            "0.31.5 (candi 0.9.5), /home/me/.local/bin/jonggrang",
        ),
        check("claude", Level::Fail, "not on PATH").fix("install claude"),
        check("disk", Level::Warn, "500 MB free for /home/me/p/.jonggrang"),
    ];
    let r = report(&checks, Some(home));
    assert!(!r.contains("/home/me"), "{r}");
    assert!(
        r.contains("[info] jonggrang: 0.31.5 (candi 0.9.5), ~/.local/bin/jonggrang"),
        "{r}"
    );
    assert!(
        r.contains("[FAIL] claude: not on PATH\n       fix: install claude"),
        "{r}"
    );
    assert!(r.contains("1 failed, 1 warnings"), "{r}");
    assert!(r.starts_with("```\n") && r.ends_with("```\n"));
    // No color codes in the report.
    assert!(!r.contains('\u{1b}'));
}

#[test]
fn doctor_disk_space_thresholds_and_df_parsing() {
    let out = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
               /dev/nvme0n1p2   490617784 301234567 164383217      65% /\n";
    assert_eq!(parse_df_avail_kb(out), Some(164_383_217));
    assert_eq!(parse_df_avail_kb("garbage"), None);
    assert_eq!(disk_level(50 * 1024), Level::Fail);
    assert_eq!(disk_level(500 * 1024), Level::Warn);
    assert_eq!(disk_level(5 * 1024 * 1024), Level::Ok);
    assert_eq!(human_bytes(512), "512 B");
    assert_eq!(human_bytes(3 << 20), "3.0 MB");
    assert_eq!(human_bytes(5 << 30), "5.0 GB");
}

#[test]
fn doctor_text_marks_levels_and_counts() {
    let t = text(&[
        check("a", Level::Ok, "fine"),
        check("b", Level::Fail, "broken").fix("do x"),
        check("c", Level::Warn, "hm"),
    ]);
    assert!(t.contains("→ do x"), "{t}");
    assert!(t.contains("1 failed, 1 warnings"), "{t}");
}

#[test]
fn doctor_stuck_lease_fix_per_status() {
    let free = "jonggrang lease release --task t1";
    let cancel = "jonggrang task cancel t1 --reason \"stuck lease\"";
    let want = |s: Option<TaskStatus>| -> String {
        match s {
            Some(TaskStatus::Review | TaskStatus::Blocked) => "jonggrang task retry t1".into(),
            Some(TaskStatus::Queued) => cancel.into(),
            Some(TaskStatus::Claimed | TaskStatus::Running | TaskStatus::Waiting) => {
                format!("jonggrang agent restart worker-1  (or: {cancel})")
            }
            Some(TaskStatus::Done | TaskStatus::Approval | TaskStatus::Cancelled) | None => {
                free.into()
            }
        }
    };
    for s in TaskStatus::ALL.into_iter().map(Some).chain([None]) {
        assert_eq!(stuck_fix("t1", s, "worker-1"), want(s), "{s:?}");
    }
    // Every printed command names a real subcommand with its required flags.
    for s in [TaskStatus::Queued, TaskStatus::Running] {
        assert!(stuck_fix("t1", Some(s), "w").contains("--reason"));
    }
}

/// `[board.keys]` / `[viewer.keys]`: a conflict and an unknown action are
/// warned about; a missing file or tables means defaults.
#[test]
fn keys_check_reports_conflicts_and_unknown_actions() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let c = keys_check(&path);
    assert_eq!(
        (c.level, c.detail.as_str()),
        (Level::Ok, "board and viewer keys: defaults")
    );
    std::fs::write(
        &path,
        "[board.keys]\nrevert = \"X\"\nretry = \"b\"\n[viewer.keys]\nnope = \"z\"\n",
    )
    .unwrap();
    let c = keys_check(&path);
    assert_eq!(c.level, Level::Warn);
    assert!(
        c.detail.contains("`b` would take both retry and block"),
        "{}",
        c.detail
    );
    assert!(c.detail.contains("unknown action `nope`"), "{}", c.detail);
    std::fs::write(&path, "[board.keys]\nrevert = \"X\"\n").unwrap();
    let c = keys_check(&path);
    assert_eq!(
        (c.level, c.detail.as_str()),
        (Level::Ok, "board and viewer keys: 1 action(s) rebound")
    );
}

/// The graphics line never probes the terminal when quiet (JSON, report).
#[test]
fn graphics_check_reports_a_protocol() {
    let c = graphics_check(true);
    assert_eq!(c.name, "graphics");
    assert_eq!(c.level, Level::Info);
    let first = c.detail.split_whitespace().next().unwrap_or_default();
    assert!(
        ["kitty", "iterm2", "sixel", "none", "off"].contains(&first),
        "{}",
        c.detail
    );
}

#[test]
fn doctor_target_size_warns_only_on_a_full_disk_clean_hint() {
    let out = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
               /dev/nvme0n1p2   490617784 301234567 164383217      87% /\n";
    assert_eq!(parse_df_used_pct(out), Some(87));
    assert_eq!(parse_df_used_pct("garbage"), None);
    assert_eq!(target_level(60 << 30, 90), Level::Warn);
    assert_eq!(target_level(60 << 30, 70), Level::Ok);
    assert_eq!(target_level(10 << 30, 95), Level::Ok);
}

//! `jonggrang security` against a fake skill: stub `build-packet.cjs` /
//! `gate.cjs` that record their arguments and exit with the status a test
//! puts next to them. Needs node (skipped, loudly, without it).
use super::*;
use crate::project::Project;
use jg_proto::{AgentInfo, NewTask, ReviewConfig, ReviewLane, TaskStatus};
use std::process::Command;

fn have_node() -> bool {
    if node_version().is_some_and(|(m, _)| m >= NODE_MIN) {
        return true;
    }
    eprintln!("SKIPPED: node {NODE_MIN}+ is not on PATH");
    false
}

fn sh_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// A stub script: records argv to `<name>.args` (one per line), writes the
/// `--out`/`--meta`/`--markdown`/… files it is given (text: `<name>.comment`),
/// prints `<name>.stdout`, and exits with the number in `<name>.exit`
/// (default 0). Those files live in `<skill>.state/`, beside the sealed
/// skill, so the skill's content hash stays the same.
fn stub(name: &str) -> String {
    format!(
        r###"const fs = require("fs"), path = require("path");
let top = __dirname;
while (!fs.existsSync(path.join(top, ".jonggrang-install.json"))) top = path.dirname(top);
const st = top + ".state", a = process.argv.slice(2);
fs.mkdirSync(st, {{ recursive: true }});
fs.writeFileSync(path.join(st, "{name}.args"), a.join("\n"));
const read = (f, d) => {{ try {{ return fs.readFileSync(path.join(st, f), "utf8"); }} catch (e) {{ return d; }} }};
const val = (k) => {{ const i = a.indexOf(k); return i < 0 ? null : a[i + 1]; }};
for (const k of ["--out", "--meta", "--markdown", "--json", "--sarif"]) {{
  const f = val(k); if (f) {{ fs.mkdirSync(path.dirname(f), {{ recursive: true }}); fs.writeFileSync(f, read("{name}.comment", "## Security review: stub\nbody")); }}
}}
process.stdout.write(read("{name}.stdout", "stub {name}\n"));
process.exit(Number(read("{name}.exit", "0")));
"###
    )
}

/// An installed fake skill in `dir` (with its manifest).
fn fake_skill(dir: &Path) {
    let dr = dir.join("diff-review");
    std::fs::create_dir_all(&dr).unwrap();
    std::fs::write(dr.join("build-packet.cjs"), stub("build-packet")).unwrap();
    std::fs::write(dr.join("gate.cjs"), stub("gate")).unwrap();
    std::fs::write(dir.join("advise.cjs"), stub("advise")).unwrap();
    let m = Manifest {
        source: "test".into(),
        git_ref: "0".repeat(40),
        hash: content_hash(dir).unwrap(),
        installed_at: 0,
    };
    std::fs::write(dir.join(MANIFEST), serde_json::to_string(&m).unwrap()).unwrap();
}

fn state(dir: &Path) -> PathBuf {
    PathBuf::from(format!("{}.state", dir.display()))
}

/// Set what stub `script` does next.
fn set(dir: &Path, script: &str, exit: i32, comment: &str) {
    let st = state(dir);
    std::fs::create_dir_all(&st).unwrap();
    std::fs::write(st.join(format!("{script}.exit")), exit.to_string()).unwrap();
    std::fs::write(st.join(format!("{script}.comment")), comment).unwrap();
}

fn args_of(dir: &Path, script: &str) -> Vec<String> {
    std::fs::read_to_string(state(dir).join(format!("{script}.args")))
        .unwrap()
        .lines()
        .map(str::to_string)
        .collect()
}

fn agent(p: &Project, id: &str, role: Role) {
    p.ledger
        .register_agent(AgentInfo {
            id: id.into(),
            name: id.into(),
            aliases: vec![],
            role,
            kind: "claude".into(),
            pane_id: None,
            status: "idle".into(),
            context_used: None,
            last_seen: 0,
        })
        .unwrap();
}

struct Env {
    _d: tempfile::TempDir,
    root: PathBuf,
    skill: PathBuf,
    p: Project,
    /// Commits of t1: two, with another task's commit between them.
    commits: Vec<String>,
}

/// A git project: lead, worker w1, security reviewer `sec`, code reviewer
/// `rev`; task t1 (two commits, done by w1) awaits approval in lane
/// `security` only.
fn env() -> Env {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().canonicalize().unwrap();
    sh_git(&root, &["init", "-q"]);
    std::fs::write(root.join("README"), "x").unwrap();
    sh_git(&root, &["add", "README"]);
    sh_git(&root, &["commit", "-qm", "init"]);
    let mut commits = Vec::new();
    for (f, task) in [("a.rs", "t1"), ("b.rs", "t2"), ("c.rs", "t1")] {
        std::fs::write(root.join(f), f).unwrap();
        sh_git(&root, &["add", f]);
        sh_git(
            &root,
            &[
                "commit",
                "-qm",
                &format!("{task}: x\n\nJonggrang-Task: {task}\nJonggrang-Agent: w1"),
            ],
        );
        if task == "t1" {
            commits.push(sh_git(&root, &["rev-parse", "HEAD"]));
        }
    }
    let p = crate::project::open_unchecked(&root).unwrap();
    agent(&p, "lead", Role::Lead);
    agent(&p, "w1", Role::Worker);
    agent(&p, "sec", Role::Reviewer);
    p.ledger
        .set_agent_model(
            "sec",
            &jg_core::AgentModel {
                focus: Some(SECURITY_LANE.into()),
                ..Default::default()
            },
        )
        .unwrap();
    p.ledger
        .set_review_config(&ReviewConfig {
            required: vec![SECURITY_LANE.into()],
            ..Default::default()
        })
        .unwrap();
    p.ledger
        .add_task(NewTask {
            id: Some("t1".into()),
            title: "touch auth".into(),
            goal: String::new(),
            role: Role::Worker,
            paths: vec!["*.rs".into()],
            deps: vec![],
            agent: None,
            profile: None,
            graph: None,
            accept: None,
            preview: None,
            reviews: None,
        })
        .unwrap();
    p.ledger.next_task("w1").unwrap().unwrap();
    p.ledger
        .set_status("t1", TaskStatus::Approval, Some("abc123"))
        .unwrap();
    let skill = root.join("skill-home");
    fake_skill(&skill);
    Env {
        _d: d,
        root,
        skill,
        p,
        commits,
    }
}

fn status(e: &Env) -> TaskStatus {
    e.p.ledger.get_task("t1").unwrap().status
}

fn inbox_of(e: &Env, who: &str) -> Vec<String> {
    e.p.inbox
        .unread(who)
        .unwrap()
        .into_iter()
        .map(|m| m.body)
        .collect()
}

#[test]
fn task_commits_follow_the_trailer() {
    let e = env();
    assert_eq!(task_commits(&e.root, "t1").unwrap(), e.commits);
    assert!(task_commits(&e.root, "nope").unwrap().is_empty());
    assert!(task_commits(&e.root, "--all").is_err());
}

#[test]
fn packet_spans_the_task_commits_into_the_review_dir() {
    if !have_node() {
        return;
    }
    let e = env();
    let out = packet(&e.p, &e.skill, "t1", Some("sec")).unwrap();
    assert_eq!(out.code, 0, "{}", out.message);
    let a = args_of(&e.skill, "build-packet");
    let val = |k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
    assert_eq!(val("--base"), format!("{}^", e.commits[0]));
    assert_eq!(val("--head"), e.commits[1]);
    assert!(a.contains(&"--no-merge-base".to_string()));
    let dir = e.root.join(".jonggrang/reviews/t1");
    assert_eq!(PathBuf::from(val("--out")), dir.join("review-packet.md"));
    assert_eq!(PathBuf::from(val("--meta")), dir.join("review-meta.json"));
    assert!(!a.contains(&"--baseline".to_string()));
    assert!(
        out.message
            .contains(".jonggrang/reviews/t1/review-output.txt"),
        "{}",
        out.message
    );
    assert_eq!(status(&e), TaskStatus::Approval, "a packet decides nothing");
    // With a baseline it is passed on.
    std::fs::create_dir_all(e.root.join(".jonggrang/security")).unwrap();
    std::fs::write(e.root.join(".jonggrang/security/baseline.json"), "{}").unwrap();
    packet(&e.p, &e.skill, "t1", Some("sec")).unwrap();
    assert!(args_of(&e.skill, "build-packet").contains(&"--baseline".to_string()));
}

#[test]
fn nothing_to_review_approves_the_lane() {
    if !have_node() {
        return;
    }
    let e = env();
    set(&e.skill, "build-packet", 10, "");
    let out = packet(&e.p, &e.skill, "t1", Some("sec")).unwrap();
    assert_eq!(out.code, EXIT_NOTHING);
    assert!(out.message.contains("nothing to review"), "{}", out.message);
    assert_eq!(status(&e), TaskStatus::Done);
}

#[test]
fn a_task_without_commits_has_no_packet() {
    if !have_node() {
        return;
    }
    let e = env();
    e.p.ledger
        .add_task(NewTask {
            id: Some("t9".into()),
            title: "none".into(),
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
        })
        .unwrap();
    let err = packet(&e.p, &e.skill, "t9", Some("sec")).unwrap_err();
    assert!(err.to_string().contains("no commit"), "{err}");
}

/// Packet built, then the gate stub set to `exit` with `comment`.
fn gated(exit: i32, comment: &str, step: Step, who: &str) -> (Env, Outcome) {
    let e = env();
    assert_eq!(packet(&e.p, &e.skill, "t1", Some(who)).unwrap().code, 0);
    set(&e.skill, "gate", exit, comment);
    let out = gate(&e.p, &e.skill, "t1", None, step, Some(who)).unwrap();
    assert_eq!(out.code, exit);
    (e, out)
}

#[test]
fn gate_0_approves_with_the_summary() {
    if !have_node() {
        return;
    }
    let (e, out) = gated(
        0,
        "## Security review of this change: no findings\n",
        Step::First,
        "sec",
    );
    assert_eq!(status(&e), TaskStatus::Done, "{}", out.message);
    let ev =
        e.p.ledger
            .events_since(0)
            .unwrap()
            .into_iter()
            .rfind(|x| x.kind == "review.approved")
            .unwrap();
    assert_eq!(ev.data["lane"], "security");
    assert!(ev.data["note"].as_str().unwrap().contains("no findings"));
    // The policy: fail_on never and min_confidence medium by default.
    let a = args_of(&e.skill, "gate");
    let val = |k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
    assert_eq!(val("--fail-on"), "never");
    assert_eq!(val("--min-confidence"), "medium");
    assert_eq!(
        PathBuf::from(val("--input")),
        e.root.join(".jonggrang/reviews/t1/review-output.txt")
    );
    assert_eq!(
        PathBuf::from(val("--check-packet")),
        e.root.join(".jonggrang/reviews/t1/review-check.md")
    );
    for f in ["--markdown", "--sarif", "--json"] {
        assert!(PathBuf::from(val(f)).starts_with(e.root.join(".jonggrang/reviews/t1")));
    }
}

#[test]
fn gate_policy_comes_from_the_security_lane() {
    if !have_node() {
        return;
    }
    let e = env();
    let mut cfg = e.p.ledger.review_config().unwrap();
    cfg.lanes.insert(
        SECURITY_LANE.into(),
        ReviewLane {
            fail_on: Some("high".into()),
            min_confidence: Some("high".into()),
            ..Default::default()
        },
    );
    e.p.ledger.set_review_config(&cfg).unwrap();
    packet(&e.p, &e.skill, "t1", Some("sec")).unwrap();
    gate(&e.p, &e.skill, "t1", None, Step::First, Some("sec")).unwrap();
    let a = args_of(&e.skill, "gate");
    let val = |k: &str| a[a.iter().position(|x| x == k).unwrap() + 1].clone();
    assert_eq!(
        (val("--fail-on"), val("--min-confidence")),
        ("high".into(), "high".into())
    );
}

#[test]
fn gate_1_rejects_with_the_findings_and_tells_the_assignee() {
    if !have_node() {
        return;
    }
    let (e, out) = gated(
        1,
        "## 1 blocking finding\nSQL injection in a.rs:3\n",
        Step::First,
        "sec",
    );
    let t = e.p.ledger.get_task("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued, "{}", out.message);
    assert_eq!(t.assignee.as_deref(), Some("w1"));
    assert!(t.note.unwrap().contains("SQL injection in a.rs:3"));
    let msgs = inbox_of(&e, "w1");
    assert!(
        msgs.iter()
            .any(|m| m.contains("Security review rejected task t1") && m.contains("SQL injection")),
        "{msgs:?}"
    );
}

#[test]
fn gate_2_and_4_never_approve_and_tell_the_lead() {
    if !have_node() {
        return;
    }
    for (code, what) in [(2, "did not complete"), (4, "only part of the change")] {
        let (e, out) = gated(
            code,
            "## Security review: not completed\n",
            Step::First,
            "sec",
        );
        assert_eq!(status(&e), TaskStatus::Approval, "{code}: {}", out.message);
        let msgs = inbox_of(&e, "lead");
        assert!(
            msgs.iter().any(|m| m.contains(what) && m.contains("t1")),
            "{code}: {msgs:?}"
        );
        assert!(e
            .p
            .ledger
            .events_since(0)
            .unwrap()
            .iter()
            .any(|x| x.kind == "security.incomplete"));
    }
}

#[test]
fn gate_3_asks_for_the_second_check() {
    if !have_node() {
        return;
    }
    let (e, out) = gated(3, "## 1 blocking finding (medium)\n", Step::First, "sec");
    assert_eq!(status(&e), TaskStatus::Approval);
    assert!(
        out.message
            .contains(".jonggrang/reviews/t1/review-check.md"),
        "{}",
        out.message
    );
    assert!(
        out.message
            .contains("--verdicts .jonggrang/reviews/t1/review-verdicts.txt"),
        "{}",
        out.message
    );
    assert!(out.message.contains("--no-check"), "{}", out.message);
    // Step 2: the verdicts go to the gate (and not the check packet).
    set(
        &e.skill,
        "gate",
        0,
        "## Security review: no blocking findings\n",
    );
    let v = e.root.join(".jonggrang/reviews/t1/review-verdicts.txt");
    std::fs::write(&v, "{}").unwrap();
    let out = gate(
        &e.p,
        &e.skill,
        "t1",
        None,
        Step::Verdicts(v.clone()),
        Some("sec"),
    )
    .unwrap();
    assert_eq!(out.code, 0);
    let a = args_of(&e.skill, "gate");
    assert!(
        a.contains(&v.display().to_string()) && !a.contains(&"--check-packet".to_string()),
        "{a:?}"
    );
    assert_eq!(status(&e), TaskStatus::Done);
}

#[test]
fn gate_3_without_a_second_check_rejects() {
    if !have_node() {
        return;
    }
    let (e, out) = gated(3, "## 1 blocking finding (medium)\n", Step::NoCheck, "sec");
    let t = e.p.ledger.get_task("t1").unwrap();
    assert_eq!(t.status, TaskStatus::Queued, "{}", out.message);
    assert!(t
        .note
        .unwrap()
        .contains("second check of these findings was not done"));
}

#[test]
fn only_a_security_reviewer_acts() {
    if !have_node() {
        return;
    }
    for who in ["w1", "lead", "nobody"] {
        for code in [0, 1, 2] {
            let (e, out) = gated(code, "## result\n", Step::First, who);
            assert_eq!(
                status(&e),
                TaskStatus::Approval,
                "{who} {code}: {}",
                out.message
            );
            assert!(
                out.message.contains("No ledger change"),
                "{who} {code}: {}",
                out.message
            );
            assert!(inbox_of(&e, "lead").is_empty(), "{who} {code}: lead paged");
        }
    }
}

#[test]
fn gate_needs_the_packet_and_an_intact_skill() {
    if !have_node() {
        return;
    }
    let e = env();
    let err = gate(&e.p, &e.skill, "t1", None, Step::First, Some("sec")).unwrap_err();
    assert!(err.to_string().contains("security packet t1"), "{err}");
    std::fs::write(e.skill.join("diff-review/gate.cjs"), "process.exit(0)").unwrap();
    let err = packet(&e.p, &e.skill, "t1", Some("sec")).unwrap_err();
    assert!(
        err.to_string().contains("changed since it was installed"),
        "{err}"
    );
}

// ───────────────────────────── install ─────────────────────────────

/// A repository shaped like the skill's, with a link inside the skill.
fn skill_repo() -> (tempfile::TempDir, PathBuf, String) {
    let d = tempfile::tempdir().unwrap();
    let r = d.path().canonicalize().unwrap().join("src");
    let s = r.join(SKILL_SUBDIR);
    std::fs::create_dir_all(s.join("diff-review")).unwrap();
    std::fs::write(s.join("diff-review/build-packet.cjs"), "// v1").unwrap();
    std::fs::write(s.join("diff-review/gate.cjs"), "// v1").unwrap();
    std::fs::write(r.join("shared.md"), "shared").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("../../shared.md", s.join("SHARED.md")).unwrap();
    std::fs::write(r.join("LICENSE"), "MIT License").unwrap();
    sh_git(&r, &["init", "-q"]);
    sh_git(&r, &["add", "-A"]);
    sh_git(&r, &["commit", "-qm", "v1"]);
    let sha = sh_git(&r, &["rev-parse", "HEAD"]);
    (d, r, sha)
}

#[test]
fn install_pins_the_commit_and_resolves_links() {
    let (_d, repo, v1) = skill_repo();
    let home = tempfile::tempdir().unwrap();
    let dest = home.path().join("skills/security-audit");
    let src = repo.display().to_string();
    let (m, fresh) = install(&dest, &src, &v1, false).unwrap();
    assert!(fresh);
    assert_eq!(m.git_ref, v1);
    assert_eq!(installed(&dest).unwrap(), m);
    assert!(dest.join("LICENSE").is_file());
    #[cfg(unix)]
    {
        let meta = std::fs::symlink_metadata(dest.join("SHARED.md")).unwrap();
        assert!(meta.is_file(), "copied with links resolved");
        assert_eq!(
            std::fs::read_to_string(dest.join("SHARED.md")).unwrap(),
            "shared"
        );
    }
    // The same commit again: nothing to do.
    assert!(!install(&dest, &src, &v1, false).unwrap().1);
    // A newer commit at the source: pinned, so only by asking, and with --force.
    std::fs::write(
        repo.join(SKILL_SUBDIR).join("diff-review/gate.cjs"),
        "// v2",
    )
    .unwrap();
    sh_git(&repo, &["commit", "-qam", "v2"]);
    let v2 = sh_git(&repo, &["rev-parse", "HEAD"]);
    let err = install(&dest, &src, &v2, false).unwrap_err();
    assert!(err.to_string().contains("--force"), "{err}");
    // A short id works too.
    let (m2, _) = install(&dest, &src, &v2[..10], true).unwrap();
    assert_eq!(m2.git_ref, v2);
    assert_eq!(
        std::fs::read_to_string(dest.join("diff-review/gate.cjs")).unwrap(),
        "// v2"
    );
    // The old commit stays installable (pinning is by commit, not branch).
    let (m1, _) = install(&dest, &src, &v1, true).unwrap();
    assert_eq!(m1.git_ref, v1);
    // A modified copy is caught.
    std::fs::write(dest.join("diff-review/gate.cjs"), "// evil").unwrap();
    let err = installed(&dest).unwrap_err();
    assert!(
        format!("{err:#}").contains("changed since it was installed"),
        "{err:#}"
    );
    assert!(
        install(&dest, &src, &v1, false).is_err(),
        "a modified copy needs --force"
    );
    assert!(install(&dest, &src, &v1, true).unwrap().1);
}

#[test]
fn install_from_is_for_development_only_and_never_the_project() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("proj");
    let other = d.path().join("skill-src");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let e = check_from(&root, &other.display().to_string(), false).unwrap_err();
    assert!(e.to_string().contains(FROM_OK_ENV), "{e}");
    check_from(&root, &other.display().to_string(), true).unwrap();
    check_from(&root, "https://example.com/x.git", true).unwrap();
    for inside in [
        root.display().to_string(),
        format!("file://{}", root.join("sub").display()),
    ] {
        let e = check_from(&root, &inside, true).unwrap_err();
        assert!(e.to_string().contains("inside this project"), "{e}");
    }
}

#[test]
fn install_refuses_branches_and_unknown_commits() {
    let (_d, repo, _) = skill_repo();
    let home = tempfile::tempdir().unwrap();
    let dest = home.path().join("security-audit");
    let src = repo.display().to_string();
    let err = install(&dest, &src, "main", false).unwrap_err();
    assert!(err.to_string().contains("not a branch"), "{err}");
    let err = install(&dest, &src, "deadbeefdeadbeef", false).unwrap_err();
    assert!(format!("{err:#}").contains("deadbeefdeadbeef"), "{err:#}");
    assert!(!dest.exists(), "nothing half-installed");
    // A directory jonggrang did not install is not overwritten.
    std::fs::create_dir_all(&dest).unwrap();
    let sha = sh_git(&repo, &["rev-parse", "HEAD"]);
    assert!(install(&dest, &src, &sha, false).is_err());
}

#[cfg(unix)]
#[test]
fn install_refuses_a_link_that_leaves_the_repository() {
    let (_d, repo, _) = skill_repo();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "s").unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("secret"),
        repo.join(SKILL_SUBDIR).join("X.md"),
    )
    .unwrap();
    sh_git(&repo, &["add", "-A"]);
    sh_git(&repo, &["commit", "-qm", "link out"]);
    let sha = sh_git(&repo, &["rev-parse", "HEAD"]);
    let home = tempfile::tempdir().unwrap();
    let dest = home.path().join("security-audit");
    let err = install(&dest, &repo.display().to_string(), &sha, false).unwrap_err();
    assert!(format!("{err:#}").contains("outside"), "{err:#}");
    assert!(!dest.exists());
}

#[test]
fn audit_dry_run_names_the_command() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(
        audit(d.path(), &d.path().join("skill"), true, true).unwrap(),
        0
    );
}

#[test]
fn audit_runs_advise() {
    if !have_node() {
        return;
    }
    let e = env();
    assert_eq!(audit(&e.root, &e.skill, false, true).unwrap(), 0);
    let a = args_of(&e.skill, "advise");
    assert_eq!(a[0], "--repo");
    assert!(a.contains(&"--skip-symlinks".to_string()));
}

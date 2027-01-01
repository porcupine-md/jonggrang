//! Operator files/git tab tools on a temp git repository: listing, grep,
//! status, log, branches, the structured diff, stage/unstage/commit and
//! branch switch, with secrets left out and control-mode confirms.
use crate::operator::*;
use crate::ToolOut;
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

fn cfg(mode: Mode, projects: Vec<PathBuf>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: "scratch-op-files".into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: None,
        webhook: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn no_cli(_: &[String]) -> ToolOut {
    Err("no cli in this test".into())
}

fn git(root: &Path, a: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(a)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {a:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A repo with one commit (src/a.txt, README.md, a tracked .env) and a
/// local identity, so the operator's own commits work.
fn repo(d: &Path) -> PathBuf {
    let root = d.join("proj");
    std::fs::create_dir_all(root.join("src/deep")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    std::fs::write(root.join("src/a.txt"), "one\ntwo\nthree\n").unwrap();
    std::fs::write(root.join("src/deep/b.txt"), "needle here\n").unwrap();
    std::fs::write(root.join("README.md"), "# proj\nneedle\n").unwrap();
    std::fs::write(root.join(".env"), "SECRET_NEEDLE=1\n").unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.name", "t"]);
    git(&root, &["config", "user.email", "t@t"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "init"]);
    root
}

fn json_of(out: ToolOut) -> Value {
    let t = out.unwrap();
    serde_json::from_str(&t).unwrap_or_else(|e| panic!("{e}: {t}"))
}

fn names(v: &Value, key: &str) -> Vec<String> {
    v[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e.get("path").unwrap_or(e).as_str().unwrap().to_string())
        .collect()
}

#[test]
fn operator_files_list_walks_pages_and_flags_git() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    std::fs::write(root.join("src/a.txt"), "changed\n").unwrap();
    std::fs::write(root.join("src/new.txt"), "x").unwrap();
    std::fs::write(root.join("id_rsa"), "k").unwrap();
    let r = no_cli;
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let v = json_of(op.call("files_list", &Map::new()));
    let paths = names(&v, "entries");
    assert_eq!(paths, ["src", "README.md"], "{v}");
    assert_eq!(v["entries"][0]["type"], "dir");
    assert_eq!(v["entries"][0]["git_changed"], true);
    assert_eq!(v["entries"][1]["size"], 14);
    assert!(v["entries"][1]["mtime"].as_u64().unwrap() > 0);
    // Hidden: .env stays out (a secret), .git always.
    let v = json_of(op.call("files_list", &args(json!({"include_hidden": true}))));
    let paths = names(&v, "entries");
    assert!(
        !paths
            .iter()
            .any(|p| p == ".env" || p == ".git" || p == "id_rsa"),
        "{paths:?}"
    );
    let v = json_of(op.call("files_list", &args(json!({"path": "src", "depth": 3}))));
    assert_eq!(
        names(&v, "entries"),
        ["src/deep", "src/deep/b.txt", "src/a.txt", "src/new.txt"]
    );
    assert_eq!(v["entries"][2]["git"], " M");
    assert_eq!(v["entries"][3]["git"], "??");
    let p1 = json_of(op.call(
        "files_list",
        &args(json!({"path": "src", "depth": 3, "limit": 3})),
    ));
    assert_eq!(p1["entries"].as_array().unwrap().len(), 3);
    assert_eq!(p1["next_offset"], 3);
    let p2 = json_of(op.call(
        "files_list",
        &args(json!({"path": "src", "depth": 3, "limit": 3, "offset": 3})),
    ));
    assert_eq!(names(&p2, "entries"), ["src/new.txt"]);
    assert!(p2.get("next_offset").is_none());
    for bad in ["..", "../x", "/etc", "src/a.txt"] {
        let e = op
            .call("files_list", &args(json!({"path": bad})))
            .unwrap_err();
        assert!(
            e.contains("outside") || e.contains("relative") || e.contains("not a directory"),
            "{bad}: {e}"
        );
    }
}

#[test]
fn operator_grep_finds_matches_without_secrets() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    std::fs::write(root.join("src/untracked.txt"), "a needle too\n").unwrap();
    let r = no_cli;
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let v = json_of(op.call("grep", &args(json!({"pattern": "needle"}))));
    let mut paths = names(&v, "matches");
    paths.sort();
    assert_eq!(
        paths,
        ["README.md", "src/deep/b.txt", "src/untracked.txt"],
        "{v}"
    );
    assert_eq!(v["truncated"], false);
    let m = v["matches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["path"] == "README.md")
        .unwrap();
    assert_eq!(m["line"], 2);
    assert_eq!(m["text"], "needle");
    let v = json_of(op.call("grep", &args(json!({"pattern": "needle", "max": 1}))));
    assert_eq!(v["matches"].as_array().unwrap().len(), 1);
    assert_eq!(v["truncated"], true);
    let v = json_of(op.call(
        "grep",
        &args(json!({"pattern": "NEEDLE", "ignore_case": true, "path": "src/deep"})),
    ));
    assert_eq!(names(&v, "matches"), ["src/deep/b.txt"]);
    let v = json_of(op.call("grep", &args(json!({"pattern": "a.c", "fixed": true}))));
    assert!(v["matches"].as_array().unwrap().is_empty());
}

#[test]
fn operator_git_status_log_and_branches() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    git(&root, &["branch", "feature"]);
    std::fs::write(root.join("src/a.txt"), "changed\n").unwrap();
    std::fs::write(root.join("README.md"), "staged\n").unwrap();
    git(&root, &["add", "README.md"]);
    std::fs::write(root.join("src/new.txt"), "x").unwrap();
    std::fs::write(root.join(".env"), "SECRET_NEEDLE=2\n").unwrap();
    let r = no_cli;
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let s = json_of(op.call("git_status", &Map::new()));
    assert_eq!(s["branch"], "main");
    assert_eq!(
        s["staged"],
        json!([{"path": "README.md", "status": "modified"}])
    );
    assert_eq!(
        s["unstaged"],
        json!([{"path": "src/a.txt", "status": "modified"}])
    );
    assert_eq!(s["untracked"], json!(["src/new.txt"]));
    assert!(!s.to_string().contains(".env"), "{s}");
    let l = json_of(op.call("git_log", &Map::new()));
    assert_eq!(l["commits"][0]["subject"], "init");
    assert_eq!(l["commits"][0]["author"], "t");
    assert!(l.get("next_offset").is_none());
    let l = json_of(op.call("git_log", &args(json!({"path": "src/deep"}))));
    assert_eq!(l["commits"].as_array().unwrap().len(), 1);
    let b = json_of(op.call("git_branches", &Map::new()));
    assert_eq!(b["current"], "main");
    let names: Vec<&str> = b["branches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["feature", "main"]);
    assert_eq!(b["branches"][1]["current"], true);
    // Outside git.
    let plain = d.path().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let plain = std::fs::canonicalize(plain).unwrap();
    let op2 = Operator::new(cfg(Mode::ReadOnly, vec![plain]), &r);
    let e = op2.call("git_status", &Map::new()).unwrap_err();
    assert!(e.contains("not a git repository"), "{e}");
}

#[test]
fn operator_git_diff_is_structured_and_paged() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    std::fs::write(root.join("src/a.txt"), "one\nTWO\nthree\nfour\n").unwrap();
    std::fs::write(root.join("README.md"), "# proj\n").unwrap();
    std::fs::write(root.join("src/deep/b.txt"), "x".repeat(4000)).unwrap();
    std::fs::write(root.join(".env"), "SECRET_NEEDLE=2\n").unwrap();
    let r = no_cli;
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let v = json_of(op.call("git_diff", &Map::new()));
    assert_eq!(v["total_files"], 3, "{v}");
    assert!(!v.to_string().contains("SECRET"), "{v}");
    let files = v["files"].as_array().unwrap();
    assert_eq!(
        names(&v, "files"),
        ["README.md", "src/a.txt", "src/deep/b.txt"]
    );
    let a = &files[1];
    assert_eq!(a["status"], "modified");
    assert_eq!(a["additions"], 2);
    assert_eq!(a["deletions"], 1);
    let h = &a["hunks"][0];
    assert_eq!(h["old_start"], 1);
    assert_eq!(h["new_lines"], 4);
    assert_eq!(
        h["lines"],
        json!([" one", "-two", "+TWO", " three", "+four"])
    );
    // Paging by size: the big file goes to the next page.
    let p1 = json_of(op.call("git_diff", &args(json!({"max_bytes": 200}))));
    assert_eq!(names(&p1, "files"), ["README.md", "src/a.txt"], "{p1}");
    assert_eq!(p1["next_offset"], 2);
    let p2 = json_of(op.call("git_diff", &args(json!({"max_bytes": 200, "offset": 2}))));
    assert_eq!(names(&p2, "files"), ["src/deep/b.txt"]);
    assert_eq!(p2["files"][0]["truncated"], true);
    assert!(p2.get("next_offset").is_none());
    let one = json_of(op.call("git_diff", &args(json!({"max_files": 1}))));
    assert_eq!(one["next_offset"], 1);
    // Staged vs unstaged.
    git(&root, &["add", "README.md"]);
    let st = json_of(op.call("git_diff", &args(json!({"against": "staged"}))));
    assert_eq!(names(&st, "files"), ["README.md"]);
    let un = json_of(op.call("git_diff", &args(json!({"against": "unstaged"}))));
    assert_eq!(names(&un, "files"), ["src/a.txt", "src/deep/b.txt"]);
    let only = json_of(op.call("git_diff", &args(json!({"path": "src/deep"}))));
    assert_eq!(names(&only, "files"), ["src/deep/b.txt"]);
    let e = op
        .call("git_diff", &args(json!({"against": "nope"})))
        .unwrap_err();
    assert!(e.contains("against must be"), "{e}");
}

#[test]
fn operator_git_writes_need_control_and_confirm() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    std::fs::write(root.join("src/a.txt"), "changed\n").unwrap();
    std::fs::write(root.join("id_rsa"), "k").unwrap();
    let r = no_cli;
    let ro = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    for t in [
        "git_stage",
        "git_unstage",
        "git_commit",
        "git_branch_switch",
    ] {
        let e = ro
            .call(
                t,
                &args(json!({"paths": ["src/a.txt"], "message": "m", "branch": "x"})),
            )
            .unwrap_err();
        assert!(e.contains("read-only"), "{t}: {e}");
    }
    let deny = |_: &Ask| Verdict::Denied;
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()]), &r).with_confirmer(&deny);
    // Staging needs no confirm; secrets and escapes are refused.
    let s = json_of(op.call("git_stage", &args(json!({"paths": ["src/a.txt"]}))));
    assert_eq!(
        s["staged"],
        json!([{"path": "src/a.txt", "status": "modified"}])
    );
    for bad in [".env", "id_rsa", "../x", "/etc/passwd"] {
        let e = op
            .call("git_stage", &args(json!({"paths": [bad]})))
            .unwrap_err();
        assert!(
            e.contains("refused") || e.contains("relative") || e.contains("DENIED"),
            "{bad}: {e}"
        );
    }
    let s = json_of(op.call("git_unstage", &args(json!({"paths": ["src"]}))));
    assert!(s["staged"].as_array().unwrap().is_empty(), "{s}");
    assert_eq!(s["unstaged"].as_array().unwrap().len(), 1);
    let e = op
        .call("git_commit", &args(json!({"message": "m"})))
        .unwrap_err();
    assert!(e.contains("nothing staged"), "{e}");
    op.call("git_stage", &args(json!({"paths": ["src/a.txt"]})))
        .unwrap();
    let e = op
        .call("git_commit", &args(json!({"message": "m"})))
        .unwrap_err();
    assert!(e.contains("denied"), "{e}");
    let allow = |_: &Ask| Verdict::Once;
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()]), &r).with_confirmer(&allow);
    // A dirty tree refuses a switch (before any confirm).
    let e = op
        .call(
            "git_branch_switch",
            &args(json!({"branch": "x", "create": true})),
        )
        .unwrap_err();
    assert!(e.contains("uncommitted"), "{e}");
    let c = json_of(op.call("git_commit", &args(json!({"message": "Change a\n\nbody"}))));
    assert_eq!(c["subject"], "Change a");
    assert_eq!(c["branch"], "main");
    let l = json_of(op.call("git_log", &args(json!({"n": 1}))));
    assert_eq!(l["commits"][0]["subject"], "Change a");
    assert_eq!(l["next_offset"], 1);
    for bad in ["-x", "a..b", ""] {
        let e = op
            .call("git_branch_switch", &args(json!({"branch": bad})))
            .unwrap_err();
        assert!(
            e.contains("branch name") || e.contains("missing"),
            "{bad}: {e}"
        );
    }
    let s = json_of(op.call(
        "git_branch_switch",
        &args(json!({"branch": "topic", "create": true})),
    ));
    assert_eq!(s["branch"], "topic");
    let s = json_of(op.call("git_branch_switch", &args(json!({"branch": "main"}))));
    assert_eq!(s["branch"], "main");
    // A changed secret still counts as dirty.
    std::fs::write(root.join(".env"), "SECRET_NEEDLE=3\n").unwrap();
    let e = op
        .call("git_branch_switch", &args(json!({"branch": "topic"})))
        .unwrap_err();
    assert!(e.contains("uncommitted"), "{e}");
    assert!(confirm_reason("git_commit", &Map::new()).is_some());
    assert!(confirm_reason("git_branch_switch", &Map::new()).is_some());
    assert!(confirm_reason("git_stage", &Map::new()).is_none());
}

#[test]
fn operator_files_refuse_pathspec_magic() {
    let d = tempfile::tempdir().unwrap();
    // The project is a subdirectory: `:/` would name the whole repository.
    let outer = repo(d.path());
    let root = outer.join("src");
    let r = no_cli;
    let allow = |_: &Ask| Verdict::Once;
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()]), &r).with_confirmer(&allow);
    for bad in [":/", ":(top)", ":(glob)**", ":!x"] {
        for (tool, a) in [
            ("files_list", json!({"path": bad})),
            ("grep", json!({"pattern": "needle", "path": bad})),
            ("git_log", json!({"path": bad})),
            ("git_diff", json!({"path": bad})),
            ("git_stage", json!({"paths": [bad]})),
            ("git_unstage", json!({"paths": [bad]})),
        ] {
            let e = op.call(tool, &args(a)).unwrap_err();
            assert!(e.contains("refused"), "{tool} {bad}: {e}");
        }
    }
    // Paths are literal: a glob names no file.
    let l = json_of(op.call("git_log", &args(json!({"path": "*"}))));
    assert!(l["commits"].as_array().unwrap().is_empty(), "{l}");
    let l = json_of(op.call("git_log", &args(json!({"path": "a.txt"}))));
    assert_eq!(l["commits"].as_array().unwrap().len(), 1, "{l}");
}

#[test]
fn operator_git_stage_never_stages_secrets() {
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    // A tracked key, changed afterwards; a dir with an env file and a key.
    std::fs::write(root.join("id_rsa"), "old").unwrap();
    git(&root, &["add", "id_rsa"]);
    git(&root, &["commit", "-qm", "key"]);
    std::fs::write(root.join("id_rsa"), "new").unwrap();
    std::fs::write(root.join(".env"), "SECRET_NEEDLE=2\n").unwrap();
    std::fs::create_dir_all(root.join("conf")).unwrap();
    std::fs::write(root.join("conf/.env"), "X=1\n").unwrap();
    std::fs::write(root.join("conf/id_rsa"), "k").unwrap();
    std::fs::write(root.join("conf/ok.txt"), "fine\n").unwrap();
    let r = no_cli;
    let allow = |_: &Ask| Verdict::Once;
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()]), &r).with_confirmer(&allow);
    for p in [".", "conf"] {
        let s = json_of(op.call("git_stage", &args(json!({"paths": [p]}))));
        assert!(
            names(&s, "staged").contains(&"conf/ok.txt".to_string()),
            "{s}"
        );
    }
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["diff", "--cached", "--name-only"])
        .output()
        .unwrap();
    let staged = String::from_utf8_lossy(&out.stdout);
    assert_eq!(staged.trim(), "conf/ok.txt", "{staged}");
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args(["ls-files", "conf"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "conf/ok.txt");
}

/// What files_list, grep and the git read tools really return fits their
/// output schemas (the spec's result.schema the SDKs type from), with the
/// optional keys present: a rename, a new branch, pages, truncation.
#[test]
fn operator_files_and_git_results_fit_their_output_schemas() {
    use crate::operator_spec::schema::{output_schema, violation};
    let d = tempfile::tempdir().unwrap();
    let root = repo(d.path());
    git(&root, &["branch", "side"]);
    git(&root, &["mv", "src/a.txt", "src/moved.txt"]);
    std::fs::write(root.join("README.md"), "# proj\nneedle\nmore\n").unwrap();
    std::fs::write(root.join("src/new.txt"), "needle").unwrap();
    let r = no_cli;
    let op = Operator::new(cfg(Mode::ReadOnly, vec![root.clone()]), &r);
    let calls = [
        ("files_list", json!({"depth": 3, "limit": 2})),
        ("files_list", json!({})),
        ("grep", json!({"pattern": "needle", "max": 1})),
        ("git_status", json!({})),
        ("git_log", json!({"n": 1})),
        ("git_branches", json!({})),
        ("git_diff", json!({"against": "staged"})),
        ("git_diff", json!({"max_bytes": 1})),
        ("host_info", json!({})),
    ];
    for (tool, a) in calls {
        let v = json_of(op.call(tool, &args(a)));
        let s = output_schema(tool).unwrap();
        assert_eq!(violation(&v, &s, "$"), None, "{tool}: {v}");
    }
    let st = json_of(op.call("git_status", &Map::new()));
    assert_eq!(st["staged"][0]["from"], "src/a.txt", "{st}");
}

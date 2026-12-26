//! The bot's forge calls against fake gh and glab (fixtures/gh.sh,
//! fixtures/glab.sh): events since a cursor, replies, pull/merge requests,
//! review comments, and the bot's own CLI variables. No network.
use super::*;
use std::os::unix::fs::PermissionsExt;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/forge/fixtures");
const SINCE: &str = "2026-12-26T00:00:00Z";

struct Fake {
    _dir: tempfile::TempDir,
    root: PathBuf,
    fake: PathBuf,
    bin: PathBuf,
}

fn fake(name: &str) -> Fake {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    std::fs::create_dir_all(&root).unwrap();
    let fake = dir.path().join(name);
    std::fs::create_dir_all(fake.join("api")).unwrap();
    let bin = fake.join(name);
    std::fs::copy(format!("{FIX}/{name}.sh"), &bin).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle(&bin);
    // The warm-up run above logged `--version`; start each test clean.
    let _ = std::fs::remove_file(fake.join("calls.log"));
    Fake {
        _dir: dir,
        root,
        fake,
        bin,
    }
}

/// Wait until a freshly written fake binary can be executed. Another test
/// thread may fork while this one still had the file open for writing; that
/// child holds the write fd until it execs, and exec fails with ETXTBSY
/// ("Text file busy") in that window. Once one exec succeeds the window is
/// over: our own fd is closed, so no later fork can inherit it.
fn settle(bin: &Path) {
    for _ in 0..100 {
        match std::process::Command::new(bin)
            .arg("--version")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Err(e) if e.kind() == std::io::ErrorKind::ExecutableFileBusy => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => return,
        }
    }
    panic!("{} stayed busy", bin.display())
}

impl Fake {
    fn api(&self, path: &str, body: &str) {
        let name: String = path
            .chars()
            .map(|c| if "/?&=:{}".contains(c) { '_' } else { c })
            .collect();
        std::fs::write(self.fake.join("api").join(format!("{name}.json")), body).unwrap();
    }
    fn calls(&self) -> String {
        std::fs::read_to_string(self.fake.join("calls.log")).unwrap_or_default()
    }
}

#[test]
fn mentions_whole_word_only() {
    assert!(mentions("hey @Jonggrang-Dev review", "jonggrang-dev"));
    assert!(mentions("@jonggrang-dev, pickup", "jonggrang-dev"));
    assert!(!mentions("@jonggrang-devx pickup", "jonggrang-dev"));
    assert!(!mentions("mail a@jonggrang-dev", "jonggrang-dev"));
    assert!(!mentions("jonggrang-dev pickup", "jonggrang-dev"));
}

#[test]
fn github_events_since_a_cursor() {
    let f = fake("gh");
    f.api(
        "repos/{owner}/{repo}/issues?assignee=jonggrang-dev&state=open&per_page=100",
        r#"[{"number": 4, "updated_at": "2026-12-26T00:05:00Z", "html_url": "https://github.com/o/r/issues/4"},
            {"number": 3, "updated_at": "2026-12-20T00:00:00Z", "html_url": "https://github.com/o/r/issues/3"}]"#,
    );
    f.api(
        "repos/{owner}/{repo}/issues/4/events?per_page=100",
        r#"[{"id": 70, "event": "assigned", "assignee": {"login": "someone"}, "actor": {"login": "ann"}, "created_at": "2026-12-26T00:01:00Z"},
            {"id": 71, "event": "assigned", "assignee": {"login": "jonggrang-dev"}, "actor": {"login": "ann"}, "created_at": "2026-12-26T00:04:00Z"}]"#,
    );
    f.api(
        &format!("repos/{{owner}}/{{repo}}/issues/comments?since={SINCE}&sort=created&direction=asc&per_page=100"),
        r#"[{"id": 501, "body": "@jonggrang-dev review security", "user": {"login": "ann"},
             "html_url": "https://github.com/o/r/pull/9#issuecomment-501",
             "issue_url": "https://api.github.com/repos/o/r/issues/9", "created_at": "2026-12-26T00:02:00Z"},
            {"id": 502, "body": "no mention here", "user": {"login": "bob"},
             "html_url": "https://github.com/o/r/issues/4#issuecomment-502",
             "issue_url": "https://api.github.com/repos/o/r/issues/4", "created_at": "2026-12-26T00:03:00Z"}]"#,
    );
    let fg = with_bin(Kind::Github, f.bin.clone());
    let evs = fg.events(&f.root, "jonggrang-dev", Some(SINCE)).unwrap();
    assert_eq!(evs.len(), 2, "{evs:?}");
    assert_eq!(evs[0].id, "gh-comment:501");
    assert_eq!(evs[0].kind, EventKind::Mention);
    assert_eq!((evs[0].number, evs[0].pr), (9, true));
    assert_eq!(evs[0].author, "ann");
    assert_eq!(evs[1].id, "gh-assign:71");
    assert_eq!(evs[1].kind, EventKind::Assigned);
    assert_eq!(
        (evs[1].number, evs[1].pr, evs[1].author.as_str()),
        (4, false, "ann")
    );
    assert!(
        !f.calls().contains("issues/3/events"),
        "old issues are skipped"
    );
    assert!(fg.events(&f.root, "bad login", Some(SINCE)).is_err());
}

#[test]
fn github_writes() {
    let f = fake("gh");
    let fg = with_bin(Kind::Github, f.bin.clone());
    fg.reply(&f.root, 4, false, "hello").unwrap();
    let url = fg.create_pr(&f.root, "bot/t1", "main", "T", "B").unwrap();
    assert_eq!(url, "https://github.com/o/r/pull/77");
    fg.review_comment(&f.root, 9, "looks fine").unwrap();
    let calls = f.calls();
    assert!(
        calls.contains("api -X POST repos/{owner}/{repo}/issues/4/comments -f body=hello"),
        "{calls}"
    );
    assert!(
        calls.contains("pr create --head bot/t1 --base main --title T --body B"),
        "{calls}"
    );
    assert!(
        calls.contains("pr review 9 --comment --body looks fine"),
        "{calls}"
    );
}

#[test]
fn gitlab_events_since_a_cursor() {
    let f = fake("glab");
    f.api(
        &format!("projects/:id/issues?assignee_username=jonggrang-dev&state=opened&per_page=100&updated_after={}", enc_for_test(SINCE)),
        r#"[{"iid": 5, "web_url": "https://gitlab.com/g/p/-/issues/5"}]"#,
    );
    f.api(
        "projects/:id/issues/5/notes?sort=desc&per_page=100",
        r#"[{"id": 88, "system": true, "body": "assigned to @jonggrang-dev", "author": {"username": "ann"}, "created_at": "2026-12-26T00:04:00Z"},
            {"id": 87, "system": false, "body": "assigned to @jonggrang-dev please", "author": {"username": "eve"}, "created_at": "2026-12-26T00:03:00Z"}]"#,
    );
    f.api("projects/:id", r#"{"id": 1234}"#);
    f.api(
        "todos?project_id=1234&per_page=100",
        r#"[{"id": 901, "action_name": "mentioned", "body": "@jonggrang-dev pickup", "author": {"username": "ann"},
             "target_type": "MergeRequest", "target": {"iid": 12}, "target_url": "https://gitlab.com/g/p/-/merge_requests/12",
             "created_at": "2026-12-26T00:02:00Z"},
            {"id": 900, "action_name": "mentioned", "body": "@jonggrang-dev old", "author": {"username": "ann"},
             "target_type": "Issue", "target": {"iid": 2}, "target_url": "x", "created_at": "2026-12-25T00:00:00Z"},
            {"id": 902, "action_name": "assigned", "body": "x", "author": {"username": "ann"},
             "target_type": "Issue", "target": {"iid": 2}, "target_url": "x", "created_at": "2026-12-26T00:02:00Z"}]"#,
    );
    let fg = with_bin(Kind::Gitlab, f.bin.clone());
    let evs = fg.events(&f.root, "jonggrang-dev", Some(SINCE)).unwrap();
    assert_eq!(evs.len(), 2, "{evs:?}");
    assert_eq!(evs[0].id, "gl-todo:901");
    assert_eq!((evs[0].number, evs[0].pr), (12, true));
    assert_eq!(evs[1].id, "gl-assign:88");
    assert_eq!(evs[1].author, "ann", "only system notes say who assigned");
}

#[test]
fn gitlab_writes() {
    let f = fake("glab");
    let fg = with_bin(Kind::Gitlab, f.bin.clone());
    fg.reply(&f.root, 4, false, "hi").unwrap();
    fg.reply(&f.root, 12, true, "hi mr").unwrap();
    let url = fg.create_pr(&f.root, "bot/t1", "main", "T", "B").unwrap();
    assert_eq!(url, "https://gitlab.com/g/p/-/merge_requests/9");
    fg.review_comment(&f.root, 12, "ok").unwrap();
    let calls = f.calls();
    assert!(calls.contains("issue note 4 -m hi"), "{calls}");
    assert!(calls.contains("mr note 12 -m hi mr"), "{calls}");
    assert!(calls.contains("mr note 12 -m ok"), "{calls}");
    assert!(
        calls.contains(
            "mr create --source-branch bot/t1 --target-branch main --title T --description B --yes"
        ),
        "{calls}"
    );
}

#[test]
fn the_cli_env_reaches_the_child_only() {
    let f = fake("gh");
    // A gh that prints the variables it sees.
    let bin = f.fake.join("envgh");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho \"dir=$GH_CONFIG_DIR tok=${GH_TOKEN:-none}\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    settle(&bin);
    let cli = Cli {
        bin,
        env: vec![("GH_CONFIG_DIR".into(), "/bot/github".into())],
        remove: vec!["GH_TOKEN".into()],
    };
    let out = run_cli(&cli, &f.root, &["api", "user"]).unwrap();
    assert_eq!(out.trim(), "dir=/bot/github tok=none");
    assert!(std::env::var("GH_CONFIG_DIR").ok().as_deref() != Some("/bot/github"));
}

#[test]
fn last_url_and_before() {
    assert_eq!(
        last_url("Creating\nhttps://x/pull/1\n").as_deref(),
        Some("https://x/pull/1")
    );
    assert_eq!(last_url("nothing"), None);
    assert!(before("2026-12-25T23:59:59Z", SINCE));
    assert!(!before("2026-12-26T07:00:00+07:00", SINCE));
    assert!(!before("junk", SINCE));
}

fn enc_for_test(s: &str) -> String {
    gitlab::enc(s)
}

#[test]
fn github_pr_state() {
    let f = fake("gh");
    let fg = with_bin(Kind::Github, f.bin.clone());
    let pr = |n: u64, body: &str| f.api(&format!("repos/{{owner}}/{{repo}}/pulls/{n}"), body);
    pr(1, r#"{"state":"open","merged":false,"merged_at":null}"#);
    pr(
        2,
        r#"{"state":"closed","merged":true,"merged_at":"2026-12-26T01:00:00Z"}"#,
    );
    pr(3, r#"{"state":"closed","merged":false,"merged_at":null}"#);
    pr(
        4,
        r#"{"state":"closed","merged_at":"2026-12-26T01:00:00Z"}"#,
    );
    pr(5, r#"{"state":"weird"}"#);
    assert_eq!(fg.pr_state(&f.root, 1).unwrap(), PrState::Open);
    assert_eq!(fg.pr_state(&f.root, 2).unwrap(), PrState::Merged);
    assert_eq!(fg.pr_state(&f.root, 3).unwrap(), PrState::Closed);
    assert_eq!(fg.pr_state(&f.root, 4).unwrap(), PrState::Merged);
    assert!(fg.pr_state(&f.root, 5).is_err());
    assert!(fg.pr_state(&f.root, 6).is_err(), "404 is an error");
}

#[test]
fn gitlab_mr_state() {
    let f = fake("glab");
    let fg = with_bin(Kind::Gitlab, f.bin.clone());
    let mr = |n: u64, st: &str| {
        f.api(
            &format!("projects/:id/merge_requests/{n}"),
            &format!(r#"{{"iid":{n},"state":"{st}"}}"#),
        )
    };
    mr(1, "opened");
    mr(2, "merged");
    mr(3, "closed");
    mr(4, "locked");
    mr(5, "weird");
    assert_eq!(fg.pr_state(&f.root, 1).unwrap(), PrState::Open);
    assert_eq!(fg.pr_state(&f.root, 2).unwrap(), PrState::Merged);
    assert_eq!(fg.pr_state(&f.root, 3).unwrap(), PrState::Closed);
    assert_eq!(fg.pr_state(&f.root, 4).unwrap(), PrState::Open);
    assert!(fg.pr_state(&f.root, 5).is_err());
}

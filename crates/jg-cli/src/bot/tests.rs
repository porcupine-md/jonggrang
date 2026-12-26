//! The poll loop against a fake forge: trust, dedupe, refusal once per
//! thread, switches, dispatch, and the bot's own env.
use super::*;
use crate::forge::{Event, EventKind, Issue, Job, Pr, Run};
use std::sync::Mutex;

#[derive(Default)]
struct Fake {
    events: Vec<Event>,
    writers: Vec<&'static str>,
    replies: Mutex<Vec<(u64, String)>>,
}

impl Forge for Fake {
    fn kind(&self) -> Kind {
        Kind::Github
    }
    fn check(&self, _: &Path) -> Result<(), String> {
        Ok(())
    }
    fn runs(&self, _: &Path, _: &str) -> anyhow::Result<Vec<Run>> {
        Ok(vec![])
    }
    fn jobs(&self, _: &Path, _: &Run) -> anyhow::Result<Vec<Job>> {
        Ok(vec![])
    }
    fn failed_logs(&self, _: &Path, _: &Run, _: &[&Job]) -> HashMap<String, String> {
        HashMap::new()
    }
    fn job_command(&self, _: &Path, _: &Run, _: &Job) -> Option<String> {
        None
    }
    fn review(&self, _: &Path) -> anyhow::Result<Option<Pr>> {
        Ok(None)
    }
    fn issues(&self, _: &Path, _: &str, _: usize) -> anyhow::Result<Vec<Issue>> {
        Ok(vec![])
    }
    fn comment(&self, _: &Path, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn close(&self, _: &Path, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn can_write(&self, _: &Path, login: &str) -> bool {
        self.writers.contains(&login)
    }
    fn events(&self, _: &Path, _: &str, _: Option<&str>) -> anyhow::Result<Vec<Event>> {
        Ok(self.events.clone())
    }
    fn reply(&self, _: &Path, n: u64, _: bool, body: &str) -> anyhow::Result<()> {
        self.replies.lock().unwrap().push((n, body.to_string()));
        Ok(())
    }
    fn create_pr(&self, _: &Path, _: &str, _: &str, _: &str, _: &str) -> anyhow::Result<String> {
        Ok("https://x/pull/1".into())
    }
    fn review_comment(&self, _: &Path, _: u64, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
    fn checkout_pr(&self, _: &Path, _: u64, _: &Path) -> anyhow::Result<()> {
        Ok(())
    }
}

fn ev(id: &str, n: u64, author: &str, body: &str) -> Event {
    Event {
        id: id.into(),
        kind: EventKind::Mention,
        number: n,
        pr: false,
        author: author.into(),
        body: body.into(),
        url: String::new(),
        created: "2026-12-26T00:00:00Z".into(),
    }
}

fn cfg() -> Config {
    serde_yaml::from_str("login: jonggrang-dev\nreview: false\n").unwrap()
}

#[test]
fn trust_dedupe_refusal_and_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut assigned = ev("a1", 4, "ann", "");
    assigned.kind = EventKind::Assigned;
    let fg = Fake {
        events: vec![
            ev("c1", 1, "jonggrang-dev", "@jonggrang-dev pickup"),
            ev("c2", 2, "eve", "@jonggrang-dev pickup"),
            ev("c3", 2, "eve", "@jonggrang-dev stop"),
            ev("c4", 3, "ann", "@jonggrang-dev review code"),
            ev("c5", 3, "ann", "@jonggrang-dev why?"),
            assigned,
        ],
        writers: vec!["ann"],
        ..Fake::default()
    };
    let mut st = State::default();
    // Stubs for the behaviours that start teams or reviews, so this test
    // never reaches a real candi session; their own tests cover them.
    let h: Vec<Box<dyn Handler>> = vec![
        Box::new(handler::Stub {
            name: "pickup",
            takes: |c| matches!(c, Command::Pickup | Command::Stop),
        }),
        Box::new(handler::Stub {
            name: "review",
            takes: |c| matches!(c, Command::Review(_)),
        }),
        Box::new(relay::Relay::new()),
    ];
    let r = poll_once(root, &fg, &cfg(), &mut st, &h, 1_000_000).unwrap();
    assert_eq!(r.lines.len(), 6, "{:?}", r.lines);
    let replies = fg.replies.lock().unwrap().clone();
    let on = |n: u64| -> Vec<String> {
        replies
            .iter()
            .filter(|(m, _)| *m == n)
            .map(|(_, b)| b.clone())
            .collect()
    };
    assert!(on(1).is_empty(), "the bot's own comment is skipped");
    assert_eq!(on(2).len(), 1, "one refusal per thread: {:?}", on(2));
    assert!(on(2)[0].contains(REFUSAL));
    assert!(on(3)[0].contains("turned off"), "{:?}", on(3));
    // Relay passes the question on; this temp dir has no project to ask.
    assert!(
        on(3)[1].contains("could not pass this to the lead"),
        "{:?}",
        on(3)
    );
    assert!(
        on(4)[0].contains("`pickup` is not built yet"),
        "{:?}",
        on(4)
    );
    // Saved, and nothing runs twice.
    let mut again = State::read(root).unwrap();
    assert_eq!(again.handled.len(), 6);
    assert!(again.cursor.is_some());
    let r = poll_once(root, &fg, &cfg(), &mut again, &h, 1_000_060).unwrap();
    assert!(r.lines.is_empty(), "{:?}", r.lines);
    assert_eq!(fg.replies.lock().unwrap().len(), replies.len());
}

#[test]
fn config_defaults_and_checks() {
    let c: Config = serde_yaml::from_str("login: jonggrang-dev\n").unwrap();
    assert_eq!(c.interval, 60);
    assert_eq!(c.lanes, vec![Lane::Code, Lane::Security]);
    assert_eq!(c.max_teams, 2);
    assert!(c.pickup && c.review && c.relay);
    assert!(c.validate().is_ok());
    let bad: Config = serde_yaml::from_str("login: 'a b'\n").unwrap();
    assert!(bad.validate().is_err());
    assert!(serde_yaml::from_str::<Config>("login: x\nlanes: [perf]\n").is_err());
    let t = crate::team::Team::parse(&format!(
        "{}bot:\n  login: jonggrang-dev\n  lanes: [code, e2e]\n",
        crate::team::EXAMPLE
    ))
    .unwrap();
    assert_eq!(t.bot.unwrap().lanes, vec![Lane::Code, Lane::E2e]);
}

#[test]
fn the_bot_env_stays_on_its_children() {
    let dir = std::path::Path::new("/x/jonggrang/bot/github");
    let cli = bot_cli_at(Kind::Github, "gh".into(), dir);
    assert_eq!(
        cli.env,
        vec![("GH_CONFIG_DIR".to_string(), dir.display().to_string())]
    );
    for k in [
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GITLAB_TOKEN",
        "GLAB_CONFIG_DIR",
    ] {
        assert!(cli.remove.iter().any(|r| r == k), "{k}");
    }
    let c = cli.command();
    let set: Vec<_> = c.get_envs().collect();
    assert!(set.iter().any(|(k, v)| *k == "GH_TOKEN" && v.is_none()));
    // jonggrang's own env is untouched, so agents never inherit it.
    assert_ne!(
        std::env::var("GH_CONFIG_DIR").ok().as_deref(),
        Some("/x/jonggrang/bot/github")
    );
    // Agent panes drop the bot's variables whatever the harness.
    for kind in jg_hook::harness::KINDS {
        let s = crate::orchestrate::scrub_env(kind, &[], &[]);
        for k in ["GH_CONFIG_DIR", "GLAB_CONFIG_DIR", "GITLAB_TOKEN"] {
            assert!(
                s.remove.iter().any(|p| crate::orchestrate::env_glob(p, k))
                    && !s.keep.iter().any(|p| p == k),
                "{kind} keeps {k}"
            );
        }
    }
}

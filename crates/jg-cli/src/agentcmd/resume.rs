//! Automatic resume: an agent whose pane is gone (the candi server died,
//! the machine rebooted, the team was stopped) comes back with its OWN
//! last conversation when its harness can resume one, else fresh.
//! docs/teams.md "Automatic resume".
//!
//! Safety: only the session the agent's own hooks recorded (never another
//! agent's, never a folder-wide "continue"), only for this project root,
//! never as root, never one that already runs (a process or another agent
//! of this start has it), never a near-full context
//! (`restart_fresh_above`).
use jg_proto::AgentSession;
use std::collections::HashSet;
use std::path::Path;

/// Running as root: never resume (nor autostart) there.
pub(crate) fn running_as_root() -> bool {
    // SAFETY: geteuid(2) has no preconditions and cannot fail.
    unsafe { libc::geteuid() == 0 }
}

/// The value to resume: a Claude transcript recorded as a path (before
/// session ids were recorded) becomes its id.
fn resume_value(s: &AgentSession) -> Option<String> {
    match (s.harness.as_str(), s.kind.as_str()) {
        ("claude", "path") => jg_hook::claude_session_id(&s.value),
        (_, "path") => jg_hook::resume::valid_path(&s.value).then(|| s.value.clone()),
        _ => jg_hook::resume::valid_id(&s.value).then(|| s.value.clone()),
    }
}

/// The launch args that resume `s` for harness `kind`, from its fresh
/// `base` args. `None`: this harness cannot resume, or the record is for
/// another harness or is not argv safe. Folder-wide flags (`--continue`,
/// `-c` for claude/pi, pi's `--resume` picker) are dropped.
pub(crate) fn resume_argv(kind: &str, base: &[String], s: &AgentSession) -> Option<Vec<String>> {
    if s.harness != kind {
        return None;
    }
    let v = resume_value(s)?;
    let strip = |drop: &[&str]| -> Vec<String> {
        base.iter()
            .filter(|a| !drop.contains(&a.as_str()))
            .cloned()
            .collect()
    };
    let mut out = match kind {
        "claude" => {
            let mut a = strip(&["--continue", "-c"]);
            a.extend(["--resume".into(), v]);
            a
        }
        // `codex [options] resume <id>`: the subcommand after the options.
        "codex" => {
            let mut a = base.to_vec();
            a.extend(["resume".into(), v]);
            a
        }
        "opencode" => {
            let mut a = strip(&["--continue", "-c"]);
            a.extend(["--session".into(), v]);
            a
        }
        "pi" => {
            let mut a = strip(&["--continue", "-c", "--resume", "-r", "--no-session"]);
            a.extend(["--session".into(), v]);
            a
        }
        _ => return None,
    };
    out.shrink_to_fit();
    Some(out)
}

/// Why an agent starts fresh rather than resumed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Plan {
    /// Launch with these args and the short "you were restarted" note.
    Resume { args: Vec<String>, key: String },
    /// Fresh, with the reason (logged; `None`: nothing to resume, quietly).
    Fresh(Option<String>),
}

/// What [`decide`] looks at for one agent.
pub(crate) struct Ask<'a> {
    pub kind: &'a str,
    pub base: &'a [String],
    pub session: Option<&'a AgentSession>,
    pub root: &'a Path,
    /// `--fresh` / `resume_agents: false`.
    pub fresh: bool,
    pub as_root: bool,
    /// Its last context use was above `restart_fresh_above` (the percent).
    pub too_full: Option<u8>,
    /// Sessions already taken by this start (no double resume).
    pub taken: &'a HashSet<String>,
    /// Is a process already running this session?
    pub in_use: &'a dyn Fn(&str) -> bool,
}

fn same_root(a: &str, b: &Path) -> bool {
    let a = Path::new(a);
    a == b || a.canonicalize().ok() == b.canonicalize().ok() && a.exists()
}

/// Resume or fresh, pure but for the checks it is handed.
pub(crate) fn decide(q: &Ask) -> Plan {
    let fresh = |why: &str| Plan::Fresh(Some(why.to_string()));
    if q.fresh {
        return Plan::Fresh(None);
    }
    let Some(s) = q.session else {
        return Plan::Fresh(None);
    };
    if !jg_hook::resume::RESUMABLE.contains(&q.kind) {
        return Plan::Fresh(None);
    }
    if q.as_root {
        return fresh("running as root: never resumed");
    }
    if s.harness != q.kind {
        return fresh(&format!(
            "its recorded session is a {} one, it now runs {}",
            s.harness, q.kind
        ));
    }
    if !same_root(&s.root, q.root) {
        return fresh("its recorded session is for another project root");
    }
    if let Some(pct) = q.too_full {
        return fresh(&format!(
            "its last context was at {pct}% (restart_fresh_above)"
        ));
    }
    let Some(args) = resume_argv(q.kind, q.base, s) else {
        return fresh("its recorded session is not usable");
    };
    if s.kind == "path" && s.harness != "claude" && !Path::new(&s.value).is_file() {
        return fresh("its session file is gone");
    }
    let key = format!("{}\u{0}{}", s.harness, s.value);
    if q.taken.contains(&key) {
        return fresh("another agent resumes the same session");
    }
    let v = resume_value(s).unwrap_or_default();
    if (q.in_use)(&v) {
        return fresh("its session already runs in another process");
    }
    Plan::Resume { args, key }
}

/// Is a process running with `value` (a session id or file) in its command
/// line? `ps -axo args`, so it works on Linux and macOS; unknown: no.
pub(crate) fn session_in_use(value: &str) -> bool {
    if value.len() < 6 {
        return false;
    }
    let me = std::process::id().to_string();
    let Ok(out) = std::process::Command::new("ps")
        .args(["-axo", "pid=,args="])
        .output()
    else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout).lines().any(|l| {
        let l = l.trim_start();
        let (pid, args) = l.split_once(' ').unwrap_or((l, ""));
        pid != me && args.contains(value)
    })
}

/// What a harness prints when it cannot find the session it was asked to
/// resume (claude: "No conversation found with session ID: …"; codex: "No
/// saved session found …"; opencode/pi: "Session not found" / "session file
/// not found"), lower-case.
const RESUME_FAILURES: &[&str] = &[
    "no conversation found",
    "no saved session",
    "session not found",
    "session file not found",
    "no session found",
    "could not find session",
    "no such session",
    "failed to resume",
];

/// How many "could not resume the session" messages `pane_text` shows: a
/// count, so a relaunch in the same pane can skip the ones already there.
pub(crate) fn resume_failures(pane_text: &str) -> usize {
    let t = pane_text.to_ascii_lowercase();
    RESUME_FAILURES.iter().map(|p| t.matches(p).count()).sum()
}

/// The pane says the harness could not find the session to resume.
pub(crate) fn resume_failed(pane_text: &str) -> bool {
    resume_failures(pane_text) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(harness: &str, kind: &str, value: &str) -> AgentSession {
        AgentSession {
            harness: harness.into(),
            kind: kind.into(),
            value: value.into(),
            root: "/p".into(),
        }
    }

    fn base() -> Vec<String> {
        vec!["--model".into(), "x".into(), "--continue".into()]
    }

    #[test]
    fn agent_resume_argv_per_harness() {
        let b = base();
        assert_eq!(
            resume_argv("claude", &b, &s("claude", "id", "0b1e-2f")).unwrap(),
            ["--model", "x", "--resume", "0b1e-2f"]
        );
        assert_eq!(
            resume_argv(
                "claude",
                &[],
                &s("claude", "path", "/h/.claude/projects/-p/0b1e-2f.jsonl")
            )
            .unwrap(),
            ["--resume", "0b1e-2f"]
        );
        let c = vec!["-c".to_string(), "k=v".into()];
        assert_eq!(
            resume_argv("codex", &c, &s("codex", "id", "019a-77")).unwrap(),
            ["-c", "k=v", "resume", "019a-77"]
        );
        assert_eq!(
            resume_argv("opencode", &[], &s("opencode", "id", "ses_1")).unwrap(),
            ["--session", "ses_1"]
        );
        assert_eq!(
            resume_argv("pi", &b, &s("pi", "path", "/h/s/a.jsonl")).unwrap(),
            ["--model", "x", "--session", "/h/s/a.jsonl"]
        );
        // Another harness's record, an unsafe id, a harness without resume.
        assert_eq!(resume_argv("pi", &b, &s("claude", "id", "abc")), None);
        assert_eq!(resume_argv("codex", &b, &s("codex", "id", "--last")), None);
        assert_eq!(resume_argv("gemini", &b, &s("gemini", "id", "abc")), None);
    }

    fn ask<'a>(
        kind: &'a str,
        session: Option<&'a AgentSession>,
        taken: &'a HashSet<String>,
        in_use: &'a dyn Fn(&str) -> bool,
    ) -> Ask<'a> {
        Ask {
            kind,
            base: &[],
            session,
            root: Path::new("/p"),
            fresh: false,
            as_root: false,
            too_full: None,
            taken,
            in_use,
        }
    }

    #[test]
    fn agent_resume_decision() {
        let none = HashSet::new();
        let idle = |_: &str| false;
        let rec = s("claude", "id", "abc-123");
        assert!(matches!(
            decide(&ask("claude", Some(&rec), &none, &idle)),
            Plan::Resume { .. }
        ));
        // Nothing recorded, --fresh: quietly fresh.
        assert_eq!(
            decide(&ask("claude", None, &none, &idle)),
            Plan::Fresh(None)
        );
        let mut q = ask("claude", Some(&rec), &none, &idle);
        q.fresh = true;
        assert_eq!(decide(&q), Plan::Fresh(None));
        // Root, a near-full context, another root, another harness.
        let mut q = ask("claude", Some(&rec), &none, &idle);
        q.as_root = true;
        assert!(matches!(decide(&q), Plan::Fresh(Some(w)) if w.contains("root")));
        let mut q = ask("claude", Some(&rec), &none, &idle);
        q.too_full = Some(85);
        assert!(matches!(decide(&q), Plan::Fresh(Some(w)) if w.contains("85%")));
        let other = AgentSession {
            root: "/elsewhere".into(),
            ..rec.clone()
        };
        assert!(matches!(
            decide(&ask("claude", Some(&other), &none, &idle)),
            Plan::Fresh(Some(w)) if w.contains("another project")
        ));
        assert!(matches!(
            decide(&ask("pi", Some(&rec), &none, &idle)),
            Plan::Fresh(Some(_))
        ));
        // A gone pi session file.
        let gone = s("pi", "path", "/nonexistent/x.jsonl");
        assert!(matches!(
            decide(&ask("pi", Some(&gone), &none, &idle)),
            Plan::Fresh(Some(w)) if w.contains("gone")
        ));
    }

    #[test]
    fn agent_resume_never_twice() {
        let rec = s("codex", "id", "019a-77");
        let idle = |_: &str| false;
        let none = HashSet::new();
        let Plan::Resume { key, .. } = decide(&ask("codex", Some(&rec), &none, &idle)) else {
            panic!("resumes");
        };
        let taken: HashSet<String> = [key].into();
        assert!(matches!(
            decide(&ask("codex", Some(&rec), &taken, &idle)),
            Plan::Fresh(Some(w)) if w.contains("same session")
        ));
        let busy = |v: &str| v == "019a-77";
        assert!(matches!(
            decide(&ask("codex", Some(&rec), &none, &busy)),
            Plan::Fresh(Some(w)) if w.contains("already runs")
        ));
    }

    #[test]
    fn agent_resume_failure_is_seen() {
        assert!(resume_failed(
            "Error: No conversation found with session ID: x"
        ));
        assert!(resume_failed("session not found: ses_1"));
        assert!(!resume_failed("$ claude --resume abc\n> ready"));
        assert!(resume_failed("Error: No saved session found with ID 019a"));
        assert!(resume_failed("Error: session file not found: /x/s.jsonl"));
        assert_eq!(
            resume_failures(
                "No conversation found with session ID: a\n$ claude --resume a\n\
                 No conversation found with session ID: a"
            ),
            2
        );
    }
}

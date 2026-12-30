//! The daemon's scope (`tunnel up --session S` / `--project P`): which
//! candi sessions a tunnel exposes. Applied to every candi request (the
//! candi stream and `jonggrang runtime|candi …` exec requests), the term
//! stream and the operator stream's flags. Both flags: a session must pass
//! both (intersection). Pure parsing and decisions here; the daemon runs
//! the commands.
//!
//! Not covered: a `full` device's shell and ssh stream (any command).

use std::path::PathBuf;

use serde::Serialize;
use serde_json::Value;

/// candi's default session name.
pub const DEFAULT_SESSION: &str = "default";

/// Variables that would point a host-side candi at another session than
/// the one its arguments name; removed from children under a scope.
pub const SESSION_ENV: &[&str] = &["CANDI_SESSION", "CANDI_SOCKET_PATH"];

/// What the tunnel exposes. Empty: everything (no scope).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Scope {
    /// Sessions (`--session`); empty: any session.
    pub sessions: Vec<String>,
    /// Project roots (`--project`, canonical); empty: any project.
    pub projects: Vec<PathBuf>,
}

/// What to do with one `jonggrang runtime <args>` request under a scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimePlan {
    /// Run the args as given; they act on `session` (checked by
    /// [`Scope::check_session`]). `None`: no session (help).
    Run(Option<String>),
    /// `session list`: the host lists with `--json` and shows only the
    /// sessions in scope (as JSON when `json`).
    List { json: bool },
}

/// Commands that act on one session (`--session`, else `default`).
const SESSION_COMMANDS: &[&str] = &[
    "remote-client-bridge",
    "server",
    "client",
    "status",
    "pane",
    "workspace",
    "worktree",
];

impl Scope {
    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty() && self.projects.is_empty()
    }

    /// One line for `tunnel status` and the start banner.
    pub fn describe(&self) -> String {
        if self.is_empty() {
            return "every session".into();
        }
        let mut parts = Vec::new();
        if !self.sessions.is_empty() {
            parts.push(format!("sessions {}", self.sessions.join(", ")));
        }
        if !self.projects.is_empty() {
            let p: Vec<String> = self
                .projects
                .iter()
                .map(|p| p.display().to_string())
                .collect();
            parts.push(format!("projects {}", p.join(", ")));
        }
        parts.join("; ")
    }

    /// May session `name` be listed, attached or acted on? `projects`: the
    /// output of `jonggrang projects --json` (only read with `--project`).
    pub fn check_session(&self, name: &str, projects: Option<&Value>) -> Result<(), String> {
        if !self.sessions.is_empty() && !self.sessions.iter().any(|s| s == name) {
            return Err(format!("session {name} is not shared by this tunnel"));
        }
        if self.projects.is_empty() {
            return Ok(());
        }
        let spaces = spaces_in(projects, name);
        let others: Vec<&String> = spaces
            .iter()
            .filter(|p| {
                !self
                    .projects
                    .iter()
                    .any(|a| a == &PathBuf::from(p.as_str()))
            })
            .collect();
        if !others.is_empty() {
            return Err(format!(
                "session {name} also holds project(s) this tunnel does not share ({}); \
                 share the session with `tunnel up --session {name}` or move the shared \
                 project to a session of its own (`jonggrang session move`)",
                others
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        if spaces.is_empty() {
            return Err(format!(
                "session {name} holds no project this tunnel shares"
            ));
        }
        Ok(())
    }

    /// The session operator streams start in: `default` when it is in
    /// scope, else the first allowed (`None`: no session scope).
    pub fn operator_session(&self) -> Option<&str> {
        if self.sessions.is_empty() {
            return None;
        }
        Some(
            self.sessions
                .iter()
                .find(|s| *s == DEFAULT_SESSION)
                .unwrap_or(&self.sessions[0]),
        )
    }

    /// Filters `session list --json` output to the sessions in scope.
    pub fn filter_list(&self, list: &mut Value, projects: Option<&Value>) {
        if let Some(a) = list.get_mut("sessions").and_then(Value::as_array_mut) {
            a.retain(|s| {
                s.get("name")
                    .and_then(Value::as_str)
                    .is_some_and(|n| self.check_session(n, projects).is_ok())
            });
        }
    }
}

/// The running projects whose space is in `session`.
fn spaces_in(projects: Option<&Value>, session: &str) -> Vec<String> {
    projects
        .and_then(|v| v.get("projects"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter(|p| p.get("running").and_then(Value::as_bool) == Some(true))
                .filter(|p| p.get("session").and_then(Value::as_str) == Some(session))
                .filter_map(|p| p.get("path").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Text for a filtered session list (no `--json`): name and status.
pub fn list_text(list: &Value) -> String {
    let mut s = format!("{:<20} status\n", "name");
    for x in list
        .get("sessions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = x.get("name").and_then(Value::as_str).unwrap_or("");
        let up = x.get("running").and_then(Value::as_bool) == Some(true);
        s.push_str(&format!(
            "{name:<20} {}\n",
            if up { "running" } else { "stopped" }
        ));
    }
    s
}

/// Reads a candi request (`jonggrang runtime <args>`) under a scope.
/// Anything this cannot pin to one session is refused.
pub fn plan_runtime(args: &[String]) -> Result<RuntimePlan, String> {
    let mut session: Option<String> = None;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let value = if a == "--session" {
            i += 1;
            Some(
                args.get(i)
                    .ok_or("missing value for --session")?
                    .to_string(),
            )
        } else {
            a.strip_prefix("--session=").map(str::to_string)
        };
        i += 1;
        if let Some(v) = value {
            if session.as_ref().is_some_and(|s| *s != v) {
                return Err("more than one --session: refused under this tunnel's scope".into());
            }
            session = Some(v);
            continue;
        }
        if a == "--" {
            return Err("`--` in a candi request is refused under this tunnel's scope".into());
        }
        let flag = a.split('=').next().unwrap_or(a);
        if matches!(flag, "--machine" | "--remote" | "--remote-keybindings") {
            return Err(format!(
                "{flag} reaches another machine: refused under this tunnel's scope"
            ));
        }
        words.push(a);
    }
    let positional: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !w.starts_with('-'))
        .collect();
    let help = words.iter().any(|w| matches!(*w, "--help" | "-h" | "help"));
    let current = || Some(session.clone().unwrap_or_else(|| DEFAULT_SESSION.into()));
    match positional.first().copied() {
        None if words.iter().any(|w| matches!(*w, "--version" | "-V")) || help => {
            Ok(RuntimePlan::Run(None))
        }
        None => Ok(RuntimePlan::Run(current())),
        Some(c) if SESSION_COMMANDS.contains(&c) => Ok(RuntimePlan::Run(current())),
        Some("session") => match positional.get(1).copied() {
            None | Some("help") => Ok(RuntimePlan::Run(None)),
            Some("list") => Ok(RuntimePlan::List {
                json: words.contains(&"--json"),
            }),
            Some(sub @ ("attach" | "stop" | "delete")) => match &positional[2..] {
                [name] => Ok(RuntimePlan::Run(Some(name.to_string()))),
                [] if help => Ok(RuntimePlan::Run(None)),
                _ => Err(format!("session {sub} takes one session name")),
            },
            Some(other) => Err(format!(
                "`session {other}` is refused under this tunnel's scope"
            )),
        },
        Some(c) => Err(format!(
            "`{c}` is not tied to one session: refused under this tunnel's scope"
        )),
    }
}

/// The session `jonggrang mcp-forward <sub> --session S …` names.
pub fn mcp_forward_session(args: &[String]) -> Result<String, String> {
    let mut found = None;
    let mut i = 0;
    while i < args.len() {
        let v = if args[i] == "--session" {
            i += 1;
            args.get(i).cloned()
        } else {
            args[i].strip_prefix("--session=").map(str::to_string)
        };
        i += 1;
        if let Some(v) = v {
            if found.as_ref().is_some_and(|f| *f != v) {
                return Err("more than one --session".into());
            }
            found = Some(v);
        }
    }
    found.ok_or_else(|| "mcp-forward without --session is refused under this tunnel's scope".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn runtime_args_pin_one_session() {
        let run = |s: &str| Ok(RuntimePlan::Run(Some(s.into())));
        let table: &[(&[&str], Result<RuntimePlan, String>)] = &[
            (&["--session", "a", "remote-client-bridge"], run("a")),
            (&["--session=a", "status", "client", "--json"], run("a")),
            (&["status", "client", "--json"], run("default")),
            (&["server", "--session", "b"], run("b")),
            (&[], run("default")),
            (&["session", "attach", "x"], run("x")),
            (&["session", "stop", "x"], run("x")),
            (
                &["session", "list", "--json"],
                Ok(RuntimePlan::List { json: true }),
            ),
            (&["session", "list"], Ok(RuntimePlan::List { json: false })),
            (&["--version"], Ok(RuntimePlan::Run(None))),
            (&["--help"], Ok(RuntimePlan::Run(None))),
        ];
        for (args, want) in table {
            assert_eq!(&plan_runtime(&v(args)), want, "{args:?}");
        }
        for bad in [
            &["--session", "a", "--session", "b", "server"][..],
            &["--session"],
            &["--", "--session", "b"],
            &["--machine", "x", "status"],
            &["--remote=x"],
            &["config", "edit"],
            &["integration", "install", "claude"],
            &["machine", "list"],
            &["session", "attach"],
            &["session", "attach", "a", "b"],
            &["session", "rename", "a"],
            &["frobnicate"],
        ] {
            assert!(plan_runtime(&v(bad)).is_err(), "{bad:?}");
        }
        assert_eq!(
            mcp_forward_session(&v(&["status", "--session", "s"])),
            Ok("s".into())
        );
        assert!(mcp_forward_session(&v(&["status"])).is_err());
        assert!(mcp_forward_session(&v(&["x", "--session", "a", "--session=b"])).is_err());
    }

    fn projects() -> Value {
        json!({"projects": [
            {"path": "/p/a", "session": "mixed", "running": true},
            {"path": "/p/b", "session": "mixed", "running": true},
            {"path": "/p/a2", "session": "solo", "running": true},
            {"path": "/p/b", "session": "solo", "running": false},
        ]})
    }

    #[test]
    fn sessions_and_projects_scope() {
        let s = Scope {
            sessions: v(&["work"]),
            projects: vec![],
        };
        assert!(s.check_session("work", None).is_ok());
        let e = s.check_session("default", None).unwrap_err();
        assert_eq!(e, "session default is not shared by this tunnel");

        let p = Scope {
            sessions: vec![],
            projects: vec!["/p/a".into(), "/p/a2".into()],
        };
        let pj = projects();
        assert!(p.check_session("solo", Some(&pj)).is_ok());
        let e = p.check_session("mixed", Some(&pj)).unwrap_err();
        assert!(e.contains("/p/b") && e.contains("--session mixed"), "{e}");
        assert!(p.check_session("empty", Some(&pj)).is_err());

        // Both: the intersection.
        let both = Scope {
            sessions: v(&["mixed", "solo"]),
            projects: vec!["/p/a2".into()],
        };
        assert!(both.check_session("solo", Some(&pj)).is_ok());
        assert!(both.check_session("mixed", Some(&pj)).is_err());

        let mut list = json!({"sessions": [
            {"name": "solo", "running": true}, {"name": "mixed", "running": true},
            {"name": "default", "running": false}]});
        both.filter_list(&mut list, Some(&pj));
        assert_eq!(list["sessions"].as_array().unwrap().len(), 1);
        assert!(list_text(&list).contains("solo                 running"));
    }

    #[test]
    fn operator_session_prefers_default() {
        let s = |a: &[&str]| Scope {
            sessions: v(a),
            projects: vec![],
        };
        assert_eq!(s(&[]).operator_session(), None);
        assert_eq!(s(&["x", "default"]).operator_session(), Some("default"));
        assert_eq!(s(&["x", "y"]).operator_session(), Some("x"));
    }
}

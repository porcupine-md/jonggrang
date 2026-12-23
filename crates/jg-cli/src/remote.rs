//! `jonggrang attach --remote <ssh-target>` and `jonggrang machine …`:
//! candi's SSH thin client, through the embedded runtime.
//!
//! The local side runs `jonggrang runtime --remote <target> --session S`
//! (candi's own `--remote`). On the remote host candi calls the same
//! binary as `jonggrang runtime …` (candi's `RemoteProgram`: the embedded
//! program's name plus its launch prefix), installed as
//! `~/.local/bin/jonggrang` from this very binary when missing; nothing is
//! downloaded and nothing named `candi` or `herdr` is needed there.
use crate::runtime::{run_candi, session_slug};
use clap::Args;
use std::ffi::OsString;
use std::path::Path;

/// `jonggrang machine <command>`: saved SSH machines (candi `machine`).
#[derive(Args)]
pub struct MachineArgs {
    /// add <ssh-target> [--label L] [--remote-session S] | list [--json] |
    /// rm <profile-id> | status [<label-or-id>] | reconnect | rename |
    /// enable | disable
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, value_name = "COMMAND")]
    pub args: Vec<String>,
}

fn argv0() -> OsString {
    std::env::args_os()
        .next()
        .unwrap_or_else(|| "jonggrang".into())
}

/// The session to attach to on the remote: `--session`, else this
/// project's directory-name slug (the session `jonggrang up` picks for a
/// project of that name, without a collision hash).
pub fn remote_session(root: &Path, session: Option<&str>) -> String {
    match session.filter(|s| !s.is_empty()) {
        Some(s) => s.to_string(),
        None => session_slug(&crate::project::project_name(root)),
    }
}

/// candi argv for attaching to `session` on `target`.
pub fn attach_args(argv0: OsString, target: &str, session: &str) -> anyhow::Result<Vec<OsString>> {
    if target.is_empty() || target.starts_with('-') {
        anyhow::bail!("bad SSH target {target:?}: give user@host or an ssh config host");
    }
    Ok(vec![
        argv0,
        "--remote".into(),
        target.into(),
        "--session".into(),
        session.into(),
    ])
}

/// `jonggrang attach --remote <target> [--session S]`.
pub fn attach(root: &Path, target: &str, session: Option<&str>) -> anyhow::Result<i32> {
    let session = remote_session(root, session);
    eprintln!("attaching to session {session} on {target} (over ssh)");
    Ok(run_candi(attach_args(argv0(), target, &session)?))
}

/// candi argv for `machine <args>`: `rm` is candi's `remove`; the global
/// `--json` goes to the commands that take it.
pub fn machine_args(argv0: OsString, args: &[String], json: bool) -> Vec<OsString> {
    let mut out = vec![argv0, "machine".into()];
    let mut words: Vec<String> = args.to_vec();
    if let Some(first) = words.first_mut() {
        if first == "rm" {
            *first = "remove".to_string();
        }
    }
    let takes_json = matches!(words.first().map(String::as_str), Some("list" | "status"));
    if json && takes_json && !words.iter().any(|w| w == "--json") {
        words.push("--json".to_string());
    }
    out.extend(words.into_iter().map(OsString::from));
    out
}

/// `jonggrang machine …`.
pub fn machine(a: MachineArgs, json: bool) -> anyhow::Result<i32> {
    Ok(run_candi(machine_args(argv0(), &a.args, json)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[OsString]) -> Vec<&str> {
        v.iter().map(|s| s.to_str().unwrap()).collect()
    }

    #[test]
    fn remote_attach_argv() {
        let a = attach_args("jonggrang".into(), "me@box", "my-proj").unwrap();
        assert_eq!(strs(&a), ["jonggrang", "--remote", "me@box", "--session", "my-proj"]);
        assert!(attach_args("jonggrang".into(), "-oProxyCommand=x", "s").is_err());
        assert!(attach_args("jonggrang".into(), "", "s").is_err());
    }

    #[test]
    fn remote_session_defaults_to_the_project_slug() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("My Proj");
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(remote_session(&root, None), "my-proj");
        assert_eq!(remote_session(&root, Some("other")), "other");
        assert_eq!(remote_session(&root, Some("")), "my-proj");
    }

    #[test]
    fn remote_machine_argv() {
        let v = |a: &[&str], json| {
            let args: Vec<String> = a.iter().map(|s| s.to_string()).collect();
            machine_args("jonggrang".into(), &args, json)
                .iter()
                .map(|s| s.to_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            v(&["add", "me@box", "--label", "box"], false),
            ["jonggrang", "machine", "add", "me@box", "--label", "box"]
        );
        assert_eq!(v(&["rm", "abc"], false), ["jonggrang", "machine", "remove", "abc"]);
        assert_eq!(v(&["list"], true), ["jonggrang", "machine", "list", "--json"]);
        assert_eq!(v(&["list", "--json"], true), ["jonggrang", "machine", "list", "--json"]);
        assert_eq!(v(&["add", "h"], true), ["jonggrang", "machine", "add", "h"]);
        assert_eq!(v(&[], false), ["jonggrang", "machine"]);
    }
}

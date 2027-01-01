//! `jonggrang attach --remote <ssh-target>` and `jonggrang machine …`:
//! candi's SSH thin client, through the embedded runtime.
//!
//! The local side runs `jonggrang runtime --remote <target> --session S`
//! (candi's own `--remote`). On the remote host candi calls the same
//! binary as `jonggrang runtime …` (candi's `RemoteProgram`: the embedded
//! program's name plus its launch prefix), installed as
//! `~/.local/bin/jonggrang` from this very binary when missing; nothing is
//! downloaded and nothing named `candi` or `herdr` is needed there.
pub mod install;
pub mod localmcp;
pub mod picker;

use crate::runtime::{run_candi, session_slug};
use clap::Args;
use picker::{Choice, Picker};
use std::ffi::OsString;
use std::path::Path;

/// `jonggrang machine <command>`: saved SSH machines (candi `machine`).
#[derive(Args)]
pub struct MachineArgs {
    /// add <ssh-target> [--label L] [--remote-session S] | list | rm <profile-id> |
    /// status [<label-or-id>] | reconnect | rename | enable | disable (each takes
    /// --json) | install <ssh-target> [--version X] (install or update
    /// jonggrang there: `machine install --help`) | mcp … (local MCP
    /// servers: `machine mcp --help`)
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        value_name = "COMMAND"
    )]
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

/// candi reads these in the attach's client (see candi's
/// `FORWARD_AGENT_ENV_VAR` and `CLIPBOARD_POLICY_ENV_VAR`).
const FORWARD_AGENT_VAR: &str = "CANDI_REMOTE_FORWARD_AGENT";
const CLIPBOARD_POLICY_VAR: &str = "CANDI_CLIPBOARD_POLICY";

/// The variables for `attach --forward-agent` / `--clipboard P`.
pub fn attach_vars(forward_agent: bool, clipboard: Option<&str>) -> Vec<(&'static str, String)> {
    let mut vars = Vec::new();
    if forward_agent {
        vars.push((FORWARD_AGENT_VAR, "1".to_string()));
    }
    if let Some(policy) = clipboard {
        vars.push((CLIPBOARD_POLICY_VAR, policy.to_string()));
    }
    vars
}

/// Hand the attach flags to the embedded candi through its process
/// variables. Called once, before candi starts any thread.
pub fn set_attach_vars(forward_agent: bool, clipboard: Option<&str>) {
    for (key, value) in attach_vars(forward_agent, clipboard) {
        std::env::set_var(key, value);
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

/// The session to attach to on `target`: `--session` or off a terminal,
/// [`remote_session`]; else the picker over the host's sessions, listed by
/// `list(target)` (`jonggrang runtime session list --json` there). A list
/// that fails (an old remote binary, none installed yet) falls back to
/// [`remote_session`] with a one-line note. `None`: the user quit.
pub fn pick_remote_session(
    root: &Path,
    target: &str,
    session: Option<&str>,
    tty: bool,
    list: impl FnOnce(&str) -> anyhow::Result<String>,
    run: impl FnOnce(Picker) -> anyhow::Result<Option<String>>,
) -> anyhow::Result<Option<String>> {
    let default = remote_session(root, session);
    let explicit = session.is_some_and(|s| !s.is_empty());
    if explicit || !tty {
        return Ok(Some(default));
    }
    let sessions = match list(target).and_then(|j| picker::parse_remote_sessions(&j)) {
        Ok(v) => v,
        Err(e) => {
            let e = format!("{e:#}");
            let e = e.lines().next().unwrap_or_default();
            eprintln!("could not list the sessions on {target} ({e}); attaching to {default}");
            return Ok(Some(default));
        }
    };
    let host = target.to_string();
    Ok(
        match picker::decide(sessions, Some(default.clone()), false, true, |mut p| {
            p.counts = false;
            p.host = Some(host);
            run(p)
        })? {
            Choice::Default => Some(default),
            Choice::Session(s) => Some(s),
            Choice::Quit => None,
        },
    )
}

/// How `attach --remote` reaches the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Ssh,
    /// jonggrang's tunnel (docs/tunnel.md), through `tunnel ssh-shim`.
    Iroh,
}

/// `--transport` if given, else iroh for a machine `tunnel join` saved
/// (`saved`: its names, host ids and tickets), else ssh.
pub fn pick_transport(flag: Option<&str>, target: &str, saved: &[String]) -> Transport {
    match flag {
        Some("iroh") => Transport::Iroh,
        Some(_) => Transport::Ssh,
        None if saved.iter().any(|s| s == target) => Transport::Iroh,
        None => Transport::Ssh,
    }
}

/// The names, host ids and tickets of the saved tunnel machines.
fn saved_tunnel_machines() -> Vec<String> {
    let Ok(dir) = jg_tunnel::store::TunnelDir::default_dir() else {
        return Vec::new();
    };
    jg_tunnel::store::Machines::load(&dir.machines())
        .map(|ms| {
            ms.machines
                .into_iter()
                .flat_map(|m| [m.name, m.id, m.ticket])
                .collect()
        })
        .unwrap_or_default()
}

/// The ssh-compatible program candi runs for an iroh attach.
pub fn shim_program() -> Vec<String> {
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "jonggrang".into());
    vec![exe, "tunnel".into(), "ssh-shim".into()]
}

/// A word for an ssh `ProxyCommand` (run by `sh -c`): quoted when needed.
fn sh_word(w: &str) -> String {
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:@,".contains(c))
    {
        w.to_string()
    } else {
        format!("'{}'", w.replace('\'', r"'\''"))
    }
}

/// The `ProxyCommand` that reaches the tunnel machine `target`'s sshd.
pub fn tunnel_proxy_command(exe: &str, target: &str) -> String {
    format!("{} tunnel connect {} --ssh", sh_word(exe), sh_word(target))
}

/// Does `ssh -G <host>` output already route the host through the tunnel
/// (a `proxycommand … tunnel connect … --ssh`, from `tunnel join
/// --ssh-config`)?
pub fn ssh_config_routes_tunnel(ssh_g: &str) -> bool {
    ssh_g.lines().any(|l| {
        let l = l.trim();
        l.to_ascii_lowercase().starts_with("proxycommand ")
            && l.contains("tunnel connect")
            && l.contains("--ssh")
    })
}

/// How `--transport ssh` reaches a tunnel machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshViaTunnel {
    /// The user's ssh config routes it already: candi's normal ssh attach.
    Config,
    /// Run `ssh -o ProxyCommand=…` as candi's remote program.
    Program(Vec<String>),
}

/// For `--transport ssh` to a saved tunnel machine: ssh through the
/// tunnel's ssh stream (`tunnel connect --ssh`), from the user's ssh config
/// when it has the block, else with `-o ProxyCommand` on the command line.
pub fn ssh_via_tunnel(exe: &str, target: &str, ssh_g: Option<&str>) -> SshViaTunnel {
    if ssh_g.is_some_and(ssh_config_routes_tunnel) {
        return SshViaTunnel::Config;
    }
    SshViaTunnel::Program(vec![
        "ssh".into(),
        "-o".into(),
        format!("ProxyCommand={}", tunnel_proxy_command(exe, target)),
    ])
}

/// `ssh -G <target>` output, `None` when ssh cannot run.
fn ssh_g(target: &str) -> Option<String> {
    let out = std::process::Command::new("ssh")
        .arg("-G")
        .arg(target)
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `jonggrang attach --remote <target> [--session S] [--transport T]`.
pub fn attach(
    root: &Path,
    target: &str,
    session: Option<&str>,
    transport: Option<&str>,
) -> anyhow::Result<i32> {
    // Refuse a bad target before any ssh runs.
    attach_args(argv0(), target, "x")?;
    let saved = saved_tunnel_machines();
    let transport = pick_transport(transport, target, &saved);
    let mut over = match transport {
        Transport::Ssh => "ssh",
        Transport::Iroh => "the tunnel",
    };
    // ssh through the tunnel's ssh stream: plain candi attach when the ssh
    // config routes the host, else ssh with -o ProxyCommand as the program.
    let mut ssh_program = false;
    if transport == Transport::Ssh && saved.iter().any(|s| s == target) {
        let exe = shim_program().swap_remove(0);
        over = "ssh through the tunnel";
        if let SshViaTunnel::Program(p) = ssh_via_tunnel(&exe, target, ssh_g(target).as_deref()) {
            candi::set_remote_tunnel_program(p);
            ssh_program = true;
        }
    }
    if transport == Transport::Iroh {
        candi::set_remote_tunnel_program(shim_program());
    }
    let list = |t: &str| -> anyhow::Result<String> {
        // The remote runs this binary as `jonggrang runtime …`.
        candi::set_launch_prefix(vec![crate::runtime::RUNTIME.to_string()]);
        Ok(candi::remote_session_list_json(t)?)
    };
    let Some(session) =
        pick_remote_session(root, target, session, picker::is_tty(), list, picker::run)?
    else {
        return Ok(0);
    };
    eprintln!("attaching to session {session} on {target} (over {over})");
    let argv = attach_args(argv0(), target, &session)?;
    // Local MCP servers (docs/local-mcp.md): only with a non-empty local
    // registry; dropped (unregister, close) when candi returns, or undone
    // by candi's termination hook before an attach ended by SIGINT,
    // SIGTERM or SIGHUP exits (process::exit skips the drop).
    candi::set_remote_termination_hook(localmcp::cleanup);
    // Over ssh: the attach's own ssh master and -R forwards. Over the
    // tunnel: an iroh link (exec + fwd streams). ssh as candi's program
    // (ProxyCommand) skips candi's managed ssh setup, which -R needs.
    let forwarding = match transport {
        Transport::Ssh if !ssh_program => {
            localmcp::start(target, &session, localmcp::Transport::Ssh)
        }
        Transport::Iroh => localmcp::start(target, &session, localmcp::Transport::Tunnel),
        Transport::Ssh => None,
    };
    // The local client shows the confirm prompts of the local bridge.
    candi::set_remote_client_env(
        forwarding
            .as_ref()
            .map(localmcp::Forwarding::client_env)
            .unwrap_or_default(),
    );
    let code = run_candi(argv);
    drop(forwarding);
    Ok(code)
}

/// candi argv for `machine <args>`: `rm` is candi's `remove`; the global
/// `--json` goes to every machine subcommand (candi prints `{"error": …}`
/// for a bad one).
pub fn machine_args(argv0: OsString, args: &[String], json: bool) -> Vec<OsString> {
    let mut out = vec![argv0, "machine".into()];
    let mut words: Vec<String> = args.to_vec();
    if let Some(first) = words.first_mut() {
        if first == "rm" {
            *first = "remove".to_string();
        }
    }
    let takes_json = !matches!(
        words.first().map(String::as_str),
        Some("help" | "--help" | "-h")
    );
    if json && takes_json && !words.iter().any(|w| w == "--json") {
        words.push("--json".to_string());
    }
    out.extend(words.into_iter().map(OsString::from));
    out
}

/// `jonggrang machine …`.
/// `machine mcp …` is jonggrang's own local MCP registry
/// ([`crate::localmcp`]), `machine install …` installs jonggrang on a host
/// ([`install`]); the rest goes to candi.
pub fn machine(a: MachineArgs, json: bool) -> anyhow::Result<i32> {
    match a.args.first().map(String::as_str) {
        Some("mcp") => return crate::localmcp::run_args(&a.args[1..], json),
        Some("install") => return install::run_args(&a.args[1..], json),
        _ => {}
    }
    Ok(run_candi(machine_args(argv0(), &a.args, json)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strs(v: &[OsString]) -> Vec<&str> {
        v.iter().map(|s| s.to_str().unwrap()).collect()
    }

    #[test]
    fn attach_flags_become_candi_vars() {
        assert!(attach_vars(false, None).is_empty());
        assert_eq!(
            attach_vars(true, Some("off")),
            [
                ("CANDI_REMOTE_FORWARD_AGENT", "1".to_string()),
                ("CANDI_CLIPBOARD_POLICY", "off".to_string()),
            ]
        );
    }

    #[test]
    fn remote_transport_choice() {
        let saved = vec!["box".to_string(), "abc123".to_string()];
        assert_eq!(pick_transport(None, "box", &saved), Transport::Iroh);
        assert_eq!(pick_transport(None, "abc123", &saved), Transport::Iroh);
        assert_eq!(pick_transport(None, "me@host", &saved), Transport::Ssh);
        assert_eq!(pick_transport(Some("ssh"), "box", &saved), Transport::Ssh);
        assert_eq!(
            pick_transport(Some("iroh"), "me@host", &saved),
            Transport::Iroh
        );
        let p = shim_program();
        assert_eq!(&p[1..], ["tunnel", "ssh-shim"]);
    }

    #[test]
    fn remote_ssh_through_the_tunnel() {
        assert_eq!(
            tunnel_proxy_command("/usr/bin/jonggrang", "box"),
            "/usr/bin/jonggrang tunnel connect box --ssh"
        );
        assert_eq!(
            tunnel_proxy_command("/opt/my bin/jonggrang", "it's"),
            r"'/opt/my bin/jonggrang' tunnel connect 'it'\''s' --ssh"
        );
        let routed = "user me\nhostname box\nproxycommand jonggrang tunnel connect box --ssh\n";
        assert!(ssh_config_routes_tunnel(routed));
        assert!(!ssh_config_routes_tunnel("user me\nhostname box\n"));
        assert_eq!(
            ssh_via_tunnel("/j", "box", Some(routed)),
            SshViaTunnel::Config
        );
        assert_eq!(
            ssh_via_tunnel("/j", "box", None),
            SshViaTunnel::Program(vec![
                "ssh".into(),
                "-o".into(),
                "ProxyCommand=/j tunnel connect box --ssh".into()
            ])
        );
    }

    #[test]
    fn remote_attach_argv() {
        let a = attach_args("jonggrang".into(), "me@box", "my-proj").unwrap();
        assert_eq!(
            strs(&a),
            ["jonggrang", "--remote", "me@box", "--session", "my-proj"]
        );
        assert!(attach_args("jonggrang".into(), "-oProxyCommand=x", "s").is_err());
        assert!(attach_args("jonggrang".into(), "", "s").is_err());
    }

    fn proj() -> (tempfile::TempDir, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("my-proj");
        std::fs::create_dir_all(&root).unwrap();
        (d, root)
    }

    fn no_list(_: &str) -> anyhow::Result<String> {
        panic!("must not list remote sessions")
    }

    fn no_picker(_: Picker) -> anyhow::Result<Option<String>> {
        panic!("must not show the picker")
    }

    const LIST: &str = r#"{"sessions":[{"name":"default","running":false},
        {"name":"my-proj","running":true},{"name":"other","running":true}]}"#;

    #[test]
    fn remote_picker_lists_the_host_sessions() {
        let (_d, root) = proj();
        let mut asked = String::new();
        let got = pick_remote_session(
            &root,
            "me@box",
            None,
            true,
            |t| {
                asked = t.to_string();
                Ok(LIST.to_string())
            },
            |p| {
                assert_eq!(p.host.as_deref(), Some("me@box"));
                assert!(!p.counts);
                assert_eq!(
                    p.rows[p.cursor].name, "my-proj",
                    "project session preselected"
                );
                assert_eq!(p.rows.len(), 3);
                Ok(Some("other".into()))
            },
        )
        .unwrap();
        assert_eq!(asked, "me@box");
        assert_eq!(got.as_deref(), Some("other"));
        let quit = pick_remote_session(&root, "h", None, true, |_| Ok(LIST.into()), |_| Ok(None));
        assert_eq!(quit.unwrap(), None);
    }

    #[test]
    fn remote_picker_skipped_by_session_flag_and_non_tty() {
        let (_d, root) = proj();
        let s = pick_remote_session(&root, "h", Some("x"), true, no_list, no_picker).unwrap();
        assert_eq!(s.as_deref(), Some("x"));
        let s = pick_remote_session(&root, "h", None, false, no_list, no_picker).unwrap();
        assert_eq!(s.as_deref(), Some("my-proj"));
    }

    #[test]
    fn remote_picker_falls_back_when_listing_fails() {
        let (_d, root) = proj();
        let failing = |_: &str| -> anyhow::Result<String> {
            anyhow::bail!("remote session query failed: unknown subcommand")
        };
        let s = pick_remote_session(&root, "h", None, true, failing, no_picker).unwrap();
        assert_eq!(s.as_deref(), Some("my-proj"));
        let garbage = |_: &str| Ok("usage: candi …".to_string());
        let s = pick_remote_session(&root, "h", None, true, garbage, no_picker).unwrap();
        assert_eq!(s.as_deref(), Some("my-proj"));
        // One session on the host: attach to it directly.
        let one = |_: &str| Ok(r#"{"sessions":[{"name":"solo","running":true}]}"#.to_string());
        let s = pick_remote_session(&root, "h", None, true, one, no_picker).unwrap();
        assert_eq!(s.as_deref(), Some("solo"));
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
        assert_eq!(
            v(&["rm", "abc"], false),
            ["jonggrang", "machine", "remove", "abc"]
        );
        assert_eq!(
            v(&["list"], true),
            ["jonggrang", "machine", "list", "--json"]
        );
        assert_eq!(
            v(&["list", "--json"], true),
            ["jonggrang", "machine", "list", "--json"]
        );
        assert_eq!(
            v(&["add", "h"], true),
            ["jonggrang", "machine", "add", "h", "--json"]
        );
        for cmd in ["status", "reconnect", "rename", "rm", "enable", "disable"] {
            let out = v(&[cmd, "x"], true);
            assert_eq!(out.last().map(String::as_str), Some("--json"), "{cmd}");
            assert!(
                !v(&[cmd, "x"], false).iter().any(|w| w == "--json"),
                "{cmd}"
            );
        }
        assert_eq!(
            v(&["rm", "x"], true),
            ["jonggrang", "machine", "remove", "x", "--json"]
        );
        assert_eq!(v(&[], true), ["jonggrang", "machine", "--json"]);
        assert_eq!(v(&["--help"], true), ["jonggrang", "machine", "--help"]);
        assert_eq!(v(&[], false), ["jonggrang", "machine"]);
    }
}

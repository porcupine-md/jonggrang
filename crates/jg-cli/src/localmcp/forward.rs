//! Server side of local MCP forwarding: `jonggrang mcp-forward register |
//! unregister` (run over SSH by an attaching user's jonggrang) and the
//! per-session registration the agents' `local-<name>` entries and
//! `jonggrang mcp-proxy` read (docs/local-mcp.md).
//!
//! In [`super::wire::runtime_dir`] (0700):
//! - `sessions/<session>.json` (0600): the session's names, tools
//!   allowlists, socket path and token file path. Never a command, an env
//!   or header value, nor the token itself.
//! - `<random>/` (0700): `token` (0600) and the socket `s` the attach's
//!   `ssh -R` creates.
//!
//! `unregister` (detach) removes the token and socket but keeps the names:
//! agents keep their `local-<name>` proxies, which answer "not connected"
//! until the user attaches again. Agents are restarted only when the names
//! or allowlists change.
use super::wire;
use anyhow::{bail, Context};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// `jonggrang mcp-forward …` (internal: run by `attach --remote`).
#[derive(Subcommand, Debug)]
pub enum ForwardCmd {
    /// Register this session's forwarded local MCP servers. Reads the
    /// connection token (64 hex) on stdin; prints {"socket": path}.
    Register {
        #[arg(long)]
        session: String,
        /// Forwarded server names (comma-separated; none clears them).
        #[arg(long, value_delimiter = ',')]
        names: Vec<String>,
        /// A server's allowed tools, NAME=t1,t2 (repeatable; absent: all).
        #[arg(long = "tools", value_name = "NAME=TOOLS")]
        tools: Vec<String>,
        /// Servers whose calls wait for the user's approval (comma-separated;
        /// display only: the user's own bridge asks).
        #[arg(long, value_delimiter = ',')]
        confirm: Vec<String>,
    },
    /// The user detached: drop the token and socket, keep the names.
    Unregister {
        #[arg(long)]
        session: String,
    },
    /// Show the session's registration (JSON).
    Status {
        #[arg(long)]
        session: String,
    },
}

/// One session's registration (`sessions/<session>.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub session: String,
    pub names: Vec<String>,
    #[serde(default)]
    pub tools: BTreeMap<String, Vec<String>>,
    /// Names whose calls wait for the user's approval. Display only: the
    /// user's own bridge holds and asks (jg-cli `localmcp::confirm`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub confirm: Vec<String>,
    /// The registration's private dir (token and socket); `None` once
    /// unregistered.
    #[serde(default)]
    pub dir: Option<PathBuf>,
    /// Each name's tool list as the user's machine last listed it, cut down
    /// by [`wire::cacheable_tools`] (allowlisted tools; name, description
    /// and inputSchema only). `mcp-proxy` answers `tools/list` from it while
    /// the user is not attached. Kept by unregister.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub listed: BTreeMap<String, Vec<serde_json::Value>>,
}

impl State {
    pub fn socket(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("s"))
    }

    pub fn token_file(&self) -> Option<PathBuf> {
        self.dir.as_ref().map(|d| d.join("token"))
    }

    /// The user is attached: the forward's socket answers a handshake
    /// ([`probe`]). A socket file nobody listens on is removed.
    pub fn connected(&self) -> bool {
        match (self.socket(), self.token()) {
            (Some(s), Some(t)) => probe(&s, &t, PROBE_FOR),
            _ => false,
        }
    }

    pub fn tools_of(&self, name: &str) -> Vec<String> {
        self.tools.get(name).cloned().unwrap_or_default()
    }

    /// The cached tool list of `name` (`None`: never listed).
    pub fn listed_of(&self, name: &str) -> Option<&Vec<serde_json::Value>> {
        self.listed.get(name)
    }

    /// The token, read from its 0600 file.
    pub fn token(&self) -> Option<String> {
        let t = std::fs::read_to_string(self.token_file()?).ok()?;
        let t = t.trim().to_string();
        wire::valid_token(&t).then_some(t)
    }
}

/// How long [`probe`] waits for the bridge's answer.
pub const PROBE_FOR: Duration = Duration::from_secs(2);

/// Whether the user's bridge answers on `socket`: connect and say hello
/// with `token` and a name nobody forwards, which the bridge only refuses
/// (no server starts). Any answer line counts. A refused connect means the
/// ssh connection that made the socket is gone (sshd leaves the file): the
/// file is removed ([`remove_dead_socket`]). An accepted connect with no
/// answer (the ssh master lives on, the attach is gone) is just `false`.
pub fn probe(socket: &Path, token: &str, timeout: Duration) -> bool {
    let mut s = match UnixStream::connect(socket) {
        Ok(s) => s,
        Err(e) => {
            if e.kind() == std::io::ErrorKind::ConnectionRefused {
                remove_dead_socket(socket);
            }
            return false;
        }
    };
    if s.set_read_timeout(Some(timeout)).is_err()
        || s.set_write_timeout(Some(timeout)).is_err()
        || s.write_all(wire::hello_as(token, "", &wire::Caller::default()).as_bytes())
            .is_err()
    {
        return false;
    }
    let mut r = BufReader::new(s);
    wire::read_line_max(&mut r, wire::MAX_HANDSHAKE)
        .is_some_and(|l| serde_json::from_str::<serde_json::Value>(&l).is_ok())
}

/// Remove `socket` if it is a socket file: one that refused a connect,
/// left behind by an ssh connection that died.
pub fn remove_dead_socket(socket: &Path) {
    use std::os::unix::fs::FileTypeExt;
    if std::fs::symlink_metadata(socket).is_ok_and(|m| m.file_type().is_socket()) {
        let _ = std::fs::remove_file(socket);
    }
}

/// A candi session name usable as a file name.
pub fn check_session(s: &str) -> anyhow::Result<()> {
    if s.is_empty()
        || s.len() > 64
        || s.starts_with('.')
        || !s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!("bad session name {s:?}");
    }
    Ok(())
}

/// Most bytes of the tool-list line read on `register`'s stdin.
const MAX_LISTED_LINE: usize = 4 << 20;

/// The registration file of `session`: `mcp-proxy` watches its mtime.
pub fn state_path(base: &Path, session: &str) -> PathBuf {
    base.join("sessions").join(format!("{session}.json"))
}

/// The session's registration, if any.
pub fn load(base: &Path, session: &str) -> Option<State> {
    check_session(session).ok()?;
    let text = std::fs::read_to_string(state_path(base, session)).ok()?;
    serde_json::from_str(&text).ok()
}

fn save(base: &Path, st: &State) -> anyhow::Result<()> {
    let dir = base.join("sessions");
    wire::private_dir(base)?;
    wire::private_dir(&dir)?;
    wire::write_private(
        &state_path(base, &st.session),
        serde_json::to_string_pretty(st)?.as_bytes(),
    )
    .with_context(|| format!("write {}", state_path(base, &st.session).display()))
}

/// Remove a registration's private dir (token and socket), only when it
/// is a direct child of `base`.
fn drop_dir(base: &Path, dir: &Path) {
    if dir.parent() == Some(base) && dir.file_name().is_some_and(|n| n != "sessions") {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// `NAME=t1,t2` pairs.
pub fn parse_tools(items: &[String]) -> anyhow::Result<BTreeMap<String, Vec<String>>> {
    let mut out = BTreeMap::new();
    for i in items {
        let Some((n, t)) = i.split_once('=') else {
            bail!("bad --tools {i:?}: give NAME=t1,t2");
        };
        let tools: Vec<String> = t
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        out.insert(n.trim().to_string(), tools);
    }
    Ok(out)
}

/// What a (re)registration changed for the session's agents.
#[derive(Debug, PartialEq)]
pub struct Change {
    pub state: State,
    /// Names were added or removed: agents need a restart. A new
    /// allowlist or tool list does not restart them: their `mcp-proxy`
    /// sees the registration change and sends `tools/list_changed`.
    pub changed: bool,
}

/// Register `names` for `session` with connection `token`: a fresh private
/// dir with the token file, the state file pointing at it. An earlier
/// registration's dir goes.
// Used by tests (here and in orchestrate.rs); the CLI calls register_with.
#[allow(dead_code)]
pub fn register(
    base: &Path,
    session: &str,
    names: &[String],
    tools: BTreeMap<String, Vec<String>>,
    token: &str,
) -> anyhow::Result<Change> {
    register_with(base, session, names, tools, &[], BTreeMap::new(), token)
}

/// [`register`] with the names whose calls need the user's approval and
/// the tool lists the user's machine sent (`listed`, cut down again here:
/// forwarded names and allowlisted tools only). A name with no list keeps
/// its earlier one, under the new allowlist.
pub fn register_with(
    base: &Path,
    session: &str,
    names: &[String],
    tools: BTreeMap<String, Vec<String>>,
    confirm: &[String],
    listed: BTreeMap<String, Vec<serde_json::Value>>,
    token: &str,
) -> anyhow::Result<Change> {
    check_session(session)?;
    if !wire::valid_token(token) {
        bail!("bad token on stdin: give 64 hex characters");
    }
    let mut names: Vec<String> = names.to_vec();
    names.sort();
    names.dedup();
    for n in &names {
        super::store::check_name(n)?;
    }
    let tools: BTreeMap<String, Vec<String>> = tools
        .into_iter()
        .filter(|(n, t)| names.contains(n) && !t.is_empty())
        .collect();
    let mut confirm: Vec<String> = confirm
        .iter()
        .filter(|n| names.contains(n))
        .cloned()
        .collect();
    confirm.sort();
    confirm.dedup();
    let old = load(base, session);
    let mut listed = listed;
    if let Some(o) = &old {
        for (n, l) in &o.listed {
            listed.entry(n.clone()).or_insert_with(|| l.clone());
        }
    }
    let listed: BTreeMap<String, Vec<serde_json::Value>> = listed
        .into_iter()
        .filter(|(n, _)| names.contains(n))
        .map(|(n, l)| {
            let allowed = tools.get(&n).cloned().unwrap_or_default();
            let l = wire::cacheable_tools(&l, &allowed);
            (n, l)
        })
        .collect();
    if let Some(d) = old.as_ref().and_then(|o| o.dir.clone()) {
        drop_dir(base, &d);
    }
    let dir = if names.is_empty() {
        None
    } else {
        let d = base.join(wire::random_hex(8)?);
        wire::private_dir(&d)?;
        wire::write_private(&d.join("token"), token.as_bytes())?;
        Some(d)
    };
    let state = State {
        session: session.to_string(),
        names,
        tools,
        confirm,
        dir,
        listed,
    };
    save(base, &state)?;
    let changed = old.map_or(!state.names.is_empty(), |o| o.names != state.names);
    Ok(Change { state, changed })
}

/// The user detached: token and socket go, the names stay.
pub fn unregister(base: &Path, session: &str) -> anyhow::Result<Option<State>> {
    check_session(session)?;
    let Some(mut st) = load(base, session) else {
        return Ok(None);
    };
    if let Some(d) = st.dir.take() {
        drop_dir(base, &d);
    }
    save(base, &st)?;
    Ok(Some(st))
}

/// `ledger` meta key: restart agent `id` onto the new local MCP set.
pub const RESTART_PREFIX: &str = "localmcp.restart.";

/// Harnesses that get `local-<name>` entries at launch.
pub fn harness_supported(kind: &str) -> bool {
    matches!(kind, "claude" | "codex")
}

/// Ask the board of every project running in `session` to restart its
/// idle agents onto the new set, and tell its lead.
fn notify_session(st: &State) {
    let Some(file) = crate::projects::global_path() else {
        return;
    };
    for e in crate::projects::list_in(&file) {
        let session = crate::runtime::recorded_session(&e.path)
            .flatten()
            .unwrap_or_else(|| "default".to_string());
        if session != st.session || !crate::project::is_initialised(&e.path) {
            continue;
        }
        if let Ok(p) = crate::project::open(&e.path) {
            let _ = mark_restarts(&p, st);
        }
    }
}

/// [`notify_session`] for one project.
pub fn mark_restarts(p: &crate::project::Project, st: &State) -> anyhow::Result<usize> {
    use jg_proto::{Inbox, Ledger, Role};
    let agents = p.ledger.list_agents()?;
    let mut n = 0;
    for a in agents
        .iter()
        .filter(|a| a.status != "gone" && a.role != Role::Lead && harness_supported(&a.kind))
    {
        p.ledger
            .set_meta(&format!("{RESTART_PREFIX}{}", a.id), "1")?;
        n += 1;
    }
    let names = if st.names.is_empty() {
        "none".to_string()
    } else {
        st.names
            .iter()
            .map(|n| format!("local-{n}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let text = format!(
        "[jonggrang] the local MCP servers an attached user forwards to session {} are now: \
         {names}. {n} agent(s) restart onto them when idle; your own session loads them only \
         after a restart.",
        st.session
    );
    for l in agents
        .iter()
        .filter(|a| a.status != "gone" && a.role == Role::Lead)
    {
        p.inbox.send(crate::engine::JONGGRANG, &l.id, &text)?;
    }
    Ok(n)
}

/// `jonggrang mcp-forward …`.
pub fn run(cmd: ForwardCmd) -> anyhow::Result<i32> {
    let base = wire::runtime_dir().context("no $XDG_RUNTIME_DIR or $HOME")?;
    match cmd {
        ForwardCmd::Register {
            session,
            names,
            tools,
            confirm,
        } => {
            // Line 1: the token. Line 2 (optional, from newer clients):
            // {"<name>": [tool, ...]}, the tool lists to cache.
            let mut stdin = std::io::BufReader::new(std::io::stdin().lock());
            let token = wire::read_line_max(&mut stdin, 1024).unwrap_or_default();
            let listed: BTreeMap<String, Vec<serde_json::Value>> =
                wire::read_line_max(&mut stdin, MAX_LISTED_LINE)
                    .and_then(|l| serde_json::from_str(&l).ok())
                    .unwrap_or_default();
            let names: Vec<String> = names.into_iter().filter(|n| !n.is_empty()).collect();
            let ch = register_with(
                &base,
                &session,
                &names,
                parse_tools(&tools)?,
                &confirm,
                listed,
                token.trim(),
            )?;
            if ch.changed {
                notify_session(&ch.state);
            }
            println!(
                "{}",
                serde_json::json!({"socket": ch.state.socket(), "names": ch.state.names})
            );
        }
        ForwardCmd::Unregister { session } => {
            unregister(&base, &session)?;
        }
        ForwardCmd::Status { session } => {
            let st = load(&base, &session);
            let connected = st.as_ref().is_some_and(State::connected);
            println!(
                "{}",
                serde_json::json!({"registration": st, "connected": connected})
            );
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok() -> String {
        "0f".repeat(32)
    }

    fn mode(p: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn register_writes_only_names_tools_and_a_private_token() {
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let tools = parse_tools(&["gh=echo,list".into(), "other=x".into()]).unwrap();
        let ch = register_with(
            &base,
            "proj",
            &["gh".into(), "docs".into()],
            tools,
            &["gh".into(), "nope".into()],
            BTreeMap::new(),
            &tok(),
        )
        .unwrap();
        assert!(ch.changed);
        assert_eq!(ch.state.confirm, ["gh"], "only forwarded names");
        let st = load(&base, "proj").unwrap();
        assert_eq!(st.names, ["docs", "gh"]);
        assert_eq!(st.tools_of("gh"), ["echo", "list"]);
        assert!(st.tools_of("docs").is_empty());
        assert!(!st.tools.contains_key("other"));
        assert_eq!(st.token().as_deref(), Some(tok().as_str()));
        assert_eq!(mode(&base), 0o700);
        assert_eq!(mode(st.dir.as_ref().unwrap()), 0o700);
        assert_eq!(mode(&st.token_file().unwrap()), 0o600);
        assert_eq!(mode(&state_path(&base, "proj")), 0o600);
        assert!(!st.connected(), "no socket until ssh -R makes one");
        // The token only ever lands in the 0600 token file.
        let state_text = std::fs::read_to_string(state_path(&base, "proj")).unwrap();
        assert!(!state_text.contains(&tok()));
        // Same set again: no restart; the old dir goes.
        let old_dir = st.dir.clone().unwrap();
        let again = register_with(
            &base,
            "proj",
            &["gh".into(), "docs".into()],
            parse_tools(&["gh=echo,list".into()]).unwrap(),
            &["gh".into()],
            BTreeMap::new(),
            &tok(),
        )
        .unwrap();
        assert!(!again.changed);
        assert!(!old_dir.exists());
        // Detach: names kept, token gone.
        let st = unregister(&base, "proj").unwrap().unwrap();
        assert_eq!(st.names, ["docs", "gh"]);
        assert!(st.dir.is_none() && st.token().is_none());
        assert!(!again.state.dir.unwrap().exists());
        // A different set: restart.
        assert!(
            register(&base, "proj", &["gh".into()], BTreeMap::new(), &tok())
                .unwrap()
                .changed
        );
    }

    #[test]
    fn listed_tools_are_cached_allowlisted_and_survive_detach() {
        use serde_json::json;
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let mut listed = BTreeMap::new();
        listed.insert(
            "gh".to_string(),
            vec![
                json!({"name":"echo","description":"e","inputSchema":{"type":"object"},"x":"y"}),
                json!({"name":"env","description":"secret reader"}),
            ],
        );
        listed.insert("other".to_string(), vec![json!({"name":"z"})]);
        let ch = register_with(
            &base,
            "s",
            &["gh".into()],
            parse_tools(&["gh=echo".into()]).unwrap(),
            &[],
            listed,
            &tok(),
        )
        .unwrap();
        let want = vec![json!({"name":"echo","description":"e","inputSchema":{"type":"object"}})];
        assert_eq!(ch.state.listed_of("gh"), Some(&want));
        assert!(!ch.state.listed.contains_key("other"), "not forwarded");
        let text = std::fs::read_to_string(state_path(&base, "s")).unwrap();
        assert!(
            !text.contains("env") && !text.contains("secret reader"),
            "{text}"
        );
        // Detach keeps the list; a re-attach that could not list keeps it
        // too, and an allowlist change alone restarts nobody.
        unregister(&base, "s").unwrap();
        assert_eq!(load(&base, "s").unwrap().listed_of("gh"), Some(&want));
        let again = register_with(
            &base,
            "s",
            &["gh".into()],
            BTreeMap::new(),
            &["gh".into()],
            BTreeMap::new(),
            &tok(),
        )
        .unwrap();
        assert!(!again.changed, "same names: no restart");
        assert_eq!(again.state.listed_of("gh"), Some(&want));
        // A narrower allowlist cuts the kept list too.
        let narrow = register_with(
            &base,
            "s",
            &["gh".into()],
            parse_tools(&["gh=other".into()]).unwrap(),
            &[],
            BTreeMap::new(),
            &tok(),
        )
        .unwrap();
        assert_eq!(narrow.state.listed_of("gh"), Some(&vec![]));
    }

    #[test]
    fn connected_probes_the_socket() {
        use std::os::unix::net::UnixListener;
        let d = tempfile::tempdir().unwrap();
        let base = d.path().join("mcp");
        let st = register(&base, "proj", &["gh".into()], BTreeMap::new(), &tok())
            .unwrap()
            .state;
        let sock = st.socket().unwrap();
        // A socket file nobody listens on (the ssh connection died): not
        // connected, and the file goes.
        drop(UnixListener::bind(&sock).unwrap());
        assert!(sock.exists());
        // A child another test thread forks right then holds a copy of the
        // listener until its exec closes it (CLOEXEC): that connect is
        // accepted, not refused. The next probe sees it dead.
        for _ in 0..3 {
            assert!(!st.connected());
            if !sock.exists() {
                break;
            }
        }
        assert!(!sock.exists(), "dead socket file removed");
        // A listener that never answers (ssh master alive, attach gone).
        let mute = UnixListener::bind(&sock).unwrap();
        assert!(!probe(&sock, &tok(), Duration::from_millis(200)));
        assert!(sock.exists(), "a live listener's file stays");
        drop(mute);
        let _ = std::fs::remove_file(&sock);
        // A bridge-like listener: refuses the probe's name, which counts.
        let l = UnixListener::bind(&sock).unwrap();
        let t = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let line = wire::read_line_max(&mut r, wire::MAX_HANDSHAKE).unwrap();
            let h = wire::check_hello(&line, &"0f".repeat(32), &["gh".to_string()]);
            assert!(matches!(h, wire::Handshake::Refuse(_)), "{h:?}");
            (&s).write_all(wire::reply(&h).unwrap().as_bytes()).unwrap();
        });
        assert!(st.connected());
        t.join().unwrap();
    }

    #[test]
    fn register_refuses_bad_input() {
        let d = tempfile::tempdir().unwrap();
        let b = d.path();
        assert!(register(b, "../x", &[], BTreeMap::new(), &tok()).is_err());
        assert!(register(b, "s", &[], BTreeMap::new(), "short").is_err());
        assert!(register(b, "s", &["Bad Name".into()], BTreeMap::new(), &tok()).is_err());
        assert!(load(b, "s").is_none());
        // No names: a cleared registration, nothing to connect to.
        let ch = register(b, "s", &[], BTreeMap::new(), &tok()).unwrap();
        assert!(!ch.changed && ch.state.dir.is_none());
    }
}

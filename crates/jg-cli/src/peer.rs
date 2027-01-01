//! `jonggrang peer …`: pair this server with another jonggrang server
//! (docs/peers.md). Pairing and the links run in the tunnel daemon
//! (`jg_tunnel::daemon`, reached over its control socket); `peers.json` is
//! `jg_tunnel::peer::PeerStore`. This module is the CLI around them:
//!
//! - `invite [--mode M] [--project P]… [--expires D] [--lite] [--no-qr] [--yes]`
//! - `add <ticket|uri> [--code C] [--name N]`, `add --lite ADDR[:PORT] --host ID …`
//!   (`--grant M` and `--project P` answer "what may it do here" without a prompt)
//! - `list`, `remove <peer>`, `mode <peer> <mode>`,
//!   `scope <peer> [--project P…] [--agents on|off]`, `log`
//!
//! - `offers [--all]`, `accept <peer/id> [--yes]`, `refuse <peer/id> [--reason T]`:
//!   task offers from peers (phase 2, `peer/tasks.rs`)
//!
//! `invite`, `add`, `remove`, `mode` and `scope` change who may reach this
//! machine: they refuse to run for an agent ($JG_AGENT).

use std::io::IsTerminal;
use std::net::{SocketAddr, ToSocketAddrs};

use anyhow::{anyhow, bail, Context, Result};
use clap::Subcommand;
use jg_tunnel::ctl;
use jg_tunnel::mode::Mode;
use jg_tunnel::peer::{
    clean_peer_name, peers_path, valid_project, Peer, PeerMode, PeerStore, PeerUri, RemovedPeer,
};
use jg_tunnel::store::{self, Event, TunnelDir};
use jg_tunnel::Ticket;
use serde_json::{json, Value};

use crate::tunnel::{self, print, short, PAIR_TTL_SECS};

pub mod board;
mod tasks;
#[cfg(all(test, unix))]
mod tests;

#[derive(Subcommand, Debug)]
pub enum PeerCmd {
    /// Invite another server: print a ticket, a one-time code, a
    /// `jonggrang://pair` URI and a QR code, then wait for it.
    Invite {
        /// What the other server may do here: read-only or control.
        #[arg(long, default_value = "read-only", value_name = "MODE")]
        mode: String,
        /// A project (name) here the other server may see; repeat.
        #[arg(long = "project", value_name = "P")]
        projects: Vec<String>,
        /// How long the pairing lasts (e.g. 7d; default: no expiry).
        #[arg(long, value_name = "DURATION")]
        expires: Option<String>,
        /// Pair over the lite transport (the daemon runs with `--lite`).
        #[arg(long)]
        lite: bool,
        /// Do not print the QR code.
        #[arg(long)]
        no_qr: bool,
        /// Approve the request that gives the code without asking (scripts).
        #[arg(long)]
        yes: bool,
        /// The name to be known by on the other server (default: this
        /// server's name); it may still pick another.
        #[arg(long = "as", value_name = "NAME")]
        known_as: Option<String>,
    },
    /// Pair with the server of a ticket or URI from `peer invite`; both
    /// sides approve.
    Add {
        /// The ticket (`jgt1…`) or the `jonggrang://pair?…&peer=1` URI.
        #[arg(required_unless_present = "lite", conflicts_with = "lite")]
        target: Option<String>,
        /// The one-time code (asked when missing and not in the URI).
        #[arg(long, value_name = "C")]
        code: Option<String>,
        /// What to call the other server here (`name@peer`; default: the
        /// name it asks for, made unique).
        #[arg(long, value_name = "N")]
        name: Option<String>,
        /// The name to be known by on the other server (default: this
        /// machine's hostname); it may still pick another.
        #[arg(long = "as", value_name = "NAME")]
        known_as: Option<String>,
        /// Pair over lite with the server at ADDR[:PORT] (port 7394).
        #[arg(long, value_name = "ADDR[:PORT]", requires = "host")]
        lite: Option<String>,
        /// The other server's host id (with --lite; `peer invite --lite` prints it).
        #[arg(long, value_name = "ID")]
        host: Option<String>,
        /// What the other server may do here, without asking: read-only or control.
        #[arg(long, value_name = "MODE")]
        grant: Option<String>,
        /// A project here the other server may see, without asking; repeat.
        #[arg(long = "project", value_name = "P")]
        projects: Vec<String>,
    },
    /// List peers: modes both ways, scope, transport, online, queued.
    List,
    /// Revoke a peer here and close its links.
    Remove {
        /// Name, id or id prefix.
        peer: String,
    },
    /// Rename a peer here (`name@peer`); the peer is not told.
    Rename {
        /// Its name, id or id prefix.
        peer: String,
        /// The new name: 1 to 32 of a-z, 0-9, - and _.
        new: String,
    },
    /// Change what a peer may do here (the peer is told).
    Mode {
        peer: String,
        /// read-only or control.
        mode: String,
    },
    /// Change which projects here a peer sees, and whether it sees our
    /// agents there (the peer is told).
    #[command(group(clap::ArgGroup::new("what").required(true).multiple(true).args(["projects", "agents"])))]
    Scope {
        peer: String,
        /// A project name; repeat. Replaces the scope.
        #[arg(long = "project", value_name = "P")]
        projects: Vec<String>,
        /// Share our agents (name, role, status, current task id) in the
        /// projects of its scope: on or off (default off).
        #[arg(long, value_name = "on|off", value_parser = parse_on_off)]
        agents: Option<bool>,
    },
    /// Peer events: pair, connect, messages, refusals, revokes.
    Log {
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
    },
    /// Task offers from peers to this project (`task_add {board: "@peer"}`
    /// there), with the gate each would run here.
    Offers {
        /// Also show accepted, refused and finished ones.
        #[arg(long)]
        all: bool,
    },
    /// Accept a task offer: it becomes a normal local task (leases, gate,
    /// commit) and its status and result go back to the peer.
    Accept {
        /// `peer/id`, or the bare id when one peer offered it.
        offer: String,
        /// Accept without showing the gate and asking (scripts, the lead).
        #[arg(long)]
        yes: bool,
    },
    /// Refuse a task offer; the peer's proxy task ends with the reason.
    Refuse {
        /// `peer/id`, or the bare id when one peer offered it.
        offer: String,
        #[arg(long, value_name = "TEXT", default_value = "")]
        reason: String,
    },
}

/// Refuses an agent: pairing servers is the user's call.
fn refuse_agent(what: &str) -> Result<()> {
    refuse_agent_with(std::env::var("JG_AGENT").ok().as_deref(), what)
}

fn refuse_agent_with(agent: Option<&str>, what: &str) -> Result<()> {
    match agent.filter(|a| !a.is_empty()) {
        Some(a) => bail!(
            "`jonggrang peer {what}` changes who may reach this machine; agent {a} may not \
             run it (ask the user to run it in their own terminal)"
        ),
        None => Ok(()),
    }
}

pub fn run(cmd: PeerCmd, json: bool) -> Result<i32> {
    let cmd = match tasks::run(cmd, json)? {
        Ok(code) => return Ok(code),
        Err(cmd) => cmd,
    };
    let d = tunnel::dir()?;
    match cmd {
        PeerCmd::Invite {
            mode,
            projects,
            expires,
            lite,
            no_qr,
            yes,
            known_as,
        } => {
            refuse_agent("invite")?;
            let o = InviteOpts {
                known_as: known_as.as_deref().map(clean_peer_name).transpose()?,
                mode: mode.parse()?,
                projects: check_projects(projects)?,
                expires: match expires.as_deref() {
                    Some(e) => store::parse_duration(e)?,
                    None => None,
                },
                lite,
            };
            invite(&d, &o, no_qr, yes, json)
        }
        PeerCmd::Add {
            target,
            code,
            name,
            lite,
            host,
            grant,
            projects,
            known_as,
        } => {
            refuse_agent("add")?;
            let grant: Option<PeerMode> = grant.as_deref().map(str::parse).transpose()?;
            let projects = check_projects(projects)?;
            let mut o = add_opts(target.as_deref(), lite.as_deref(), host.as_deref(), name)?;
            if let Some(n) = known_as {
                o.name_there = clean_peer_name(&n)?;
            }
            o.code = match code.or(o.code_in_uri.take()) {
                Some(c) => c,
                None => ask_code()?,
            };
            let peer = add_with(&d, &o, |offered| decide(offered, grant, &projects))?;
            print(json, &peer, || {
                format!(
                    "paired with {} ({}): it may {} here, we may {} there",
                    peer["name"].as_str().unwrap_or(""),
                    short(peer["id"].as_str().unwrap_or("")),
                    peer["granted"].as_str().unwrap_or(""),
                    peer["received"].as_str().unwrap_or(""),
                )
            });
            Ok(0)
        }
        PeerCmd::List => {
            let rows = rows(&d)?;
            let v = json!(rows);
            print(json, &v, || list_text(&rows));
            Ok(0)
        }
        PeerCmd::Remove { peer } => {
            refuse_agent("remove")?;
            let v = remove(&d, &peer)?;
            print(json, &v, || {
                let told = if v["revoke"] == "pending" {
                    "; the tunnel daemon tells it (retrying until it acks, at most 7 days)"
                } else {
                    ""
                };
                format!(
                    "removed peer {} ({}); its links are closed{told}",
                    v["name"].as_str().unwrap_or(""),
                    short(v["removed"].as_str().unwrap_or(""))
                )
            });
            Ok(0)
        }
        PeerCmd::Rename { peer, new } => {
            refuse_agent("rename")?;
            let v = rename(&d, &peer, &new)?;
            print(json, &v, || {
                format!(
                    "renamed peer {} to {} (messages now go to name@{})",
                    v["was"].as_str().unwrap_or(""),
                    v["name"].as_str().unwrap_or(""),
                    v["name"].as_str().unwrap_or("")
                )
            });
            Ok(0)
        }
        PeerCmd::Mode { peer, mode } => {
            refuse_agent("mode")?;
            let v = set_mode(&d, &peer, mode.parse()?)?;
            print(json, &v, || {
                format!(
                    "{} may now {} here (was {})",
                    v["name"].as_str().unwrap_or(""),
                    v["granted"].as_str().unwrap_or(""),
                    v["was"].as_str().unwrap_or("")
                )
            });
            Ok(0)
        }
        PeerCmd::Scope {
            peer,
            projects,
            agents,
        } => {
            refuse_agent("scope")?;
            let projects = if projects.is_empty() {
                None
            } else {
                Some(check_projects(projects)?)
            };
            let v = set_scope(&d, &peer, projects, agents)?;
            print(json, &v, || {
                format!(
                    "{} now sees: {}; our agents: {}",
                    v["name"].as_str().unwrap_or(""),
                    v["projects"]
                        .as_array()
                        .map(|a| a
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(", "))
                        .unwrap_or_default(),
                    if v["agents"] == true {
                        "shared"
                    } else {
                        "not shared"
                    }
                )
            });
            Ok(0)
        }
        PeerCmd::Log { lines } => {
            let ev = log(&d, lines)?;
            let v = serde_json::to_value(&ev)?;
            print(json, &v, || {
                if ev.is_empty() {
                    return "no peer events yet".into();
                }
                ev.iter()
                    .map(tunnel::log_line)
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            Ok(0)
        }
        PeerCmd::Offers { .. } | PeerCmd::Accept { .. } | PeerCmd::Refuse { .. } => {
            unreachable!("handled by tasks::run")
        }
    }
}

/// `on` / `off` (also true/false, yes/no) for `peer scope --agents`.
fn parse_on_off(s: &str) -> Result<bool, String> {
    match s.trim() {
        "on" | "true" | "yes" => Ok(true),
        "off" | "false" | "no" => Ok(false),
        other => Err(format!("{other:?}: on or off")),
    }
}

fn check_projects(ps: Vec<String>) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    for p in ps.iter().flat_map(|p| p.split(',')).map(str::trim) {
        if p.is_empty() {
            continue;
        }
        if !valid_project(p) {
            bail!("bad project name {p:?}: a project's name, not a path");
        }
        if !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    Ok(out)
}

fn ctl_closed() -> anyhow::Error {
    anyhow!("the tunnel daemon closed the control socket")
}

fn connect(d: &TunnelDir) -> Result<ctl::Client> {
    ctl::Client::connect(&d.ctl_socket()).map_err(|_| {
        anyhow!(
            "peers need the tunnel daemon, and it is not running; start it with \
             `jonggrang tunnel up` (add `--lite` for LAN/VPN peers)"
        )
    })
}

// ---- invite ----------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct InviteOpts {
    /// The name to be known by there (`--as`).
    pub known_as: Option<String>,
    pub mode: PeerMode,
    pub projects: Vec<String>,
    pub expires: Option<u64>,
    pub lite: bool,
}

/// An open invite: the daemon's offer (with `uri`), waiting for the request.
pub struct Invite {
    c: ctl::Client,
    pub offer: Value,
}

impl Invite {
    pub fn open(d: &TunnelDir, o: &InviteOpts) -> Result<Invite> {
        let mut c = connect(d)?;
        c.send(&json!({
            "op": "peer_invite", "mode": o.mode, "projects": o.projects,
            "expires": o.expires, "ttl": PAIR_TTL_SECS, "lite": o.lite,
            "as": o.known_as,
        }))?;
        let mut offer = c.recv()?.ok_or_else(ctl_closed)?;
        if let Some(e) = offer.get("error").and_then(Value::as_str) {
            bail!("{e}");
        }
        let mode = match o.mode {
            PeerMode::ReadOnly => Mode::ReadOnly,
            PeerMode::Control => Mode::Control,
        };
        let name = offer["name"].as_str().unwrap_or_default().to_string();
        let uri = tunnel::pair_uri(&offer, mode, o.lite, &name)?;
        offer["uri"] = json!(format!("{uri}&peer=1"));
        Ok(Invite { c, offer })
    }

    /// Waits for the request, asks `approve` (`(ok, reason)`) and then for
    /// the other side's grant. `{"paired":true,"peer":…}` or
    /// `{"paired":false,"reason":…}`.
    pub fn wait(mut self, approve: impl FnOnce(&Value) -> (bool, String)) -> Result<Value> {
        let msg = self.c.recv()?.ok_or_else(ctl_closed)?;
        if let Some(why) = msg.get("closed").and_then(Value::as_str) {
            return Ok(json!({"paired": false, "reason": why}));
        }
        let req = msg
            .get("request")
            .cloned()
            .ok_or_else(|| anyhow!("unexpected answer from the daemon: {msg}"))?;
        let (ok, reason) = approve(&req);
        self.c.send(&json!({"approve": ok, "reason": reason}))?;
        if !ok {
            return Ok(json!({"paired": false, "reason": reason, "request": req}));
        }
        let msg = self.c.recv()?.ok_or_else(ctl_closed)?;
        if let Some(p) = msg.get("paired") {
            return Ok(json!({"paired": true, "peer": p}));
        }
        let why = msg["closed"]
            .as_str()
            .or(msg["error"].as_str())
            .unwrap_or("the pairing did not finish");
        Ok(json!({"paired": false, "reason": why, "request": req}))
    }
}

fn invite(d: &TunnelDir, o: &InviteOpts, no_qr: bool, yes: bool, json: bool) -> Result<i32> {
    let inv = Invite::open(d, o)?;
    let offer = &inv.offer;
    let code = offer["code"].as_str().unwrap_or_default().to_string();
    let uri = offer["uri"].as_str().unwrap_or_default().to_string();
    let qr = if no_qr || json || !std::io::stdout().is_terminal() {
        String::new()
    } else {
        match tunnel::qr::render(&uri, crate::style::term_width()) {
            Ok(art) => format!("\n{art}"),
            Err(cols) => format!(
                "\n(the terminal is too narrow for the QR code: it needs {cols} columns; \
                 copy the URI instead)"
            ),
        }
    };
    let scope = if o.projects.is_empty() {
        "no projects yet (`peer scope` later)".to_string()
    } else {
        o.projects.join(", ")
    };
    print(json, offer, || {
        let how = if o.lite {
            let addrs: Vec<&str> = offer["lite"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            format!(
                "  host id: {}\n  address: {}\n  uri:     {uri}{qr}\nOn the other server run:\n  \
                 jonggrang peer add --lite {} --host {} --code {code}",
                offer["host_id"].as_str().unwrap_or_default(),
                addrs.join(", "),
                addrs.first().copied().unwrap_or("ADDRESS"),
                offer["host_id"].as_str().unwrap_or_default(),
            )
        } else {
            let ticket = offer["ticket"].as_str().unwrap_or_default();
            format!(
                "  ticket: {ticket}\n  uri:    {uri}{qr}\nOn the other server run:\n  \
                 jonggrang peer add {ticket} --code {code}"
            )
        };
        format!(
            "Inviting a peer server: it may {} here, on {scope} (code valid {} minutes).\n  \
             code:   {code}\n{how}\nWaiting for it…",
            o.mode,
            PAIR_TTL_SECS / 60
        )
    });
    let v = inv.wait(|req| {
        if yes {
            (true, "approved with --yes".into())
        } else {
            ask_yes(&format!(
                "Pair with server \"{}\" ({}) as a peer that may {} here? [y/N] ",
                req["name"].as_str().unwrap_or(""),
                short(req["device"].as_str().unwrap_or("")),
                o.mode
            ))
        }
    })?;
    let ok = v["paired"].as_bool() == Some(true);
    print(json, &v, || {
        if ok {
            let p = &v["peer"];
            format!(
                "paired with {} ({}): it may {} here, we may {} there",
                p["name"].as_str().unwrap_or(""),
                short(p["id"].as_str().unwrap_or("")),
                p["granted"].as_str().unwrap_or(""),
                p["received"].as_str().unwrap_or(""),
            )
        } else {
            format!("not paired: {}", v["reason"].as_str().unwrap_or(""))
        }
    });
    Ok(if ok { 0 } else { 1 })
}

fn ask_yes(prompt: &str) -> (bool, String) {
    use std::io::{BufRead, Write};
    if !std::io::stdin().is_terminal() {
        return (
            false,
            "nobody on this server to approve (run `peer invite` in a terminal, or pass --yes)"
                .into(),
        );
    }
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    match std::io::stdin().lock().read_line(&mut line) {
        Ok(n) if n > 0 => {
            let (ok, _) = tunnel::approve::parse_yes(&line);
            let why = if ok { "approved" } else { "denied" };
            (ok, format!("{why} on the other server's terminal"))
        }
        _ => (false, "nobody answered on the other server".into()),
    }
}

// ---- add -------------------------------------------------------------------

/// Where `peer add` pairs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Iroh { ticket: String },
    Lite { host: String, addrs: Vec<String> },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOpts {
    pub target: Target,
    pub code: String,
    /// A code the URI carried (`--code` wins).
    pub code_in_uri: Option<String>,
    pub name_here: String,
    pub name_there: String,
    /// `lite` pins the lite transport; `None`: iroh, then lite.
    pub transport: Option<String>,
}

/// A name as `name@peer`: lower case, `[a-z0-9_-]`, at most 32.
fn name_from(text: &str) -> String {
    let mut s: String = text
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    s.truncate(32);
    let s = s.trim_matches('-').to_string();
    if s.is_empty() {
        "peer".into()
    } else {
        s
    }
}

/// `ADDR[:PORT]` (port 7394 when missing), resolved.
fn lite_addr(spec: &str) -> Result<SocketAddr> {
    let spec = spec.trim();
    if let Ok(a) = spec.parse::<SocketAddr>() {
        return Ok(a);
    }
    if let Ok(ip) = spec.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return Ok(SocketAddr::new(ip, jg_tunnel::lite::DEFAULT_PORT));
    }
    let with_port = if spec
        .rsplit_once(':')
        .is_some_and(|(_, p)| p.parse::<u16>().is_ok())
    {
        spec.to_string()
    } else {
        format!("{spec}:{}", jg_tunnel::lite::DEFAULT_PORT)
    };
    with_port
        .to_socket_addrs()
        .with_context(|| format!("resolving {spec}"))?
        .next()
        .ok_or_else(|| anyhow!("{spec} has no address"))
}

/// What `peer add`'s arguments mean (the code is filled in later).
pub fn add_opts(
    target: Option<&str>,
    lite: Option<&str>,
    host: Option<&str>,
    name: Option<String>,
) -> Result<AddOpts> {
    let check_host = |h: &str| -> Result<String> {
        h.parse::<jg_tunnel::iroh::EndpointId>()
            .map_err(|e| anyhow!("bad host id {h:?}: {e}"))?;
        Ok(h.to_string())
    };
    let (target, code_in_uri, uri_name, transport) = match (target, lite) {
        (_, Some(addr)) => {
            let host = check_host(host.ok_or_else(|| anyhow!("--lite needs --host ID"))?)?;
            let a = lite_addr(addr)?;
            (
                Target::Lite {
                    host,
                    addrs: vec![a.to_string()],
                },
                None,
                None,
                Some("lite".to_string()),
            )
        }
        (Some(t), None) if t.trim().starts_with("jonggrang://") => {
            use jg_tunnel::pair_uri::PairTarget;
            let u = PeerUri::parse(t).map_err(|e| anyhow!("bad pairing URI: {e}"))?;
            if !u.peer {
                bail!(
                    "that URI pairs a device, not a peer (no peer=1): use \
                     `jonggrang tunnel join`, or ask for a `jonggrang peer invite`"
                );
            }
            let code = Some(u.pair.code.clone()).filter(|c| !c.is_empty());
            match u.pair.target {
                PairTarget::Iroh { ticket, .. } => {
                    Ticket::decode(&ticket)?;
                    (Target::Iroh { ticket }, code, u.pair.name, None)
                }
                PairTarget::Lite { host, addrs, .. } => (
                    Target::Lite {
                        host: check_host(&host)?,
                        addrs,
                    },
                    code,
                    u.pair.name,
                    Some("lite".to_string()),
                ),
            }
        }
        (Some(t), None) => {
            let t = t.trim();
            Ticket::decode(t).context("reading the ticket")?;
            (
                Target::Iroh {
                    ticket: t.to_string(),
                },
                None,
                None,
                None,
            )
        }
        (None, None) => {
            bail!("give the ticket or URI from `peer invite`, or --lite ADDR --host ID")
        }
    };
    // No name: the URI's, else (empty) the one the other server asks
    // for, which the daemon makes unique.
    let name_here = match (name, uri_name) {
        (Some(n), _) => clean_peer_name(&n)?,
        (None, Some(u)) => name_from(&u),
        (None, None) => String::new(),
    };
    Ok(AddOpts {
        target,
        code: String::new(),
        code_in_uri,
        name_here,
        name_there: name_from(&tunnel::hostname()),
        transport,
    })
}

fn ask_code() -> Result<String> {
    use std::io::{BufRead, Write};
    if !std::io::stdin().is_terminal() {
        bail!("give the pairing code with --code (`peer invite` printed it on the other server)");
    }
    eprint!("pairing code (shown by `peer invite` on the other server): ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

/// Pairs through the daemon; `decide` gets what the other server offered
/// (`{host, name, mode, expires}`) and answers what it may do here. The
/// saved peer row.
pub fn add_with(
    d: &TunnelDir,
    o: &AddOpts,
    decide: impl FnOnce(&Value) -> std::result::Result<(PeerMode, Vec<String>), String>,
) -> Result<Value> {
    let mut c = connect(d)?;
    let mut req = json!({
        "op": "peer_add", "code": o.code, "name_here": o.name_here,
        "name_there": o.name_there, "transport": o.transport,
    });
    match &o.target {
        Target::Iroh { ticket } => req["ticket"] = json!(ticket),
        Target::Lite { host, addrs } => {
            req["host"] = json!(host);
            req["lite"] = json!(addrs);
        }
    }
    c.send(&req)?;
    let mut decide = Some(decide);
    loop {
        let msg = c.recv()?.ok_or_else(ctl_closed)?;
        if let Some(e) = msg.get("error").and_then(Value::as_str) {
            bail!("{e}");
        }
        if let Some(p) = msg.get("paired") {
            return Ok(p.clone());
        }
        let Some(offered) = msg.get("offered") else {
            bail!("unexpected answer from the daemon: {msg}");
        };
        let decide = decide
            .take()
            .ok_or_else(|| anyhow!("the daemon asked twice: {msg}"))?;
        let answer = match decide(offered) {
            Ok((granted, projects)) => json!({"granted": granted, "projects": projects}),
            Err(why) => json!({ "deny": why }),
        };
        c.send(&answer)?;
    }
}

/// `peer add`'s answer to "what may it do here": the flags, else a prompt.
fn decide(
    offered: &Value,
    grant: Option<PeerMode>,
    projects: &[String],
) -> std::result::Result<(PeerMode, Vec<String>), String> {
    use std::io::{BufRead, Write};
    let name = offered["name"].as_str().unwrap_or("");
    let id = short(offered["host"].as_str().unwrap_or(""));
    let theirs = offered["mode"].as_str().unwrap_or("");
    let ask = |prompt: &str| -> std::result::Result<String, String> {
        eprint!("{prompt}");
        std::io::stderr().flush().ok();
        let mut line = String::new();
        match std::io::stdin().lock().read_line(&mut line) {
            Ok(n) if n > 0 => Ok(line.trim().to_string()),
            _ => Err("nobody answered on this server".into()),
        }
    };
    let tty = std::io::stdin().is_terminal();
    let granted = match grant {
        Some(g) => g,
        None if !tty => {
            return Err(format!(
                "no terminal to ask what {name} may do here: pass --grant read-only|control \
                 (and --project P)"
            ))
        }
        None => {
            eprintln!("Server \"{name}\" ({id}) accepted; it lets this server {theirs} there.");
            match ask("What may it do here? [r]ead-only, [c]ontrol, [n]o: ")?
                .to_ascii_lowercase()
                .as_str()
            {
                "r" | "read-only" | "ro" => PeerMode::ReadOnly,
                "c" | "control" => PeerMode::Control,
                _ => return Err("declined on the other server".into()),
            }
        }
    };
    let projects = if !projects.is_empty() || grant.is_some() || !tty {
        projects.to_vec()
    } else {
        let line = ask("Projects here it may see (names, comma-separated; empty: none): ")?;
        check_projects(vec![line]).map_err(|e| e.to_string())?
    };
    Ok((granted, projects))
}

// ---- list, remove, mode, scope, log ----------------------------------------

/// One row per peer, with the daemon's view (online, queued) when it runs.
pub fn rows(d: &TunnelDir) -> Result<Vec<Value>> {
    let store = PeerStore::load(&peers_path(d))?;
    let live = if ctl::running(&d.ctl_socket()) {
        ctl::request(&d.ctl_socket(), &json!({"op": "peers"})).ok()
    } else {
        None
    };
    let now = store::now();
    let mut out: Vec<Value> = store
        .peers
        .iter()
        .map(|p| {
            let l = live.as_ref().and_then(|v| {
                v["peers"]
                    .as_array()
                    .and_then(|a| a.iter().find(|r| r["id"] == p.id.as_str()).cloned())
            });
            row(p, l.as_ref(), live.is_some(), now)
        })
        .collect();
    out.extend(
        store
            .pending_revokes()
            .map(|r| removing_row(r, live.is_some())),
    );
    Ok(out)
}

/// A peer removed here whose revoke the daemon is still delivering.
fn removing_row(r: &RemovedPeer, daemon: bool) -> Value {
    json!({
        "name": r.name,
        "id": r.id,
        "granted": null,
        "received": null,
        "projects": [],
        "received_projects": null,
        "agents": false,
        "received_agents": false,
        "transport": r.transport.clone().unwrap_or_else(|| "iroh".into()),
        "online": null,
        "queued": null,
        "daemon": daemon,
        "state": REMOVING,
        "removed": r.at,
        "revoke": "pending",
    })
}

/// `peer list`'s state of a removed peer not yet told.
pub const REMOVING: &str = "removing (revoke pending)";

fn row(p: &Peer, live: Option<&Value>, daemon: bool, now: u64) -> Value {
    let state = if p.revoked_by_peer {
        "revoked by peer"
    } else if p.expired(now) {
        "expired"
    } else {
        "active"
    };
    json!({
        "name": p.name,
        "id": p.id,
        "granted": p.granted,
        "received": p.received,
        "projects": p.projects,
        "received_projects": p.received_projects,
        "agents": p.agents,
        "received_agents": p.received_agents,
        "transport": p.transport.clone().unwrap_or_else(|| "iroh".into()),
        "online": live.and_then(|l| l["online"].as_str()),
        "queued": live.and_then(|l| l["queued"].as_u64()),
        "daemon": daemon,
        "state": state,
        "added": p.added,
        "expires": p.expires,
    })
}

/// A [`rows`] row's ONLINE column: `yes/<transport>`, `no`, or `daemon?`
/// (the tunnel daemon is not running, so nobody knows).
pub fn online_text(r: &Value) -> String {
    match (r["daemon"].as_bool(), r["online"].as_str()) {
        (Some(false), _) => "daemon?".to_string(),
        (_, Some(t)) => format!("yes/{t}"),
        _ => "no".to_string(),
    }
}

/// A [`rows`] row's SCOPE column: the projects here it may see (`-`:
/// none), `+agents` when we share ours, then ` / there: …` with what it
/// lets us see there. The board's peers view shows the same text.
pub fn scope_text(r: &Value) -> String {
    let list = |v: &Value| {
        let a: Vec<&str> = v
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if a.is_empty() {
            "-".to_string()
        } else {
            a.join(",")
        }
    };
    let mut scope = list(&r["projects"]);
    if r["agents"] == true {
        scope.push_str(" +agents");
    }
    if r["received_projects"].is_array() {
        scope.push_str(&format!(" / there: {}", list(&r["received_projects"])));
        if r["received_agents"] == true {
            scope.push_str(" +agents");
        }
    }
    scope
}

fn list_text(rows: &[Value]) -> String {
    if rows.is_empty() {
        return "no peers (`jonggrang peer invite` on one server, `peer add` on the other)".into();
    }
    let mut out = vec![format!(
        "{:<16} {:<12} {:<10} {:<10} {:<9} {:<8} {:>6}  {}",
        "NAME", "ID", "GRANTED", "RECEIVED", "TRANSPORT", "ONLINE", "QUEUED", "SCOPE"
    )];
    for r in rows {
        let online = online_text(r);
        let mut scope = scope_text(r);
        if r["state"] != "active" {
            scope.push_str(&format!(" ({})", r["state"].as_str().unwrap_or("")));
        }
        out.push(format!(
            "{:<16} {:<12} {:<10} {:<10} {:<9} {:<8} {:>6}  {}",
            r["name"].as_str().unwrap_or(""),
            short(r["id"].as_str().unwrap_or("")),
            r["granted"].as_str().unwrap_or(""),
            r["received"].as_str().unwrap_or(""),
            r["transport"].as_str().unwrap_or(""),
            online,
            r["queued"].as_u64().map_or("-".into(), |q| q.to_string()),
            scope,
        ));
    }
    if rows.iter().any(|r| r["daemon"] == false) {
        out.push("(the tunnel daemon is not running: `jonggrang tunnel up`)".into());
    }
    out.join("\n")
}

/// Tells a running daemon to re-read `peers.json` (it also notices the
/// change on its next tick).
fn reload(d: &TunnelDir) -> bool {
    ctl::running(&d.ctl_socket()) && ctl::request(&d.ctl_socket(), &json!({"op": "reload"})).is_ok()
}

fn log_peer(d: &TunnelDir, e: Event) {
    let _ = store::log_event(&d.log(), &e.kind("peer"));
}

pub fn remove(d: &TunnelDir, query: &str) -> Result<Value> {
    let p = PeerStore::update(&peers_path(d), |s| {
        let p = s.find(query)?.clone();
        s.remove(&p.id);
        Ok(p)
    })?;
    log_peer(
        d,
        Event::new("revoke")
            .device(&p.id)
            .name(&p.name)
            .reason("removed with `peer remove`"),
    );
    let live = reload(d);
    let revoke = (!p.revoked_by_peer).then_some("pending");
    Ok(json!({"removed": p.id, "name": p.name, "daemon_notified": live, "revoke": revoke}))
}

/// Renames a peer here (local only). Agents are refused by the caller.
pub fn rename(d: &TunnelDir, query: &str, new: &str) -> Result<Value> {
    let (p, was) = PeerStore::update(&peers_path(d), |s| s.rename(query, new))?;
    log_peer(
        d,
        Event::new("rename")
            .device(&p.id)
            .name(&p.name)
            .reason(format!("renamed from {was}")),
    );
    let live = reload(d);
    Ok(json!({"id": p.id, "name": p.name, "was": was, "daemon_notified": live}))
}

pub fn set_mode(d: &TunnelDir, query: &str, mode: PeerMode) -> Result<Value> {
    let (p, was) = PeerStore::update(&peers_path(d), |s| {
        let id = s.find(query)?.id.clone();
        let p = s.get_mut(&id).expect("found above");
        let was = p.granted;
        p.granted = mode;
        Ok((p.clone(), was))
    })?;
    log_peer(
        d,
        Event::new("mode")
            .device(&p.id)
            .name(&p.name)
            .reason(format!("granted {mode} (was {was})")),
    );
    let live = reload(d);
    Ok(json!({"id": p.id, "name": p.name, "granted": mode, "was": was, "daemon_notified": live}))
}

/// Sets a peer's project scope (`None`: kept) and whether it sees our
/// agents (`None`: kept). The daemon tells the peer (`mode` envelope).
pub fn set_scope(
    d: &TunnelDir,
    query: &str,
    projects: Option<Vec<String>>,
    agents: Option<bool>,
) -> Result<Value> {
    let (p, was, was_agents) = PeerStore::update(&peers_path(d), |s| {
        let id = s.find(query)?.id.clone();
        let p = s.get_mut(&id).expect("found above");
        let was = match projects {
            Some(ps) => std::mem::replace(&mut p.projects, ps),
            None => p.projects.clone(),
        };
        let was_agents = p.agents;
        if let Some(a) = agents {
            p.agents = a;
        }
        Ok((p.clone(), was, was_agents))
    })?;
    let on_off = |b: bool| if b { "on" } else { "off" };
    log_peer(
        d,
        Event::new("scope")
            .device(&p.id)
            .name(&p.name)
            .reason(format!(
                "projects {}, agents {} (was {}, agents {})",
                p.projects.join(","),
                on_off(p.agents),
                was.join(","),
                on_off(was_agents)
            )),
    );
    let live = reload(d);
    Ok(json!({
        "id": p.id,
        "name": p.name,
        "projects": p.projects,
        "agents": p.agents,
        "was": was,
        "was_agents": was_agents,
        "daemon_notified": live,
    }))
}

/// The last `n` peer events of `tunnel.log`.
pub fn log(d: &TunnelDir, n: usize) -> Result<Vec<Event>> {
    let mut ev: Vec<Event> = store::read_log(&d.log(), None)?
        .into_iter()
        .filter(|e| e.kind.as_deref() == Some("peer"))
        .collect();
    let skip = ev.len().saturating_sub(n);
    Ok(ev.split_off(skip))
}

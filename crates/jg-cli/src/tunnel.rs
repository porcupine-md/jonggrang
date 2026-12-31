//! `jonggrang tunnel …`: remote access to this host's teams over iroh,
//! without sshd (docs/tunnel.md). The daemon, pairing, the allowlist and
//! the modes live in `jg_tunnel`; this module is the CLI around them:
//!
//! - host: `up [--relay URL]… [--no-relay] [--no-ssh] [--ssh-port P]
//!   [--service] [--project P]…`, `down
//!   [--service]`, `status`, `pair [--mode M] [--expires D] [--lite]
//!   [--no-qr]`, `devices`,
//!   `revoke <device>`, `mode <device> <mode>`, `log`;
//! - client: `join <ticket> [--code C] [--name N] [--ssh-config]`,
//!   `machines`, `connect <machine> --ssh|--operator` (an ssh
//!   ProxyCommand, or MCP JSON-RPC on stdio to the host's operator server),
//!   `ssh-shim` (the ssh-compatible program candi's attach runs for a
//!   tunnel machine), `forward <machine> -L|-R|--open` (TCP port
//!   forwards) and `cp [-r] <src> <dst>` (files both ways).
//!
//! Files: `<config>/jonggrang/tunnel/` (0700; jg-hook keeps agents out).
//! Commands that change who may reach the host (`up`, `down`, `pair`,
//! `join`, `revoke`, `mode`) refuse to run for an agent ($JG_AGENT): only
//! the person at the machine grants access.
pub mod approve;
#[cfg(all(test, unix))]
mod attach_test;
mod forward;
#[cfg(all(test, unix))]
mod peer_test;
pub(crate) mod qr;
#[cfg(all(test, unix))]
mod sdk_test;
pub mod service;
pub mod ssh_config;

use anyhow::{anyhow, bail, Context, Result};
use clap::Subcommand;
use jg_tunnel::ctl;
use jg_tunnel::daemon::DaemonConfig;
use jg_tunnel::iroh::RelayUrl;
use jg_tunnel::mode::Mode;
use jg_tunnel::store::{self, Event, Machine, Machines, TunnelDir};
use jg_tunnel::{Relay, Ticket};
use serde_json::{json, Value};

/// `tunnel up --lite` without an address: this machine's LAN/VPN addresses.
const LITE_LAN: &str = "lan";

/// How long a `tunnel pair` code stays valid.
pub const PAIR_TTL_SECS: u64 = 600;

#[derive(Subcommand, Debug)]
pub enum TunnelCmd {
    /// Start the tunnel daemon in the foreground (Ctrl-C stops it), or
    /// with --service as a user service (systemd user unit on Linux,
    /// launchd agent on macOS). Prints the node id and a ticket.
    Up {
        /// Use this self-hosted iroh-relay instead of n0's public relays
        /// (repeatable). Turns off n0's DNS address lookup.
        #[arg(long = "relay", value_name = "URL")]
        relay: Vec<String>,
        /// No relay at all: direct connections only (LAN).
        #[arg(long, conflicts_with = "relay")]
        no_relay: bool,
        /// Do not announce this host on the LAN (local network discovery,
        /// mDNS). By default devices on the same network find the host by
        /// its node id alone, without the internet; turn it off on public
        /// Wi-Fi.
        #[arg(long)]
        no_mdns: bool,
        /// Accepted for older service units: the ssh stream is on by default.
        #[arg(long, hide = true, conflicts_with = "no_ssh")]
        ssh: bool,
        /// Do not serve the ssh stream (`tunnel connect --ssh`). By default
        /// devices paired with mode full reach this host's sshd through it.
        #[arg(long)]
        no_ssh: bool,
        /// The local sshd port the ssh stream goes to (127.0.0.1).
        #[arg(
            long,
            value_name = "PORT",
            default_value_t = 22,
            conflicts_with = "no_ssh"
        )]
        ssh_port: u16,
        /// Install and start the daemon as a user service instead.
        #[arg(long)]
        service: bool,
        /// Share only this project (repeatable). Operator streams see only
        /// these projects (default: `operator.projects` in the global team
        /// file, else every project); candi attach, `runtime` requests and
        /// term streams reach only sessions whose project spaces are all
        /// listed. With --session: both must allow a session.
        #[arg(long = "project", value_name = "PATH")]
        project: Vec<String>,
        /// Share only this candi session (repeatable): attach, session
        /// lists, `runtime` requests, term and operator streams see no
        /// other session. Devices in mode full still have a shell and the
        /// ssh stream, which no scope binds (see --no-ssh).
        #[arg(long = "session", value_name = "NAME")]
        session: Vec<String>,
        /// Also serve the lite transport (TCP and WebSocket, for embedded
        /// devices on the LAN or a VPN; no NAT traversal). Bare `--lite`
        /// listens on this machine's LAN/VPN addresses, port 7394; give
        /// IP or IP:PORT to choose. A public or 0.0.0.0 address must be
        /// given explicitly and prints a warning.
        #[arg(
            long,
            value_name = "ADDR[:PORT]",
            num_args = 0..=1,
            default_missing_value = LITE_LAN
        )]
        lite: Option<String>,
        /// Let control devices forward (`tunnel forward -L`) to these
        /// targets too, not only to this host's loopback: CIDRs, IPs or
        /// host names, each with an optional :PORT, comma-separated or
        /// repeated (`10.0.0.0/8,db.lan:5432`). Default: none. Devices in
        /// mode full may forward anywhere.
        #[arg(long = "forward-allow", value_name = "TARGETS")]
        forward_allow: Vec<String>,
        /// Let `tunnel forward -R` listen on this host's non-loopback
        /// addresses (default: 127.0.0.1/::1 only), for every mode.
        #[arg(long)]
        forward_allow_bind: bool,
        /// Bind this UDP port (IPv4 and IPv6) and fail if it is taken.
        /// Without it the daemon binds the port it had last time (saved in
        /// `ports.json`) when free, else a new one, so devices joined
        /// without a relay or mDNS still find it after a restart.
        #[arg(long, value_name = "PORT", value_parser = clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
    },
    /// Stop the daemon; with --service also stop and remove the user service.
    Down {
        #[arg(long)]
        service: bool,
    },
    /// Is the daemon running: node id, relay, connected devices.
    Status,
    /// Pair a new device: prints a ticket and a one-time code (valid 10
    /// minutes) and a QR code of both (a jonggrang://pair URI, for phone
    /// apps), then asks you to approve the device that uses it, here (y/n)
    /// and in an attached candi client. Nobody to approve: refused.
    Pair {
        /// What the device may do: read-only, control (candi and the
        /// allowlisted jonggrang commands) or full (any command, ssh).
        #[arg(long, default_value = "control", value_name = "MODE")]
        mode: String,
        /// How long the pairing lasts, e.g. 30d, 12h (default: no expiry).
        #[arg(long, value_name = "DURATION")]
        expires: Option<String>,
        /// The candi session whose attached clients may approve (default:
        /// $CANDI_SESSION, else `default`).
        #[arg(long, value_name = "SESSION")]
        session: Option<String>,
        /// Pair a lite (embedded) device: prints the code, the host id and
        /// the addresses the device dials, no iroh ticket. Needs a daemon
        /// started with `tunnel up --lite`.
        #[arg(long)]
        lite: bool,
        /// Do not show the QR code (the jonggrang://pair URI is still
        /// printed). It is shown only on a terminal, never with --json.
        #[arg(long)]
        no_qr: bool,
    },
    /// On another machine: pair it with the host of <ticket> (the host
    /// runs `tunnel pair`) and save that host as a tunnel machine.
    Join {
        /// The ticket `tunnel pair` printed on the host.
        ticket: String,
        /// The one-time code `tunnel pair` printed (asked when missing).
        #[arg(long)]
        code: Option<String>,
        /// The host's name here (default: the start of its node id).
        #[arg(long)]
        name: Option<String>,
        /// This device's name, shown on the host (default: the hostname).
        #[arg(long, value_name = "NAME")]
        device_name: Option<String>,
        /// Write the machine's ssh config block to ~/.ssh/jonggrang.conf and
        /// (after asking on the terminal) include that file from
        /// ~/.ssh/config. Without it the block is only printed.
        #[arg(long)]
        ssh_config: bool,
        /// Do not look the host up on the LAN (local network discovery,
        /// mDNS); env JONGGRANG_NO_MDNS=1 does the same for every client.
        #[arg(long)]
        no_mdns: bool,
    },
    /// Connect to a saved tunnel machine's stream. `--ssh`: pipe stdin and
    /// stdout to the host's sshd, for ssh's ProxyCommand
    /// (`ssh -o ProxyCommand='jonggrang tunnel connect box --ssh' box`;
    /// `tunnel join` prints the ~/.ssh/config block). Needs mode full and
    /// the ssh stream on at the host. Exit 255 for a transport failure.
    Connect {
        /// The machine: name, host id (or a unique prefix) or ticket.
        machine: String,
        /// The ssh stream.
        #[arg(long, conflicts_with = "operator")]
        ssh: bool,
        /// The operator stream: stdin/stdout speak MCP JSON-RPC to the
        /// host's operator server in this device's mode, so any MCP client
        /// can drive the remote host (docs/protocol.md).
        #[arg(long)]
        operator: bool,
        /// Do not look the host up on the LAN (local network discovery,
        /// mDNS); env JONGGRANG_NO_MDNS=1 does the same for every client.
        #[arg(long)]
        no_mdns: bool,
    },
    /// The hosts this machine joined (client side).
    Machines,
    /// The devices paired with this host.
    Devices,
    /// Remove a device (id, id prefix or name); closes its open
    /// connections at once.
    Revoke {
        /// Device id, unique id prefix (6+ characters) or name.
        device: String,
    },
    /// Change a device's mode (read-only, control, full); its open
    /// connections are closed so it reconnects under the new mode.
    Mode {
        /// Device id, unique id prefix (6+ characters) or name.
        device: String,
        mode: String,
    },
    /// An ssh-compatible program for a saved tunnel machine: candi's
    /// remote attach runs it instead of `ssh` (`attach --remote` over
    /// iroh). Accepts only the ssh options candi uses:
    /// `[-C] [-T] [-n] [-F f] [-S ctl] [-o K=V]… host command…`, `-G host`,
    /// `-O check|exit|stop host`. Exit 255 for a transport failure.
    #[command(name = "ssh-shim")]
    SshShim {
        /// ssh arguments: options, the machine (name, host id or ticket),
        /// then the remote command.
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARGS"
        )]
        args: Vec<String>,
    },
    /// Forward TCP ports to and from a saved tunnel machine, like ssh -L/-R,
    /// in the foreground (Ctrl-C stops). Reconnects with backoff when the
    /// connection drops. Needs mode control or full; control devices reach
    /// only the host's loopback unless the host allows more
    /// (`tunnel up --forward-allow`). Run it in a pane to keep it going.
    Forward {
        /// The machine: name, host id (or a unique prefix) or ticket.
        machine: String,
        /// `[LADDR:]LPORT:RHOST:RPORT`: a port here (default 127.0.0.1)
        /// leads to RHOST:RPORT as the host reaches it (repeatable).
        #[arg(short = 'L', value_name = "SPEC")]
        local: Vec<String>,
        /// `[RADDR:]RPORT:LHOST:LPORT`: a port on the host (default
        /// 127.0.0.1; others need `tunnel up --forward-allow-bind` there)
        /// leads to LHOST:LPORT as this machine reaches it (repeatable).
        #[arg(short = 'R', value_name = "SPEC")]
        remote: Vec<String>,
        /// Forward a free local port to the host's 127.0.0.1:PORT and open
        /// http://127.0.0.1:<local port>/ in this machine's browser (dev
        /// servers).
        #[arg(long, value_name = "PORT")]
        open: Option<u16>,
        /// Do not look the host up on the LAN (local network discovery,
        /// mDNS); env JONGGRANG_NO_MDNS=1 does the same for every client.
        #[arg(long)]
        no_mdns: bool,
    },
    /// Copy files to or from a saved tunnel machine, like scp: one side is
    /// `machine:path` (relative paths start at the host user's home). Mode
    /// bits are kept, writes are atomic, an existing target is refused
    /// without --force. Control devices reach only the projects the host
    /// shares and its drop dir, never env files or credentials.
    Cp {
        /// Source: a local path or machine:path.
        src: String,
        /// Target: a local path or machine:path (into it if it is a dir).
        dst: String,
        /// Copy dirs recursively (symlinks inside are skipped).
        #[arg(short = 'r', long)]
        recursive: bool,
        /// Overwrite an existing target.
        #[arg(long)]
        force: bool,
        /// Do not look the host up on the LAN (local network discovery,
        /// mDNS); env JONGGRANG_NO_MDNS=1 does the same for every client.
        #[arg(long)]
        no_mdns: bool,
    },
    /// The tunnel event log: pair, connect, refuse, revoke …
    Log {
        /// How many of the newest events.
        #[arg(short = 'n', long, default_value_t = 50)]
        lines: usize,
    },
}

pub(crate) fn dir() -> Result<TunnelDir> {
    TunnelDir::default_dir()
}

/// Refuses an agent: granting access to this machine is the user's call.
fn refuse_agent(what: &str) -> Result<()> {
    refuse_agent_with(std::env::var("JG_AGENT").ok().as_deref(), what)
}

fn refuse_agent_with(agent: Option<&str>, what: &str) -> Result<()> {
    match agent.filter(|a| !a.is_empty()) {
        Some(a) => bail!(
            "`jonggrang tunnel {what}` changes who may reach this machine; agent {a} may not \
             run it (ask the user to run it in their own terminal)"
        ),
        None => Ok(()),
    }
}

pub(crate) fn print(json: bool, v: &Value, text: impl FnOnce() -> String) {
    if json {
        println!("{v}");
    } else {
        println!("{}", text());
    }
}

pub fn run(cmd: TunnelCmd, json: bool) -> Result<i32> {
    match cmd {
        TunnelCmd::Up {
            relay,
            no_relay,
            no_mdns,
            ssh: _,
            no_ssh,
            ssh_port,
            service: svc,
            project,
            session,
            lite,
            forward_allow,
            forward_allow_bind,
            port,
        } => {
            refuse_agent("up")?;
            // Parsed now so a bad entry fails before a service is installed.
            let allow = jg_tunnel::portfwd::AllowEntry::parse_list(&forward_allow)?;
            let ssh = (!no_ssh).then_some(ssh_port);
            let projects = project_paths(&project)?;
            let sessions = session_names(&session)?;
            if !sessions.is_empty() || !projects.is_empty() {
                eprintln!("warning: {}", scope_warning(ssh.is_some()));
            }
            // Resolved now so a bad address fails before a service is installed.
            let lite_addrs = match lite.as_deref() {
                Some(spec) => resolve_lite(spec, &jg_tunnel::lite::lan_addrs())?,
                None => Vec::new(),
            };
            for w in lite_warnings(&lite_addrs) {
                eprintln!("warning: {w}");
            }
            if svc {
                let mut args = up_args(
                    &relay,
                    no_relay,
                    no_mdns,
                    ssh,
                    &projects,
                    &sessions,
                    lite.as_deref(),
                );
                args.extend(forward_args(&forward_allow, forward_allow_bind));
                args.extend(port_args(port));
                return service::install(&args, json);
            }
            let fwd = (allow, forward_allow_bind);
            up(
                relay, no_relay, no_mdns, ssh, projects, sessions, lite_addrs, fwd, port, json,
            )
        }
        TunnelCmd::Down { service: svc } => {
            refuse_agent("down")?;
            down(svc, json)
        }
        TunnelCmd::Status => status(json),
        TunnelCmd::Pair {
            mode,
            expires,
            session,
            lite,
            no_qr,
        } => {
            refuse_agent("pair")?;
            pair(&mode, expires.as_deref(), session, lite, no_qr, json)
        }
        TunnelCmd::Join {
            ticket,
            code,
            name,
            device_name,
            ssh_config,
            no_mdns,
        } => {
            refuse_agent("join")?;
            client_mdns(no_mdns);
            join(&ticket, code, name, device_name, ssh_config, json)
        }
        TunnelCmd::Connect {
            machine,
            ssh,
            operator,
            no_mdns,
        } => {
            client_mdns(no_mdns);
            let kind = match (ssh, operator) {
                (true, _) => jg_tunnel::StreamKind::Ssh,
                (_, true) => jg_tunnel::StreamKind::Operator,
                _ => bail!(
                    "give the stream to connect to: `jonggrang tunnel connect {machine} --ssh` or `--operator`"
                ),
            };
            Ok(jg_tunnel::connect_blocking(&dir()?, &machine, kind))
        }
        TunnelCmd::Machines => machines(json),
        TunnelCmd::Devices => devices(json),
        TunnelCmd::Revoke { device } => {
            refuse_agent("revoke")?;
            revoke(&device, json)
        }
        TunnelCmd::Mode { device, mode } => {
            refuse_agent("mode")?;
            set_mode(&device, &mode, json)
        }
        TunnelCmd::Forward {
            machine,
            local,
            remote,
            open,
            no_mdns,
        } => {
            client_mdns(no_mdns);
            forward::forward(&dir()?, &machine, &local, &remote, open, json)
        }
        TunnelCmd::Cp {
            src,
            dst,
            recursive,
            force,
            no_mdns,
        } => {
            client_mdns(no_mdns);
            forward::cp(&dir()?, &src, &dst, recursive, force, json)
        }
        TunnelCmd::Log { lines } => log(lines, json),
        TunnelCmd::SshShim { args } => Ok(jg_tunnel::ssh_shim_blocking(&dir()?, &args)),
    }
}

/// `--no-mdns` on a client command: no local network discovery for the
/// endpoints this process builds (the env knob still applies without it).
fn client_mdns(no_mdns: bool) {
    if no_mdns {
        jg_tunnel::set_client_mdns(false);
    }
}

/// The `tunnel up` flags a service runs with (`ssh`: the sshd port, `None`
/// for `--no-ssh`; `lite`: the `--lite` value as given, `lan` for bare
/// `--lite`, so the service resolves LAN addresses when it starts).
pub fn up_args(
    relay: &[String],
    no_relay: bool,
    no_mdns: bool,
    ssh: Option<u16>,
    projects: &[String],
    sessions: &[String],
    lite: Option<&str>,
) -> Vec<String> {
    let mut v = vec!["tunnel".to_string(), "up".to_string()];
    for r in relay {
        v.push("--relay".into());
        v.push(r.clone());
    }
    if no_relay {
        v.push("--no-relay".into());
    }
    if no_mdns {
        v.push("--no-mdns".into());
    }
    match ssh {
        None => v.push("--no-ssh".into()),
        Some(22) => {}
        Some(p) => {
            v.push("--ssh-port".into());
            v.push(p.to_string());
        }
    }
    for p in projects {
        v.push("--project".into());
        v.push(p.clone());
    }
    for s in sessions {
        v.push("--session".into());
        v.push(s.clone());
    }
    match lite {
        None => {}
        Some(LITE_LAN) => v.push("--lite".into()),
        Some(a) => {
            v.push("--lite".into());
            v.push(a.to_string());
        }
    }
    v
}

/// The `tunnel up --port` flag a service runs with.
pub fn port_args(port: Option<u16>) -> Vec<String> {
    port.map(|p| vec!["--port".to_string(), p.to_string()])
        .unwrap_or_default()
}

/// The `tunnel up` forward-policy flags a service runs with.
pub fn forward_args(allow: &[String], allow_bind: bool) -> Vec<String> {
    let mut v = Vec::new();
    for a in allow {
        v.push("--forward-allow".to_string());
        v.push(a.clone());
    }
    if allow_bind {
        v.push("--forward-allow-bind".into());
    }
    v
}

/// The addresses `tunnel up --lite <spec>` binds: `lan` is each of `lan`
/// (this machine's LAN/VPN addresses) on the default port; otherwise one
/// IP or IP:PORT.
fn resolve_lite(spec: &str, lan: &[std::net::IpAddr]) -> Result<Vec<std::net::SocketAddr>> {
    use std::net::SocketAddr;
    let port = jg_tunnel::lite::DEFAULT_PORT;
    if spec == LITE_LAN {
        if lan.is_empty() {
            bail!(
                "--lite: this machine has no LAN or VPN address; give one explicitly, \
                 e.g. --lite 192.168.1.10 or --lite 127.0.0.1:{port}"
            );
        }
        return Ok(lan.iter().map(|ip| SocketAddr::new(*ip, port)).collect());
    }
    if let Ok(a) = spec.parse::<SocketAddr>() {
        return Ok(vec![a]);
    }
    if let Ok(ip) = spec.trim_matches(['[', ']']).parse::<std::net::IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    bail!("--lite {spec:?}: give an IP address or IP:PORT, e.g. 192.168.1.10:{port}")
}

/// Warnings for lite addresses outside LAN/VPN ranges: lite has no NAT
/// traversal and is meant for networks you trust to route it.
fn lite_warnings(addrs: &[std::net::SocketAddr]) -> Vec<String> {
    addrs
        .iter()
        .filter_map(|a| {
            let ip = a.ip();
            if ip.is_unspecified() {
                Some(format!(
                    "the lite transport listens on {a}: every interface, public ones included"
                ))
            } else if !jg_tunnel::lite::is_private(ip) {
                Some(format!(
                    "the lite transport listens on the public address {a}; it is meant for a LAN or VPN"
                ))
            } else {
                None
            }
        })
        .collect()
}

/// What a scope does not bind: full devices' shell and ssh stream.
fn scope_warning(ssh: bool) -> String {
    let ssh = if ssh {
        " and the ssh stream (`--no-ssh` turns that off)"
    } else {
        ""
    };
    format!(
        "the tunnel's scope (--session/--project) does not bind devices in mode full: \
         they can still run any command{ssh}; pair devices with mode control to keep them \
         inside the scope"
    )
}

/// `--session` names, checked as candi checks them (no duplicates).
fn session_names(listed: &[String]) -> Result<Vec<String>> {
    let mut v: Vec<String> = Vec::new();
    for s in listed {
        let ok = !s.is_empty()
            && s.len() <= 64
            && !s.starts_with(['-', '.'])
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !ok {
            bail!("--session {s:?}: not a candi session name");
        }
        if !v.contains(s) {
            v.push(s.clone());
        }
    }
    Ok(v)
}

/// `--project` paths made absolute (a service runs from another dir).
fn project_paths(listed: &[String]) -> Result<Vec<String>> {
    listed
        .iter()
        .map(|p| {
            std::fs::canonicalize(p)
                .map(|c| c.display().to_string())
                .with_context(|| format!("--project {p}"))
        })
        .collect()
}

fn relay_of(relay: &[String], no_relay: bool) -> Result<Relay> {
    if no_relay {
        return Ok(Relay::Disabled);
    }
    if relay.is_empty() {
        return Ok(Relay::Default);
    }
    let urls = relay
        .iter()
        .map(|r| {
            r.parse::<RelayUrl>()
                .map_err(|e| anyhow!("bad relay URL {r:?}: {e}"))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(Relay::Custom(urls))
}

/// How the host is found: relays, n0's DNS lookup and local network
/// discovery, from the `tunnel up` flags.
fn discovery(
    cfg: &mut DaemonConfig,
    relay: &[String],
    no_relay: bool,
    no_mdns: bool,
) -> Result<()> {
    cfg.relay = relay_of(relay, no_relay)?;
    // n0's DNS lookup only with n0's relays: a self-hosted setup does not
    // talk to n0 at all.
    cfg.address_lookup = cfg.relay == Relay::Default;
    // Local network discovery is independent of the relays: on with
    // --no-relay (the main LAN aid) and with a self-hosted relay.
    cfg.mdns = !no_mdns;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn up(
    relay: Vec<String>,
    no_relay: bool,
    no_mdns: bool,
    ssh: Option<u16>,
    projects: Vec<String>,
    sessions: Vec<String>,
    lite: Vec<std::net::SocketAddr>,
    (forward_allow, forward_allow_bind): (Vec<jg_tunnel::portfwd::AllowEntry>, bool),
    port: Option<u16>,
    json: bool,
) -> Result<i32> {
    let mut cfg = DaemonConfig::new(dir()?);
    cfg.port = port;
    cfg.forward_allow = forward_allow;
    cfg.forward_allow_bind = forward_allow_bind;
    discovery(&mut cfg, &relay, no_relay, no_mdns)?;
    cfg.lite = lite;
    cfg.operator_projects = projects.into_iter().map(Into::into).collect();
    cfg.sessions = sessions;
    cfg.ssh = ssh.is_some();
    // fwd streams (local MCP's reverse sockets) only inside the local MCP
    // runtime dir, as `mcp-forward register` lays it out.
    cfg.fwd_root = crate::localmcp::wire::runtime_dir();
    if let Some(port) = ssh {
        cfg.ssh_addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    }
    cfg.peer_io = ledger_peer_io();
    ctl::run_foreground(cfg, |st| {
        let v = serde_json::to_value(st).unwrap_or(Value::Null);
        print(json, &v, || {
            let lite = if st.lite.is_empty() {
                String::new()
            } else {
                format!("\n  lite:    {}", st.lite.join(", "))
            };
            format!(
                "tunnel up (Ctrl-C stops it)\n  node id: {}\n  relay:   {}\n  mdns:    {}\n  scope:   {}\n  ticket:  {}{lite}\n\
                 Pair a device: jonggrang tunnel pair",
                st.node_id,
                st.relay,
                st.mdns,
                st.scope.describe(),
                st.ticket
            )
        });
    })?;
    Ok(0)
}

/// The daemon's peer outbox and inbox on the project ledgers: `name@peer`
/// messages queued by `link_send` leave from there, received ones land in
/// the target project's messages. A poller wakes the links when another
/// process queues a row.
fn ledger_peer_io() -> jg_tunnel::daemon::PeerIo {
    let io = jg_link::peer::LedgerPeerIo::new(Box::new(|| {
        crate::projects::global_path()
            .map(|f| peer_roots_in(&f))
            .unwrap_or_default()
    }));
    io.spawn_poller(std::time::Duration::from_secs(1));
    jg_tunnel::daemon::PeerIo {
        outbox: io.outbox(),
        inbox: io.inbox(),
        wake: io.wake(),
    }
}

/// The project roots peers can reach: the recent projects in `file`, newest
/// first, that hold a ledger (`.jonggrang/state.db`). A peer names a project
/// by its directory name (as in peers.json `projects`), so of two roots
/// with one name the newest wins; the daemon checks each peer's scope.
fn peer_roots_in(file: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut seen = std::collections::HashSet::new();
    crate::projects::list_in(file)
        .into_iter()
        .map(|e| e.path)
        .filter(|r| jg_core::db_path(r).is_file())
        .filter(|r| seen.insert(jg_link::peer::project_name(r)))
        .collect()
}

fn down(svc: bool, json: bool) -> Result<i32> {
    let d = dir()?;
    let sock = d.ctl_socket();
    let was = ctl::running(&sock);
    if was {
        ctl::request(&sock, &json!({"op": "stop"}))?;
    }
    let removed = if svc { service::uninstall()? } else { false };
    let v = json!({"stopped": was, "service_removed": removed});
    print(json, &v, || match (was, removed) {
        (true, true) => "tunnel daemon stopped; user service removed".into(),
        (true, false) => "tunnel daemon stopped".into(),
        (false, true) => "user service removed".into(),
        (false, false) => "the tunnel daemon is not running".into(),
    });
    Ok(0)
}

/// The host's node id from its key file, without creating one.
fn host_id(d: &TunnelDir) -> Option<String> {
    let p = d.host_key();
    p.exists()
        .then(|| jg_tunnel::load_or_create_secret_key(&p).ok())
        .flatten()
        .map(|k| k.public().to_string())
}

fn status(json: bool) -> Result<i32> {
    let d = dir()?;
    let sock = d.ctl_socket();
    let peers = jg_tunnel::peer::PeerStore::load(&jg_tunnel::peer::peers_path(&d))
        .map_or(0, |s| s.peers.len());
    if !ctl::running(&sock) {
        let v = json!({"running": false, "node_id": host_id(&d), "peers": peers});
        print(json, &v, || match host_id(&d) {
            Some(id) => format!("tunnel daemon: not running (node id {id}); peers: {peers}"),
            None => "tunnel daemon: not running (never started)".into(),
        });
        return Ok(0);
    }
    let mut v = ctl::request(&sock, &json!({"op": "status"}))?;
    v["peers"] = json!(peers);
    print(json, &v, || {
        let mut s =
            format!(
            "tunnel daemon: running\n  node id: {}\n  relay:   {}\n  mdns:    {}\n  ssh:     {}\n  ticket:  {}",
            v["node_id"].as_str().unwrap_or(""),
            v["relay"].as_str().unwrap_or(""),
            v["mdns"].as_str().unwrap_or("off"),
            if v["ssh"].as_bool() == Some(true) { "on" } else { "off" },
            v["ticket"].as_str().unwrap_or(""),
        );
        s.push_str(&format!("\n  scope:   {}", scope_text(&v["scope"])));
        let lite: Vec<&str> = v["lite"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        if !lite.is_empty() {
            s.push_str(&format!("\n  lite:    {}", lite.join(", ")));
        }
        s.push_str(&format!("\n  peers:   {peers} (`jonggrang peer list`)"));
        let conns = v["connections"].as_array().cloned().unwrap_or_default();
        s.push_str(&format!("\n  connected: {}", conns.len()));
        for c in conns {
            s.push_str(&format!(
                "\n    {} ({}) {} {} {}",
                c["name"].as_str().unwrap_or(""),
                short(c["device"].as_str().unwrap_or("")),
                c["kind"].as_str().unwrap_or(""),
                c["mode"].as_str().unwrap_or(""),
                c["transport"].as_str().unwrap_or("iroh"),
            ));
        }
        s
    });
    Ok(0)
}

/// `tunnel status`'s scope line from the daemon's JSON.
fn scope_text(v: &Value) -> String {
    let list = |k: &str| -> Vec<String> {
        v[k].as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    jg_tunnel::scope::Scope {
        sessions: list("sessions"),
        projects: list("projects").into_iter().map(Into::into).collect(),
    }
    .describe()
}

pub(crate) fn short(id: &str) -> &str {
    &id[..id.len().min(12)]
}

fn pair(
    mode: &str,
    expires: Option<&str>,
    session: Option<String>,
    lite: bool,
    no_qr: bool,
    json: bool,
) -> Result<i32> {
    use std::io::IsTerminal;
    let mode: Mode = mode.parse()?;
    let expires = match expires {
        Some(e) => store::parse_duration(e)?,
        None => None,
    };
    let d = dir()?;
    let mut c = ctl::Client::connect(&d.ctl_socket())?;
    c.send(&json!({
        "op": "pair", "mode": mode, "expires": expires, "ttl": PAIR_TTL_SECS, "lite": lite,
    }))?;
    let offer = c
        .recv()?
        .ok_or_else(|| anyhow!("the tunnel daemon closed the control socket"))?;
    if let Some(e) = offer.get("error").and_then(Value::as_str) {
        bail!("{e}");
    }
    let code = offer["code"].as_str().unwrap_or_default().to_string();
    let ticket = offer["ticket"].as_str().unwrap_or_default().to_string();
    let uri = pair_uri(&offer, mode, lite, &hostname())?;
    let mut offer = offer;
    offer["uri"] = json!(uri);
    let qr = if no_qr || json || !std::io::stdout().is_terminal() {
        String::new()
    } else {
        match qr::render(&uri, crate::style::term_width()) {
            Ok(art) => format!("\n{art}"),
            Err(cols) => format!(
                "\n(the terminal is too narrow for the QR code: it needs {cols} columns; \
                 copy the URI instead)"
            ),
        }
    };
    print(json, &offer, || {
        if lite {
            let addrs: Vec<&str> = offer["lite"]
                .as_array()
                .map(|a| a.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            return format!(
                "Pairing a lite device as {mode} (code valid {} minutes).\n  code:    {code}\n  \
                 host id: {}\n  address: {}\n  uri:     {uri}{qr}\n\
                 Give the device the code, the host id and an address (TCP, or WebSocket at \
                 ws://ADDRESS{}), or let a phone app scan the QR code.\nWaiting for it…",
                PAIR_TTL_SECS / 60,
                offer["host_id"].as_str().unwrap_or_default(),
                addrs.join(", "),
                jg_tunnel::lite::WS_PATH,
            );
        }
        format!(
            "Pairing a device as {mode} (code valid {} minutes).\n  ticket: {ticket}\n  code:   {code}\n  \
             uri:    {uri}{qr}\n\
             On the device run:\n  jonggrang tunnel join {ticket} --code {code}\n\
             or scan the QR code in a phone app.\nWaiting for it…",
            PAIR_TTL_SECS / 60
        )
    });
    let msg = c
        .recv()?
        .ok_or_else(|| anyhow!("the tunnel daemon closed the control socket"))?;
    if let Some(why) = msg.get("closed").and_then(Value::as_str) {
        let v = json!({"paired": false, "reason": why});
        print(json, &v, || format!("not paired: {why}"));
        return Ok(1);
    }
    let req = msg
        .get("request")
        .cloned()
        .ok_or_else(|| anyhow!("unexpected answer from the daemon: {msg}"))?;
    let session = session
        .or_else(|| std::env::var("CANDI_SESSION").ok())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "default".into());
    let r = approve::RequestView {
        device: req["device"].as_str().unwrap_or_default().to_string(),
        name: req["name"].as_str().unwrap_or_default().to_string(),
        mode,
    };
    let (ok, reason) = approve::decide(&r, &session);
    c.send(&json!({"approve": ok, "reason": reason}))?;
    let v =
        json!({"paired": ok, "device": r.device, "name": r.name, "mode": mode, "reason": reason});
    print(json, &v, || {
        if ok {
            format!("paired {} ({}) as {mode}", r.name, short(&r.device))
        } else {
            format!("not paired: {reason}")
        }
    });
    Ok(if ok { 0 } else { 1 })
}

/// Direct addresses a pairing URI's ticket keeps (with the relay URLs).
const PAIR_URI_IPS: usize = 2;

/// The `jonggrang://pair?…` URI (docs/protocol.md, "Pairing URI") for the
/// daemon's pair offer: a compact ticket (iroh), or the host id with its
/// lite addresses and one WebSocket URL; `expires` is the code's expiry.
pub(crate) fn pair_uri(offer: &Value, mode: Mode, lite: bool, host: &str) -> Result<String> {
    use jg_tunnel::pair_uri::{PairTarget, PairUri};
    let strs = |v: &Value| -> Vec<String> {
        v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default()
    };
    let target = if lite {
        let addrs = strs(&offer["lite"]);
        let ws = addrs
            .first()
            .map(|a| format!("ws://{a}{}", jg_tunnel::lite::WS_PATH))
            .into_iter()
            .collect();
        PairTarget::Lite {
            host: offer["host_id"].as_str().unwrap_or_default().to_string(),
            addrs,
            ws,
        }
    } else {
        let t: Ticket = offer["ticket"].as_str().unwrap_or_default().parse()?;
        // The host's lite addresses too (at most two, to keep the QR code
        // small), when the daemon also serves lite (`tunnel up --lite`).
        let mut addrs = strs(&offer["lite"]);
        addrs.truncate(PAIR_URI_IPS);
        PairTarget::Iroh {
            ticket: t.compact(PAIR_URI_IPS).encode(),
            addrs,
            ws: Vec::new(),
        }
    };
    let ttl = offer["ttl"].as_u64().unwrap_or(PAIR_TTL_SECS);
    Ok(PairUri {
        target,
        code: offer["code"].as_str().unwrap_or_default().to_string(),
        mode: Some(mode),
        name: Some(host.to_string()),
        expires: Some(store::now() + ttl),
    }
    .to_uri())
}

pub(crate) fn hostname() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: buf is valid for its length; gethostname NUL-terminates or truncates.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc == 0 {
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
        if !s.is_empty() {
            return s;
        }
    }
    "device".into()
}

fn ask_code() -> Result<String> {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        bail!("give the pairing code with --code (`tunnel pair` printed it on the host)");
    }
    eprint!("pairing code (shown by `tunnel pair` on the host): ");
    std::io::stderr().flush().ok();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn join(
    ticket: &str,
    code: Option<String>,
    name: Option<String>,
    device_name: Option<String>,
    ssh_config: bool,
    json: bool,
) -> Result<i32> {
    let t = Ticket::decode(ticket)?;
    if let Some(n) = name.as_deref() {
        if ssh_config && !ssh_config::valid_name(n) {
            bail!("--name {n:?} cannot be an ssh Host for --ssh-config: use letters, digits, '.', '-' and '_'");
        }
    }
    let code = match code {
        Some(c) => c,
        None => ask_code()?,
    };
    let device_name = device_name.unwrap_or_else(hostname);
    let d = dir()?;
    d.ensure()?;
    let reply = jg_tunnel::join_blocking(&d.device_key(), &t, &code, &device_name)
        .context("pairing with the host")?;
    if !reply.ok {
        bail!(
            "pairing refused: {}",
            reply.error.as_deref().unwrap_or("no reason given")
        );
    }
    let mode = reply.mode.unwrap_or(Mode::ReadOnly);
    let host = t.id().to_string();
    let label = name.unwrap_or_else(|| short(&host).to_string());
    let mut ms = Machines::load(&d.machines())?;
    ms.upsert(Machine {
        name: label.clone(),
        id: host.clone(),
        ticket: t.encode(),
        mode,
        added: store::now(),
        expires: reply.expires,
        transport: "iroh".into(),
        lite: Vec::new(),
    });
    ms.save(&d.machines())?;
    let snippet = ssh_config::snippet(&label);
    let installed = if ssh_config {
        Some(ssh_config::install(
            &ssh_config::SshDir::home()?,
            &label,
            ssh_config::ask_on_terminal,
        )?)
    } else {
        None
    };
    let v = json!({
        "paired": true, "machine": label, "host": host, "mode": mode, "expires": reply.expires,
        "ssh_config": snippet,
        "ssh_config_file": installed.as_ref().map(|i| i.owned.display().to_string()),
        "ssh_config_included": installed.as_ref().map(|i| i.included),
    });
    print(json, &v, || {
        let mut s = format!(
            "paired with {label} ({}) as {mode}; saved as a tunnel machine",
            short(&host)
        );
        s.push_str(&join_ssh_text(&label, mode, &snippet, installed.as_ref()));
        s
    });
    Ok(0)
}

/// What `join` says about ssh: the config block, or where it went.
fn join_ssh_text(
    label: &str,
    mode: Mode,
    snippet: &str,
    installed: Option<&ssh_config::Installed>,
) -> String {
    let mut s = String::new();
    match installed {
        None => {
            s.push_str("\n\nFor ssh, scp, rsync and git over the tunnel, add to ~/.ssh/config");
            s.push_str(" (or rerun join with --ssh-config):\n\n");
            s.push_str(snippet);
        }
        Some(i) if i.included => {
            s.push_str(&format!(
                "\nssh config: {} (included from {}); try: ssh {label}",
                i.owned.display(),
                i.config.display()
            ));
        }
        Some(i) => {
            s.push_str(&format!(
                "\nssh config: wrote {}; to use it add this line at the top of {}:\n  {}",
                i.owned.display(),
                i.config.display(),
                ssh_config::include_line().trim_end()
            ));
        }
    }
    if mode != Mode::Full {
        s.push_str(&format!(
            "\n(ssh needs mode full; this device is {mode}: ask the host to run `jonggrang tunnel mode <device> full`)"
        ));
    }
    s
}

fn machines(json: bool) -> Result<i32> {
    let ms = Machines::load(&dir()?.machines())?;
    let v = serde_json::to_value(&ms.machines)?;
    print(json, &v, || {
        if ms.machines.is_empty() {
            return "no tunnel machines (pair with one: jonggrang tunnel join <ticket>)".into();
        }
        ms.machines
            .iter()
            .map(|m| format!("{:<16} {}  {}", m.name, short(&m.id), m.mode))
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

fn connected_devices(d: &TunnelDir) -> Vec<String> {
    if !ctl::running(&d.ctl_socket()) {
        return Vec::new();
    }
    ctl::request(&d.ctl_socket(), &json!({"op": "status"}))
        .ok()
        .and_then(|v| v["connections"].as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|c| c["device"].as_str().map(String::from))
        .collect()
}

/// `tunnel devices` rows: the allowlist plus whether each is connected now.
pub fn device_rows(devices: &store::Devices, connected: &[String], now: u64) -> Vec<Value> {
    devices
        .devices
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "mode": d.mode,
                "added": d.added,
                "expires": d.expires,
                "expired": d.expired(now),
                "connected": connected.contains(&d.id),
            })
        })
        .collect()
}

fn devices(json: bool) -> Result<i32> {
    let d = dir()?;
    let ds = store::Devices::load(&d.devices())?;
    let rows = device_rows(&ds, &connected_devices(&d), store::now());
    let v = Value::Array(rows.clone());
    print(json, &v, || {
        if rows.is_empty() {
            return "no paired devices (pair one: jonggrang tunnel pair)".into();
        }
        rows.iter()
            .map(|r| {
                let mut s = format!(
                    "{:<16} {}  {:<9}",
                    r["name"].as_str().unwrap_or(""),
                    short(r["id"].as_str().unwrap_or("")),
                    r["mode"].as_str().unwrap_or("")
                );
                if r["expired"] == true {
                    s.push_str("  expired");
                } else if let Some(e) = r["expires"].as_u64() {
                    let days = e.saturating_sub(store::now()) / 86_400;
                    s.push_str(&format!("  expires in {days}d"));
                }
                if r["connected"] == true {
                    s.push_str("  connected");
                }
                s
            })
            .collect::<Vec<_>>()
            .join("\n")
    });
    Ok(0)
}

/// Tells a running daemon to re-read the allowlist (closing what changed).
fn reload(d: &TunnelDir) -> Result<bool> {
    if !ctl::running(&d.ctl_socket()) {
        return Ok(false);
    }
    ctl::request(&d.ctl_socket(), &json!({"op": "reload"}))?;
    Ok(true)
}

fn revoke(query: &str, json: bool) -> Result<i32> {
    let d = dir()?;
    let mut ds = store::Devices::load(&d.devices())?;
    let dev = ds.find(query)?.clone();
    ds.remove(&dev.id);
    ds.save(&d.devices())?;
    let _ = store::log_event(
        &d.log(),
        &Event::new("revoke")
            .device(&dev.id)
            .name(&dev.name)
            .mode(dev.mode),
    );
    let live = reload(&d)?;
    let v = json!({"revoked": dev.id, "name": dev.name, "daemon_notified": live});
    print(json, &v, || {
        format!(
            "revoked {} ({}); its connections are closed",
            dev.name,
            short(&dev.id)
        )
    });
    Ok(0)
}

fn set_mode(query: &str, mode: &str, json: bool) -> Result<i32> {
    let mode: Mode = mode.parse()?;
    let d = dir()?;
    let mut ds = store::Devices::load(&d.devices())?;
    let mut dev = ds.find(query)?.clone();
    let old = dev.mode;
    dev.mode = mode;
    ds.upsert(dev.clone());
    ds.save(&d.devices())?;
    let _ = store::log_event(
        &d.log(),
        &Event::new("mode")
            .device(&dev.id)
            .name(&dev.name)
            .mode(mode)
            .reason(format!("was {old}")),
    );
    let live = reload(&d)?;
    let v = json!({"device": dev.id, "name": dev.name, "mode": mode, "was": old, "daemon_notified": live});
    print(json, &v, || {
        format!("{} is now {mode} (was {old})", dev.name)
    });
    Ok(0)
}

fn log(lines: usize, json: bool) -> Result<i32> {
    let ev = store::read_log(&dir()?.log(), Some(lines))?;
    let v = serde_json::to_value(&ev)?;
    print(json, &v, || {
        if ev.is_empty() {
            return "the tunnel log is empty".into();
        }
        ev.iter().map(log_line).collect::<Vec<_>>().join("\n")
    });
    Ok(0)
}

/// One event as a text line.
pub fn log_line(e: &Event) -> String {
    let mut s = format!("{} {:<10}", e.ts, e.event);
    if let Some(n) = &e.name {
        s.push_str(&format!(" {n}"));
    }
    if let Some(d) = &e.device {
        s.push_str(&format!(" ({})", short(d)));
    }
    for v in [&e.kind, &e.mode].into_iter().flatten() {
        s.push_str(&format!(" {v}"));
    }
    if let Some(r) = e.reason.as_deref().filter(|r| !r.is_empty()) {
        s.push_str(&format!(": {r}"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_peer_roots_are_recent_projects_with_a_ledger_newest_first_one_per_name() {
        let t = tempfile::tempdir().unwrap();
        let file = t.path().join("projects.json");
        let mk = |rel: &str, ledger: bool| {
            let r = t.path().join(rel);
            std::fs::create_dir_all(r.join(".jonggrang")).unwrap();
            if ledger {
                std::fs::write(r.join(".jonggrang").join("state.db"), b"").unwrap();
            }
            r
        };
        let old = mk("a/app", true);
        let new = mk("b/app", true);
        let api = mk("api", true);
        let bare = mk("bare", false);
        for (r, at) in [(&old, 1), (&api, 2), (&bare, 3), (&new, 4)] {
            crate::projects::record_in(&file, r, None, at).unwrap();
        }
        let got = peer_roots_in(&file);
        let canon = |p: &std::path::Path| p.canonicalize().unwrap();
        assert_eq!(got, vec![canon(&new), canon(&api)]);
        assert!(peer_roots_in(&t.path().join("missing.json")).is_empty());
    }

    #[test]
    fn tunnel_pair_uri_is_compact_parses_and_fits_a_terminal_qr() {
        use jg_tunnel::iroh::{EndpointAddr, SecretKey, TransportAddr};
        use jg_tunnel::pair_uri::{PairTarget, PairUri};
        let id = SecretKey::from_bytes(&[7u8; 32]).public();
        let relay: RelayUrl = "https://euc1-1.relay.n0.iroh-canary.iroh.link./"
            .parse()
            .unwrap();
        let ips = [
            "[fe80::1c2b:3a4d:5e6f:7a8b]:41641",
            "172.17.0.1:41641",
            "203.0.113.9:41641",
            "192.168.1.23:41641",
            "[2001:db8:85a3::8a2e:370:7334]:41641",
            "100.101.102.103:41641",
        ];
        let addrs = std::iter::once(TransportAddr::Relay(relay))
            .chain(ips.iter().map(|a| TransportAddr::Ip(a.parse().unwrap())));
        let full = Ticket::new(EndpointAddr::from_parts(id, addrs));
        let offer = json!({"code": "ABCD-EFGH", "ticket": full.encode(), "ttl": 600});
        let uri = pair_uri(&offer, Mode::Control, false, "build-box.local").unwrap();
        let p = PairUri::parse(&uri).unwrap();
        assert_eq!(p.code, "ABCD-EFGH");
        assert_eq!(p.mode, Some(Mode::Control));
        assert_eq!(p.name.as_deref(), Some("build-box.local"));
        assert!(p.expires.unwrap() > store::now());
        let PairTarget::Iroh { ticket, .. } = p.target else {
            panic!("iroh")
        };
        let t: Ticket = ticket.parse().unwrap();
        assert_eq!(t.id(), id);
        let kept: Vec<String> = t
            .addr
            .addrs
            .iter()
            .filter_map(|a| match a {
                TransportAddr::Ip(ip) => Some(ip.to_string()),
                _ => None,
            })
            .collect();
        // The relay stays; of the direct addresses the two LAN/VPN IPv4 ones.
        assert_eq!(kept.len(), 2, "{kept:?}");
        assert!(
            kept.iter()
                .all(|a| !a.starts_with('[') && !a.starts_with("203.")),
            "{kept:?}"
        );
        assert!(t
            .addr
            .addrs
            .iter()
            .any(|a| matches!(a, TransportAddr::Relay(_))));
        // Small enough for a QR code on an 80-column terminal.
        assert!(uri.len() < 450, "{} bytes: {uri}", uri.len());
        assert!(qr::render(&uri, 80).is_ok());

        let offer = json!({
            "code": "ABCD-EFGH", "ttl": 600, "host_id": id.to_string(),
            "lite": ["192.168.1.23:7394", "100.101.102.103:7394"],
        });
        let uri = pair_uri(&offer, Mode::ReadOnly, true, "box").unwrap();
        let PairTarget::Lite { host, addrs, ws } = PairUri::parse(&uri).unwrap().target else {
            panic!("lite")
        };
        assert_eq!(host, id.to_string());
        assert_eq!(addrs, ["192.168.1.23:7394", "100.101.102.103:7394"]);
        assert_eq!(ws, ["ws://192.168.1.23:7394/jonggrang-lite/1"]);
        assert!(qr::render(&uri, 80).is_ok());
    }

    #[test]
    fn tunnel_lite_addresses_resolve_and_warn() {
        let lan: Vec<std::net::IpAddr> = vec!["192.168.1.5".parse().unwrap()];
        assert_eq!(
            resolve_lite(LITE_LAN, &lan).unwrap(),
            ["192.168.1.5:7394".parse().unwrap()]
        );
        assert!(
            resolve_lite(LITE_LAN, &[]).is_err(),
            "no LAN: explicit address needed"
        );
        assert_eq!(
            resolve_lite("10.1.2.3", &[]).unwrap(),
            ["10.1.2.3:7394".parse().unwrap()]
        );
        assert_eq!(
            resolve_lite("127.0.0.1:9000", &[]).unwrap(),
            ["127.0.0.1:9000".parse().unwrap()]
        );
        assert_eq!(
            resolve_lite("[::1]", &[]).unwrap(),
            ["[::1]:7394".parse().unwrap()]
        );
        assert!(resolve_lite("box.local", &[]).is_err());
        assert!(lite_warnings(&["192.168.1.5:7394".parse().unwrap()]).is_empty());
        assert!(lite_warnings(&["100.64.0.9:7394".parse().unwrap()]).is_empty());
        assert_eq!(lite_warnings(&["0.0.0.0:7394".parse().unwrap()]).len(), 1);
        assert_eq!(lite_warnings(&["8.8.8.8:7394".parse().unwrap()]).len(), 1);
        assert_eq!(
            up_args(&[], false, false, Some(22), &[], &[], Some(LITE_LAN)),
            ["tunnel", "up", "--lite"]
        );
        assert_eq!(
            up_args(&[], false, false, Some(22), &[], &[], Some("10.0.0.2")),
            ["tunnel", "up", "--lite", "10.0.0.2"]
        );
    }

    #[test]
    fn tunnel_up_port_for_the_service() {
        assert!(port_args(None).is_empty());
        assert_eq!(port_args(Some(41641)), ["--port", "41641"]);
        use clap::Parser;
        #[derive(Parser)]
        struct T {
            #[command(subcommand)]
            c: TunnelCmd,
        }
        let t = T::try_parse_from(["t", "up", "--port", "41641"]).unwrap();
        assert!(matches!(
            t.c,
            TunnelCmd::Up {
                port: Some(41641),
                ..
            }
        ));
        let t = T::try_parse_from(["t", "up"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { port: None, .. }));
        assert!(T::try_parse_from(["t", "up", "--port", "0"]).is_err());
    }

    #[test]
    fn tunnel_up_args_round_trip_for_the_service() {
        assert_eq!(
            up_args(&[], false, false, Some(22), &[], &[], None),
            ["tunnel", "up"]
        );
        assert_eq!(
            up_args(
                &["https://r.example/".into()],
                false,
                false,
                None,
                &[],
                &[],
                None
            ),
            ["tunnel", "up", "--relay", "https://r.example/", "--no-ssh"]
        );
        assert_eq!(
            up_args(
                &[],
                true,
                true,
                Some(2222),
                &["/p".into()],
                &["work".into()],
                None
            ),
            [
                "tunnel",
                "up",
                "--no-relay",
                "--no-mdns",
                "--ssh-port",
                "2222",
                "--project",
                "/p",
                "--session",
                "work"
            ]
        );
        assert_eq!(relay_of(&[], true).unwrap(), Relay::Disabled);
        assert_eq!(relay_of(&[], false).unwrap(), Relay::Default);
        assert!(matches!(
            relay_of(&["https://r.example/".into()], false).unwrap(),
            Relay::Custom(v) if v.len() == 1
        ));
        assert!(relay_of(&["not a url".into()], false).is_err());
    }

    #[test]
    fn tunnel_no_mdns_turns_local_discovery_off() {
        let t = tempfile::tempdir().unwrap();
        let mut cfg = DaemonConfig::new(TunnelDir::new(t.path().to_path_buf()));
        discovery(&mut cfg, &[], false, false).unwrap();
        assert!(
            cfg.mdns && cfg.address_lookup,
            "default: mDNS and n0 lookup"
        );
        discovery(&mut cfg, &[], true, false).unwrap();
        assert!(cfg.mdns && !cfg.address_lookup, "--no-relay keeps mDNS");
        discovery(&mut cfg, &["https://r.example/".into()], false, false).unwrap();
        assert!(
            cfg.mdns && !cfg.address_lookup,
            "self-hosted relay keeps mDNS"
        );
        discovery(&mut cfg, &[], false, true).unwrap();
        assert!(!cfg.mdns && cfg.address_lookup, "--no-mdns");
    }

    #[test]
    fn tunnel_access_commands_refuse_agents() {
        assert!(refuse_agent_with(Some("a3"), "pair").is_err());
        assert!(refuse_agent_with(Some(""), "pair").is_ok());
        assert!(refuse_agent_with(None, "pair").is_ok());
    }

    #[test]
    fn tunnel_device_rows_and_log_lines() {
        let mut ds = store::Devices::default();
        ds.upsert(store::Device {
            id: "abcdef0123456789".into(),
            name: "laptop".into(),
            mode: Mode::Control,
            added: 1,
            expires: Some(100),
        });
        let rows = device_rows(&ds, &["abcdef0123456789".into()], 200);
        assert_eq!(rows[0]["connected"], true);
        assert_eq!(rows[0]["expired"], true);
        assert_eq!(rows[0]["mode"], "control");
        let e = Event::new("refuse")
            .device("abcdef0123456789")
            .name("laptop")
            .kind("exec")
            .reason("nope");
        let l = log_line(&e);
        assert!(
            l.contains("refuse") && l.contains("laptop (abcdef012345) exec: nope"),
            "{l}"
        );
    }

    #[test]
    fn tunnel_cli_parses() {
        use clap::Parser;
        #[derive(Parser)]
        struct T {
            #[command(subcommand)]
            c: TunnelCmd,
        }
        let t = T::try_parse_from(["t", "pair", "--mode", "full", "--expires", "30d"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Pair { ref mode, .. } if mode == "full"));
        assert!(T::try_parse_from(["t", "up", "--relay", "https://x/", "--no-relay"]).is_err());
        let t = T::try_parse_from(["t", "up"]).unwrap();
        assert!(
            matches!(
                t.c,
                TunnelCmd::Up {
                    no_ssh: false,
                    ssh_port: 22,
                    ..
                }
            ),
            "ssh stream on by default"
        );
        assert!(
            matches!(t.c, TunnelCmd::Up { no_mdns: false, .. }),
            "mDNS on by default"
        );
        let t = T::try_parse_from(["t", "up", "--no-relay", "--no-mdns"]).unwrap();
        assert!(matches!(
            t.c,
            TunnelCmd::Up {
                no_mdns: true,
                no_relay: true,
                ..
            }
        ));
        for c in [
            &["t", "join", "jgt1x"][..],
            &["t", "connect", "box", "--ssh"],
        ] {
            let mut argv = c.to_vec();
            argv.push("--no-mdns");
            let t = T::try_parse_from(argv).unwrap();
            assert!(matches!(
                t.c,
                TunnelCmd::Join { no_mdns: true, .. } | TunnelCmd::Connect { no_mdns: true, .. }
            ));
        }
        let t = T::try_parse_from(["t", "up", "--ssh"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { no_ssh: false, .. }));
        assert!(T::try_parse_from(["t", "up", "--no-ssh", "--ssh-port", "2"]).is_err());
        let t = T::try_parse_from(["t", "connect", "box", "--ssh"]).unwrap();
        assert!(
            matches!(t.c, TunnelCmd::Connect { ref machine, ssh: true, .. } if machine == "box")
        );
        let t = T::try_parse_from(["t", "connect", "box", "--operator"]).unwrap();
        assert!(matches!(
            t.c,
            TunnelCmd::Connect {
                operator: true,
                ssh: false,
                ..
            }
        ));
        assert!(T::try_parse_from(["t", "connect", "box", "--ssh", "--operator"]).is_err());
        let t = T::try_parse_from(["t", "up", "--lite"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { lite: Some(ref l), .. } if l == LITE_LAN));
        let t = T::try_parse_from(["t", "up", "--lite", "--no-ssh"]).unwrap();
        assert!(
            matches!(t.c, TunnelCmd::Up { lite: Some(ref l), no_ssh: true, .. } if l == LITE_LAN)
        );
        let t = T::try_parse_from(["t", "up", "--lite", "10.0.0.2:9000"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { lite: Some(ref l), .. } if l == "10.0.0.2:9000"));
        let t = T::try_parse_from(["t", "up"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { lite: None, .. }));
        let t = T::try_parse_from(["t", "pair", "--lite"]).unwrap();
        assert!(matches!(
            t.c,
            TunnelCmd::Pair {
                lite: true,
                no_qr: false,
                ..
            }
        ));
        let t = T::try_parse_from(["t", "pair", "--no-qr"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Pair { no_qr: true, .. }));
        let t = T::try_parse_from(["t", "up", "--project", "/a", "--project", "/b"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { ref project, .. } if project.len() == 2));
        let t = T::try_parse_from(["t", "up", "--session", "a", "--session", "b"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Up { ref session, .. } if session == &["a", "b"]));
        assert_eq!(session_names(&["a".into(), "a".into()]).unwrap(), ["a"]);
        for bad in ["", "-x", "a/b", "a b", ".."] {
            assert!(session_names(&[bad.into()]).is_err(), "{bad:?}");
        }
        assert!(scope_warning(true).contains("--no-ssh"));
        assert_eq!(
            scope_text(&json!({"sessions": ["w"], "projects": ["/p"]})),
            "sessions w; projects /p"
        );
        let t = T::try_parse_from(["t", "join", "jgt1x", "--ssh-config"]).unwrap();
        assert!(matches!(
            t.c,
            TunnelCmd::Join {
                ssh_config: true,
                ..
            }
        ));
        let t = T::try_parse_from(["t", "mode", "laptop", "read-only"]).unwrap();
        assert!(matches!(t.c, TunnelCmd::Mode { .. }));
        let t = T::try_parse_from(["t", "ssh-shim", "-C", "-T", "box", "jonggrang", "--version"])
            .unwrap();
        assert!(
            matches!(t.c, TunnelCmd::SshShim { ref args } if args == &["-C", "-T", "box", "jonggrang", "--version"])
        );
    }
}

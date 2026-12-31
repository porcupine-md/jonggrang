//! The client side of `jonggrang tunnel ssh-shim`: an ssh-compatible
//! program that candi's remote attach runs instead of `ssh` for a machine
//! reached over the tunnel (docs/tunnel.md "The ssh-compatible shim").
//!
//! - [`parse_ssh_args`]: exactly the argv subset candi builds
//!   (`[-C] [-F f] [-S ctl] [-o K=V]… [-T] [-n] host command…`, plus `-G`
//!   and `-O`); anything else is refused, so a new ssh use shows up in tests.
//! - [`command_request`]: the remote command line as an exec request. A
//!   plain `jonggrang …` (or `<path>/jonggrang …`, optionally after `exec`)
//!   becomes argv, so a `control` device may run it; anything that needs a
//!   shell becomes `sh -c` (mode `full` only).
//! - [`resolve_machine`], [`exec`]: dial the saved machine and relay stdin,
//!   stdout, stderr and the exit status (255 for a transport failure, as
//!   ssh does), with errors that name the cause.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use iroh::endpoint::{ConnectionError, VarInt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::daemon::{CLOSE_MODE_CHANGED, CLOSE_REFUSED, CLOSE_REVOKED, CLOSE_SHUTDOWN};
use crate::mode::ExecRequest;
use crate::store::{Machine, Machines};
use crate::{wire, StreamKind, Ticket, Tunnel};

/// ssh's exit status for a connection failure.
pub const EXIT_TRANSPORT: i32 = 255;

/// `-o` options candi passes; accepted and ignored (QUIC keep-alive and
/// idle timeouts stand in for them).
const IGNORED_OPTIONS: &[&str] = &[
    "batchmode",
    "numberofpasswordprompts",
    "stricthostkeychecking",
    "connecttimeout",
    "connectionattempts",
    "serveraliveinterval",
    "serveralivecountmax",
    "controlmaster",
    "controlpersist",
    "controlpath",
    "forwardagent",
    "forwardx11",
    "proxycommand",
    "userknownhostsfile",
    "loglevel",
    "streamlocalbindunlink",
    "exitonforwardfailure",
    "compression",
];

/// What one shim invocation asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShimCall {
    /// Run `command` on `host` (`stdin_null`: `-n`).
    Exec {
        host: String,
        command: String,
        stdin_null: bool,
    },
    /// `-G host`: print the effective config (candi reads `controlpath`).
    Config {
        host: String,
        control: Option<String>,
    },
    /// `-O check|exit|stop host`: the control master; the tunnel has none,
    /// so this is a no-op that succeeds.
    Control { op: String, host: String },
}

/// Parses an ssh argv (without the program name).
pub fn parse_ssh_args(args: &[String]) -> Result<ShimCall> {
    let mut control = None;
    let mut stdin_null = false;
    let mut print_config = false;
    let mut control_op = None;
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if !a.starts_with('-') || a == "-" {
            break;
        }
        if a == "--" {
            i += 1;
            break;
        }
        let mut value = |name: &str| -> Result<String> {
            i += 1;
            args.get(i)
                .cloned()
                .ok_or_else(|| anyhow!("ssh-shim: {name} needs a value"))
        };
        match a {
            "-C" | "-T" | "-q" => {}
            "-n" => stdin_null = true,
            "-G" => print_config = true,
            "-F" => {
                value("-F")?;
            }
            "-S" => control = Some(value("-S")?),
            "-O" => control_op = Some(value("-O")?),
            "-o" => check_option(&value("-o")?)?,
            _ if a.starts_with("-o") => check_option(a.trim_start_matches("-o"))?,
            _ if a.starts_with("-F") => {}
            _ if a.starts_with("-S") => control = a.strip_prefix("-S").map(str::to_string),
            _ => bail!("ssh-shim: unsupported ssh option {a:?} (the tunnel accepts only the options candi's remote attach uses)"),
        }
        i += 1;
    }
    let host = args
        .get(i)
        .cloned()
        .ok_or_else(|| anyhow!("ssh-shim: no host given"))?;
    let rest = &args[i + 1..];
    if print_config {
        return Ok(ShimCall::Config { host, control });
    }
    if let Some(op) = control_op {
        return match op.as_str() {
            "check" | "exit" | "stop" => Ok(ShimCall::Control { op, host }),
            _ => bail!("ssh-shim: -O {op} is not supported over the tunnel yet"),
        };
    }
    if rest.is_empty() {
        bail!("ssh-shim: no remote command (interactive shells are not supported over the tunnel)");
    }
    // ssh joins the remaining words with spaces and hands them to the shell.
    Ok(ShimCall::Exec {
        host,
        command: rest.join(" "),
        stdin_null,
    })
}

fn check_option(kv: &str) -> Result<()> {
    let key = kv
        .split(['=', ' '])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if IGNORED_OPTIONS.contains(&key.as_str()) {
        Ok(())
    } else {
        bail!("ssh-shim: unsupported ssh option -o {kv}")
    }
}

/// Splits a POSIX command line into words when it needs no shell: only
/// quoting ('…', "…" without `$`/backquote, backslash); `None` for any
/// other shell syntax (operators, expansions, globs, newlines).
pub fn split_simple(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut cur = String::new();
    let mut in_word = false;
    let mut chars = command.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            ' ' | '\t' => {
                if in_word {
                    words.push(std::mem::take(&mut cur));
                    in_word = false;
                }
            }
            '\'' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '\'' => break,
                        c => cur.push(c),
                    }
                }
            }
            '"' => {
                in_word = true;
                loop {
                    match chars.next()? {
                        '"' => break,
                        '$' | '`' => return None,
                        '\\' => match chars.next()? {
                            c @ ('"' | '\\') => cur.push(c),
                            c => {
                                cur.push('\\');
                                cur.push(c);
                            }
                        },
                        c => cur.push(c),
                    }
                }
            }
            '\\' => {
                in_word = true;
                match chars.next()? {
                    '\n' => return None,
                    c => cur.push(c),
                }
            }
            '\n' | ';' | '&' | '|' | '<' | '>' | '(' | ')' | '$' | '`' | '*' | '?' | '[' | '#'
            | '~' | '{' | '}' => return None,
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        words.push(cur);
    }
    Some(words)
}

/// The pseudo-command candi's drop upload sends over the tunnel:
/// `jonggrang-drop dir` ([`ExecRequest::DropDir`]) and `jonggrang-drop put
/// <path>` ([`ExecRequest::DropPut`]), handled by the daemon itself.
pub const DROP_COMMAND: &str = "jonggrang-drop";

/// The exec request for an ssh remote command line.
pub fn command_request(command: &str) -> ExecRequest {
    if let Some(mut words) = split_simple(command) {
        if words.first().map(String::as_str) == Some("exec") {
            words.remove(0);
        }
        // candi's drop upload over the tunnel (no shell on the host).
        match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [DROP_COMMAND, "dir"] => return ExecRequest::DropDir,
            [DROP_COMMAND, "put", path] => return ExecRequest::DropPut(path.to_string()),
            _ => {}
        }
        if let Some(first) = words.first() {
            let base = first.rsplit('/').next().unwrap_or(first);
            if base == "jonggrang" {
                words[0] = "jonggrang".into();
                return ExecRequest::Argv(words);
            }
        }
    }
    ExecRequest::Shell(command.to_string())
}

/// Finds a saved tunnel machine by name, host id (or a unique prefix of 6+
/// characters) or ticket; a bare ticket that is not saved works too.
pub fn resolve_machine(machines: &Machines, host: &str) -> Result<(Option<Machine>, Ticket)> {
    if let Some(m) = machines.machines.iter().find(|m| {
        m.is_lite()
            && (m.name == host || m.id == host || (host.len() >= 6 && m.id.starts_with(host)))
    }) {
        bail!(
            "{} is reached over the lite transport ({}), which serves only the operator stream: \
             use `jonggrang tunnel connect {} --operator`",
            m.name,
            m.ticket,
            m.name
        );
    }
    if let Some(m) = machines
        .machines
        .iter()
        .find(|m| m.name == host || m.id == host || m.ticket == host)
    {
        return Ok((Some(m.clone()), Ticket::decode(&m.ticket)?));
    }
    if host.len() >= 6 {
        let hits: Vec<&Machine> = machines
            .machines
            .iter()
            .filter(|m| m.id.starts_with(host))
            .collect();
        if hits.len() == 1 {
            return Ok((Some(hits[0].clone()), Ticket::decode(&hits[0].ticket)?));
        }
    }
    if host.starts_with(crate::TICKET_PREFIX) {
        return Ok((None, Ticket::decode(host)?));
    }
    bail!("{host:?} is not a saved tunnel machine (see `jonggrang tunnel machines`; pair with `jonggrang tunnel join <ticket>`)")
}

/// How to reach a saved machine: over iroh (with the host's lite addresses
/// as a fallback, if it has any), or over lite only.
#[derive(Debug, Clone)]
pub enum Route {
    Iroh { ticket: Ticket, lite: Vec<String> },
    Lite { host: [u8; 32], addrs: Vec<String> },
}

/// As [`resolve_machine`], for any transport: a machine paired over lite
/// (`transport: "lite"`, e.g. by the SDK) gives [`Route::Lite`].
pub fn resolve_route(machines: &Machines, host: &str) -> Result<(Option<Machine>, Route)> {
    let found = machines
        .machines
        .iter()
        .find(|m| m.name == host || m.id == host || m.ticket == host)
        .cloned()
        .or_else(|| {
            let hits: Vec<&Machine> = machines
                .machines
                .iter()
                .filter(|m| host.len() >= 6 && m.id.starts_with(host))
                .collect();
            (hits.len() == 1).then(|| hits[0].clone())
        });
    let Some(m) = found else {
        let (m, ticket) = resolve_machine(machines, host)?;
        return Ok((
            m,
            Route::Iroh {
                ticket,
                lite: Vec::new(),
            },
        ));
    };
    let route = if m.is_lite() {
        Route::Lite {
            host: lite_host(&m.id)?,
            addrs: m.lite_addrs(),
        }
    } else {
        Route::Iroh {
            ticket: Ticket::decode(&m.ticket)?,
            lite: m.lite.clone(),
        }
    };
    Ok((Some(m), route))
}

/// A host id (an iroh endpoint id) as the lite host key.
pub fn lite_host(id: &str) -> Result<[u8; 32]> {
    let k: iroh::EndpointId = id
        .trim()
        .parse()
        .map_err(|e| anyhow!("host id {id:?}: {e}"))?;
    Ok(*k.as_bytes())
}

/// A lite address (`HOST:PORT` or `ws://HOST:PORT/jonggrang-lite/1`) as a
/// socket address and whether it is WebSocket.
pub async fn lite_socket(addr: &str) -> Result<(std::net::SocketAddr, bool)> {
    let a = addr.trim();
    let (hp, ws) = match a.strip_prefix("ws://") {
        Some(rest) => (rest.split('/').next().unwrap_or(""), true),
        None => (a, false),
    };
    let sa = tokio::net::lookup_host(hp)
        .await
        .map_err(|e| anyhow!("lite address {a:?}: {e}"))?
        .next()
        .ok_or_else(|| anyhow!("lite address {a:?} resolves to nothing"))?;
    Ok((sa, ws))
}

/// Dials the lite host `host` on the first of `addrs` that answers, for
/// stream `kind` (lite serves operator, pair, term and pane), with the
/// stream header written. `seed`: this device's key bytes.
pub async fn dial_lite(
    addrs: &[String],
    seed: &[u8; 32],
    host: &[u8; 32],
    kind: StreamKind,
) -> Result<tokio::io::DuplexStream> {
    let mut last = anyhow!("the machine has no lite address");
    for a in addrs {
        let (sa, ws) = match lite_socket(a).await {
            Ok(x) => x,
            Err(e) => {
                last = e;
                continue;
            }
        };
        let dial = crate::lite::dial_stream_on(sa, ws, seed, host, kind.alpn());
        match tokio::time::timeout(DIAL_TIMEOUT, dial).await {
            Ok(Ok(mut s)) => {
                s.write_all(crate::STREAM_HEADER).await?;
                return Ok(s);
            }
            // Not reachable there: try the next address.
            Ok(Err(e)) if e.downcast_ref::<std::io::Error>().is_some() => {
                last = anyhow!("lite {a}: {e}");
            }
            // The host answered and refused.
            Ok(Err(e)) => return Err(anyhow!("lite {a}: the host refused: {e}")),
            Err(_) => last = anyhow!("lite {a}: timed out"),
        }
    }
    Err(last)
}

/// [`proxy_kind`] over a lite stream from [`dial_lite`]. Lite has no
/// half-close: the end of `input` ends the connection.
pub async fn proxy_lite<R, W>(
    stream: tokio::io::DuplexStream,
    kind: StreamKind,
    mut input: R,
    mut output: W,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    let (mut recv, mut send) = tokio::io::split(stream);
    let up = tokio::spawn(async move {
        let _ = tokio::io::copy(&mut input, &mut send).await;
        let _ = send.shutdown().await;
    });
    let r = tokio::io::copy(&mut recv, &mut output)
        .await
        .map(|_| ())
        .map_err(|e| anyhow!("the {kind} stream broke: {e}"));
    let _ = output.flush().await;
    up.abort();
    r
}

/// The text for a connection the host closed.
pub fn describe_close(e: &ConnectionError) -> String {
    if let ConnectionError::ApplicationClosed(c) = e {
        let reason = String::from_utf8_lossy(&c.reason).into_owned();
        let code = c.error_code;
        let what = if code == VarInt::from_u32(CLOSE_REFUSED) {
            "the host refused this device"
        } else if code == VarInt::from_u32(CLOSE_REVOKED) {
            "this device was revoked on the host"
        } else if code == VarInt::from_u32(CLOSE_MODE_CHANGED) {
            "this device's mode changed on the host; reconnect"
        } else if code == VarInt::from_u32(CLOSE_SHUTDOWN) {
            "the host's tunnel daemon shut down"
        } else {
            "the host closed the connection"
        };
        return if reason.is_empty() {
            what.to_string()
        } else {
            format!("{what}: {reason}")
        };
    }
    format!("tunnel connection lost: {e}")
}

/// How long a dial may take before the shim says the host is unreachable.
pub const DIAL_TIMEOUT: Duration = Duration::from_secs(20);
/// How long the client waits for its relay before calling it unreachable.
pub const RELAY_TIMEOUT: Duration = Duration::from_secs(8);

/// Dials `ticket` on the exec ALPN, with errors that name the cause.
pub async fn dial(t: &Tunnel, ticket: &Ticket) -> Result<iroh::endpoint::Connection> {
    dial_kind(t, ticket, StreamKind::Exec).await
}

/// Dials `ticket` on `kind`'s ALPN, with errors that name the cause.
pub async fn dial_kind(
    t: &Tunnel,
    ticket: &Ticket,
    kind: StreamKind,
) -> Result<iroh::endpoint::Connection> {
    let relayed = ticket.addr.relay_urls().next().is_some();
    let direct = ticket.addr.ip_addrs().next().is_some();
    let connect = t.endpoint().connect(ticket.addr.clone(), kind.alpn());
    match tokio::time::timeout(DIAL_TIMEOUT, connect).await {
        Ok(Ok(c)) => Ok(c),
        Ok(Err(e)) => bail!("{}", dial_failure(t, relayed, direct, &e.to_string()).await),
        Err(_) => bail!("{}", dial_failure(t, relayed, direct, "timed out").await),
    }
}

async fn dial_failure(t: &Tunnel, relayed: bool, direct: bool, err: &str) -> String {
    if err.contains("refused") || err.contains("closed by peer") {
        return format!("the host refused the connection: {err}");
    }
    if relayed && !direct {
        let online = tokio::time::timeout(RELAY_TIMEOUT, t.online())
            .await
            .is_ok();
        if !online {
            return format!(
                "the relay is unreachable from this machine, so the host cannot be dialed ({err})"
            );
        }
    }
    format!(
        "the host did not answer: is its tunnel daemon running (`jonggrang tunnel up`)? ({err})"
    )
}

/// Runs `req` on the host over `conn`: stdin (unless `stdin_null`) goes up,
/// stdout and stderr come down as they arrive. Returns the exit status.
pub async fn exec(
    conn: iroh::endpoint::Connection,
    req: &ExecRequest,
    stdin_null: bool,
) -> Result<i32> {
    let mut s = Tunnel::open_on(conn.clone(), StreamKind::Exec).await?;
    wire::write_json(&mut s.send, req).await?;
    let mut send = s.send;
    let up = tokio::spawn(async move {
        if !stdin_null {
            let mut stdin = tokio::io::stdin();
            let mut buf = vec![0u8; 32 * 1024];
            loop {
                match stdin.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if send.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                }
            }
        }
        let _ = send.finish();
    });
    let mut out = tokio::io::stdout();
    let mut err = tokio::io::stderr();
    let mut recv = s.recv;
    let result = loop {
        match wire::read_frame(&mut recv).await {
            Ok(Some((wire::TAG_STDOUT, d))) => {
                out.write_all(&d).await?;
                out.flush().await?;
            }
            Ok(Some((wire::TAG_STDERR, d))) => {
                err.write_all(&d).await?;
                err.flush().await?;
            }
            Ok(Some((wire::TAG_EXIT, d))) if d.len() == 4 => {
                break Ok(i32::from_be_bytes([d[0], d[1], d[2], d[3]]));
            }
            Ok(Some((wire::TAG_ERROR, d))) => {
                break Err(anyhow!(
                    "the host refused the command (this device's mode is too low for it): {}",
                    String::from_utf8_lossy(&d)
                ));
            }
            Ok(Some((tag, _))) => break Err(anyhow!("unknown exec frame {tag}")),
            Ok(None) => break Err(anyhow!("the host ended the command without an exit status")),
            Err(e) => {
                break Err(match conn.close_reason() {
                    Some(c) => anyhow!("{}", describe_close(&c)),
                    None => e,
                })
            }
        }
    };
    up.abort();
    result
}

/// `tunnel connect --ssh` (an ssh `ProxyCommand`): opens the ssh stream on
/// `conn` and pipes `input` up and the host's sshd bytes down to `output`
/// until both sides end. A refusal (mode not `full`, ssh off on the host)
/// comes back as an error naming the reason.
pub async fn proxy<R, W>(conn: iroh::endpoint::Connection, input: R, output: W) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    proxy_kind(conn, StreamKind::Ssh, input, output).await
}

/// [`proxy`] for any raw-bytes stream kind: `ssh`, or `operator`
/// (`tunnel connect --operator`: newline-delimited JSON-RPC).
pub async fn proxy_kind<R, W>(
    conn: iroh::endpoint::Connection,
    kind: StreamKind,
    mut input: R,
    mut output: W,
) -> Result<()>
where
    R: tokio::io::AsyncRead + Unpin + Send + 'static,
    W: tokio::io::AsyncWrite + Unpin,
{
    let closed = |e: anyhow::Error| match conn.close_reason() {
        Some(c) => anyhow!("{}", describe_close(&c)),
        None => e,
    };
    let s = Tunnel::open_on(conn.clone(), kind).await.map_err(closed)?;
    let mut send = s.send;
    let up = tokio::spawn(async move {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match input.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if send.write_all(&buf[..n]).await.is_err() {
                        return;
                    }
                }
            }
        }
        let _ = send.finish();
    });
    let mut recv = s.recv;
    let mut buf = vec![0u8; 32 * 1024];
    let mut got_any = false;
    let result = loop {
        match recv.read(&mut buf).await {
            Ok(Some(0)) => continue,
            Ok(Some(n)) => {
                got_any = true;
                if let Err(e) = output.write_all(&buf[..n]).await {
                    break Err(anyhow!("writing to the {kind} client: {e}"));
                }
                let _ = output.flush().await;
            }
            Ok(None) => break Ok(()),
            Err(e) => {
                break Err(match conn.close_reason() {
                    Some(c) => anyhow!("{}", describe_close(&c)),
                    None if got_any => anyhow!("the {kind} stream broke: {e}"),
                    None => anyhow!("the host closed the {kind} stream: {e}"),
                })
            }
        }
    };
    let _ = output.flush().await;
    up.abort();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    fn argv(a: &[&str]) -> ExecRequest {
        ExecRequest::Argv(v(a))
    }

    /// The argv candi's attach builds (docs/tunnel.md "How remote attach
    /// uses ssh today") maps to an exec; anything else is refused.
    #[test]
    fn shim_argv_mapping() {
        let exec = |host: &str, cmd: &str, n: bool| ShimCall::Exec {
            host: host.into(),
            command: cmd.into(),
            stdin_null: n,
        };
        // The attach bridge with the managed config and noninteractive options.
        let bridge = parse_ssh_args(&v(&[
            "-C",
            "-F",
            "/tmp/cfg",
            "-S",
            "/tmp/ctl",
            "-o",
            "ControlMaster=auto",
            "-o",
            "ControlPersist=600",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ForwardX11=no",
            "-o",
            "BatchMode=yes",
            "-oConnectTimeout=10",
            "-T",
            "box",
            "jonggrang runtime remote-client-bridge",
        ]))
        .unwrap();
        assert_eq!(
            bridge,
            exec("box", "jonggrang runtime remote-client-bridge", false)
        );
        // `-n` and a split command.
        assert_eq!(
            parse_ssh_args(&v(&["-T", "box", "-n", "x"])).unwrap(),
            exec("box", "-n x", false),
            "flags after the host are the command"
        );
        assert_eq!(
            parse_ssh_args(&v(&["-n", "-T", "box", "jonggrang", "--version"])).unwrap(),
            exec("box", "jonggrang --version", true)
        );
        assert_eq!(
            parse_ssh_args(&v(&["-G", "box"])).unwrap(),
            ShimCall::Config {
                host: "box".into(),
                control: None
            }
        );
        assert_eq!(
            parse_ssh_args(&v(&["-S", "/c", "-O", "stop", "box"])).unwrap(),
            ShimCall::Control {
                op: "stop".into(),
                host: "box".into()
            }
        );
        for bad in [
            &["-L", "1:2:3", "box", "x"][..],
            &["-R", "a:b", "box", "x"],
            &["-o", "ProxyJump=evil", "box", "x"],
            &["-A", "box", "x"],
            &["box"],
            &[],
            &["-F"],
            &["-O", "forward", "box"],
        ] {
            assert!(parse_ssh_args(&v(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn shim_maps_drop_commands() {
        assert_eq!(command_request("jonggrang-drop dir"), ExecRequest::DropDir);
        assert_eq!(
            command_request("jonggrang-drop put '/run/d/x.png'"),
            ExecRequest::DropPut("/run/d/x.png".into())
        );
        assert!(matches!(
            command_request("jonggrang-drop put a b"),
            ExecRequest::Shell(_)
        ));
    }

    #[test]
    fn shim_command_mapping() {
        assert_eq!(
            command_request("jonggrang runtime --session s remote-client-bridge"),
            argv(&[
                "jonggrang",
                "runtime",
                "--session",
                "s",
                "remote-client-bridge"
            ])
        );
        assert_eq!(
            command_request("exec '/home/me/.local/bin/jonggrang' runtime status client --json"),
            argv(&["jonggrang", "runtime", "status", "client", "--json"])
        );
        assert_eq!(
            command_request(r#"jonggrang runtime --session "a b" x"#),
            argv(&["jonggrang", "runtime", "--session", "a b", "x"])
        );
        for shell in [
            "exit",
            "uname -sm",
            "\"$HOME/.local/bin/jonggrang\" runtime x",
            "test -x a && b",
            "printf '\\n%s\\n' marker\nexec jonggrang runtime x",
            "cat > '/tmp/x'",
            "/bin/sh -s; echo",
            "echo *",
        ] {
            assert_eq!(
                command_request(shell),
                ExecRequest::Shell(shell.into()),
                "{shell}"
            );
        }
        assert_eq!(split_simple("a 'b c' d\\ e"), Some(v(&["a", "b c", "d e"])));
        assert_eq!(split_simple("'open"), None);
    }

    #[test]
    fn routes_for_lite_and_iroh_machines() {
        let key = iroh::SecretKey::generate();
        let t = Ticket::new(iroh::EndpointAddr::new(key.public()));
        let id = key.public().to_string();
        let m = |name: &str, ticket: String, transport: &str, lite: Vec<String>| Machine {
            name: name.into(),
            id: id.clone(),
            ticket,
            mode: crate::mode::Mode::Control,
            added: 1,
            expires: None,
            transport: transport.into(),
            lite,
        };
        let ms = Machines {
            machines: vec![m(
                "box",
                t.encode(),
                "iroh",
                vec!["192.168.1.5:7394".into()],
            )],
        };
        let (_, r) = resolve_route(&ms, "box").unwrap();
        assert!(
            matches!(&r, Route::Iroh { ticket, lite } if *ticket == t && lite == &["192.168.1.5:7394"]),
            "{r:?}"
        );
        // Old machines.json entries (no transport, no lite) still parse.
        let old: Machines = serde_json::from_str(&format!(
            r#"{{"machines":[{{"name":"a","id":"{id}","ticket":"{}","mode":"control","added":1}}]}}"#,
            t.encode()
        ))
        .unwrap();
        assert_eq!(old.machines[0].transport, "iroh");
        assert!(old.machines[0].lite.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("lite"));

        let ms = Machines {
            machines: vec![m("esp", "10.0.0.2:7394".into(), "lite", vec![])],
        };
        let (_, r) = resolve_route(&ms, "esp").unwrap();
        assert!(
            matches!(&r, Route::Lite { host, addrs } if host == key.public().as_bytes() && addrs == &["10.0.0.2:7394"]),
            "{r:?}"
        );
        let e = resolve_machine(&ms, "esp").unwrap_err().to_string();
        assert!(e.contains("--operator"), "{e}");
    }

    #[tokio::test]
    async fn lite_addresses_resolve_and_dial_lite_moves_on_while_unreachable() {
        assert_eq!(
            lite_socket("127.0.0.1:7394").await.unwrap(),
            ("127.0.0.1:7394".parse().unwrap(), false)
        );
        assert_eq!(
            lite_socket("ws://127.0.0.1:7394/jonggrang-lite/1")
                .await
                .unwrap(),
            ("127.0.0.1:7394".parse().unwrap(), true)
        );
        assert!(lite_socket("nope").await.is_err());

        use crate::daemon::{Daemon, DaemonConfig};
        let tmp = tempfile::tempdir().unwrap();
        let mut cfg = DaemonConfig::new(crate::store::TunnelDir::new(tmp.path().join("tunnel")));
        cfg.relay = crate::Relay::Disabled;
        cfg.address_lookup = false;
        cfg.mdns = false;
        cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
        cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
        let d = Daemon::start(cfg).await.unwrap();
        let host = lite_host(&d.id().to_string()).unwrap();
        let addr = d.lite_addrs()[0];
        let seed = iroh::SecretKey::generate().to_bytes();
        // An unreachable address, then the host over WebSocket: the host
        // answers and refuses this unpaired device.
        let addrs = vec![
            "127.0.0.1:1".to_string(),
            format!("ws://{addr}/jonggrang-lite/1"),
        ];
        let s = dial_lite(&addrs, &seed, &host, StreamKind::Operator).await;
        match s {
            Err(e) => assert!(e.to_string().contains("refused"), "{e:#}"),
            Ok(s) => {
                // The refusal may come as the stream ending instead.
                let (mut r, _w) = tokio::io::split(s);
                let mut buf = Vec::new();
                let _ = r.read_to_end(&mut buf).await;
                assert!(buf.is_empty());
            }
        }
        let e = dial_lite(&addrs[..1], &seed, &host, StreamKind::Operator)
            .await
            .unwrap_err();
        assert!(e.to_string().contains("127.0.0.1:1"), "{e:#}");
        d.shutdown().await;
    }

    #[test]
    fn shim_resolves_saved_machines() {
        let key = iroh::SecretKey::generate();
        let t = Ticket::new(iroh::EndpointAddr::new(key.public()));
        let id = key.public().to_string();
        let ms = Machines {
            machines: vec![Machine {
                name: "box".into(),
                id: id.clone(),
                ticket: t.encode(),
                mode: crate::mode::Mode::Control,
                added: 1,
                expires: None,
                transport: "iroh".into(),
                lite: Vec::new(),
            }],
        };
        for q in ["box", id.as_str(), &id[..8], t.encode().as_str()] {
            let (m, got) = resolve_machine(&ms, q).unwrap();
            assert_eq!(m.unwrap().name, "box");
            assert_eq!(got, t);
        }
        assert!(resolve_machine(&ms, "nope").is_err());
        assert!(resolve_machine(&ms, "abc").is_err());
        let other = Ticket::new(iroh::EndpointAddr::new(
            iroh::SecretKey::generate().public(),
        ));
        let (m, got) = resolve_machine(&ms, &other.encode()).unwrap();
        assert!(m.is_none());
        assert_eq!(got, other);
    }
}

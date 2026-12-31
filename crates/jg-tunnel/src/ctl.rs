//! The daemon's control socket, `tunnel/ctl.sock` (`0600` in the `0700`
//! tunnel dir): how `tunnel status`, `pair`, `revoke`, `mode` and `down`
//! reach a running daemon. One JSON line per request:
//!
//! - `{"op":"status"}` → [`crate::daemon::Status`]
//! - `{"op":"reload"}` → `{"ok":true}`: re-read `devices.json` now (closes
//!   revoked, expired or re-moded devices' connections)
//! - `{"op":"stop"}` → `{"ok":true}`, then the daemon exits
//! - `{"op":"pair","mode":M,"expires":secs|null,"ttl":secs}` →
//!   `{"code":C,"ticket":T,"ttl":secs}`, then for the request that gives
//!   the code `{"request":{"device","name","mode","expires"}}`, answered
//!   by the client with `{"approve":bool,"reason":R}`; or `{"closed":why}`
//!   when the offer ends first. Closing the socket cancels the offer. When
//!   the daemon serves lite (`--lite`) the first answer also carries
//!   `"host_id"` (hex) and `"lite"` (the addresses a lite device dials), so
//!   an iroh pairing URI can name them too; `"lite":true` is refused when
//!   the daemon runs without `--lite`.
//!
//! - `{"op":"reload"}` also re-reads `peers.json`; the peer ops
//!   (`peers`, `peer_invite`, `peer_add`) are in [`peers`].
//!
//! Errors: `{"error":"…"}`.

use std::io::{BufRead, BufReader as StdBufReader, Write};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::Path;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};

use crate::daemon::{Answer, Daemon, DaemonConfig};
use crate::mode::Mode;

mod peers;

/// Is a daemon listening on `path`?
pub fn running(path: &Path) -> bool {
    StdUnixStream::connect(path).is_ok()
}

/// Binds the control socket at `path` (refused while a daemon answers
/// there; a stale socket file is replaced).
pub fn bind(path: &Path) -> Result<UnixListener> {
    if running(path) {
        bail!("a tunnel daemon is already running ({})", path.display());
    }
    let _ = std::fs::remove_file(path);
    let l = UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    crate::store::set_mode(path, 0o600)?;
    Ok(l)
}

/// Serves `listener` for `d` until the daemon stops.
pub async fn serve(d: Daemon, listener: UnixListener) {
    loop {
        tokio::select! {
            r = listener.accept() => {
                let Ok((s, _)) = r else { continue };
                let d = d.clone();
                tokio::spawn(async move { let _ = handle(d, s).await; });
            }
            _ = d.stopped() => return,
        }
    }
}

async fn send(w: &mut tokio::net::unix::OwnedWriteHalf, v: &Value) -> Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line).await?;
    Ok(())
}

async fn handle(d: Daemon, s: UnixStream) -> Result<()> {
    let (r, mut w) = s.into_split();
    let mut r = BufReader::new(r);
    let mut line = String::new();
    if r.read_line(&mut line).await? == 0 {
        return Ok(());
    }
    let req: Value = serde_json::from_str(&line)?;
    match req["op"].as_str().unwrap_or("") {
        "status" => send(&mut w, &serde_json::to_value(d.status())?).await,
        "reload" => match d.reload().and_then(|()| d.reload_peers()) {
            Ok(()) => send(&mut w, &json!({"ok": true})).await,
            Err(e) => send(&mut w, &json!({"error": format!("{e:#}")})).await,
        },
        "stop" => {
            send(&mut w, &json!({"ok": true})).await?;
            d.shutdown().await;
            Ok(())
        }
        "pair" => {
            let mode: Mode = match req["mode"].as_str().unwrap_or("control").parse() {
                Ok(m) => m,
                Err(e) => return send(&mut w, &json!({"error": e.to_string()})).await,
            };
            let expires = req["expires"].as_u64();
            let lite = req["lite"].as_bool() == Some(true);
            let lite_addrs = d.lite_dial_addrs();
            if lite && lite_addrs.is_empty() {
                return send(
                    &mut w,
                    &json!({"error": "the tunnel daemon runs without the lite transport; restart it with `jonggrang tunnel up --lite`"}),
                )
                .await;
            }
            let ttl = Duration::from_secs(req["ttl"].as_u64().unwrap_or(600));
            let mut offer = d.offer_pair(mode, expires, ttl);
            let mut first =
                json!({"code": offer.code, "ticket": offer.ticket.encode(), "ttl": ttl.as_secs()});
            if !lite_addrs.is_empty() {
                first["host_id"] = json!(d.id().to_string());
                first["lite"] = json!(lite_addrs.iter().map(|a| a.to_string()).collect::<Vec<_>>());
            }
            send(&mut w, &first).await?;
            let id = offer.id;
            let result = async {
                let mut line = String::new();
                let approval = tokio::select! {
                    a = offer.requests.recv() => a,
                    _ = tokio::time::sleep(ttl) => {
                        send(&mut w, &json!({"closed": "the pairing code expired"})).await?;
                        return Ok(());
                    }
                    n = r.read_line(&mut line) => {
                        // The client went away (or spoke out of turn): cancel.
                        let _ = n;
                        return Ok(());
                    }
                };
                let Some(approval) = approval else {
                    send(
                        &mut w,
                        &json!({"closed": "pairing closed after too many wrong codes"}),
                    )
                    .await?;
                    return Ok(());
                };
                send(
                    &mut w,
                    &json!({"request": {
                        "device": approval.device,
                        "name": approval.name,
                        "mode": approval.mode,
                        "expires": approval.expires,
                    }}),
                )
                .await?;
                line.clear();
                let answer = match r.read_line(&mut line).await {
                    Ok(n) if n > 0 => {
                        let v: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
                        if v["approve"].as_bool() == Some(true) {
                            Answer::Approve
                        } else {
                            Answer::Deny(
                                v["reason"]
                                    .as_str()
                                    .unwrap_or("denied by the host")
                                    .to_string(),
                            )
                        }
                    }
                    _ => Answer::Deny("nobody on the host to approve the pairing".into()),
                };
                approval.answer(answer);
                anyhow::Ok(())
            }
            .await;
            d.cancel_offer(id);
            result
        }
        "peers" => peers::list(&d, &mut w).await,
        "peer_board" => peers::board(&d, &req, &mut w).await,
        "peer_invite" => peers::invite(&d, &req, &mut r, &mut w).await,
        "peer_add" => peers::add(&d, &req, &mut r, &mut w).await,
        other => send(&mut w, &json!({"error": format!("unknown op {other:?}")})).await,
    }
}

/// One request, one answer (blocking; for the CLI).
pub fn request(path: &Path, req: &Value) -> Result<Value> {
    let mut c = Client::connect(path)?;
    c.send(req)?;
    let v = c
        .recv()?
        .ok_or_else(|| anyhow!("the tunnel daemon closed the control socket"))?;
    if let Some(e) = v.get("error").and_then(Value::as_str) {
        bail!("{e}");
    }
    Ok(v)
}

/// A blocking control-socket connection (for `tunnel pair`).
pub struct Client {
    w: StdUnixStream,
    r: StdBufReader<StdUnixStream>,
}

impl Client {
    pub fn connect(path: &Path) -> Result<Client> {
        let w = StdUnixStream::connect(path).map_err(|e| {
            anyhow!("the tunnel daemon is not running ({e}); start it with `jonggrang tunnel up`")
        })?;
        let r = StdBufReader::new(w.try_clone()?);
        Ok(Client { w, r })
    }

    pub fn send(&mut self, v: &Value) -> Result<()> {
        let mut line = serde_json::to_vec(v)?;
        line.push(b'\n');
        self.w.write_all(&line)?;
        Ok(())
    }

    /// The next line; `None` when the daemon closed.
    pub fn recv(&mut self) -> Result<Option<Value>> {
        let mut line = String::new();
        if self.r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        Ok(Some(serde_json::from_str(&line)?))
    }

    pub fn set_read_timeout(&self, t: Option<Duration>) -> Result<()> {
        self.w.set_read_timeout(t)?;
        Ok(())
    }
}

/// Runs the daemon in the foreground until `tunnel down`, SIGINT or
/// SIGTERM. `ready` gets its status once it is up (print the ticket).
pub fn run_foreground(cfg: DaemonConfig, ready: impl FnOnce(&crate::daemon::Status)) -> Result<()> {
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async move {
        cfg.dir.ensure()?;
        let listener = bind(&cfg.dir.ctl_socket())?;
        let sock = cfg.dir.ctl_socket();
        let d = Daemon::start(cfg).await?;
        ready(&d.status());
        tokio::spawn(serve(d.clone(), listener));
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
        tokio::select! {
            _ = d.stopped() => {}
            _ = tokio::signal::ctrl_c() => d.shutdown().await,
            _ = term.recv() => d.shutdown().await,
        }
        let _ = std::fs::remove_file(sock);
        anyhow::Ok(())
    })
}

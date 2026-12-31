//! fwd streams: the reverse unix-socket forward local MCP needs (what
//! `ssh -O forward -R <remote sock>:<local sock>` does over ssh), and the
//! client link that carries local MCP over the tunnel ([`Link`]).
//!
//! Wire, on a connection with the fwd ALPN:
//!
//! - the client opens a control stream: header, one JSON line
//!   [`FwdRequest`] `{"listen": "<host socket path>"}`; the host answers one
//!   JSON line [`FwdReply`]. The host listens while the control stream is
//!   open; when the client finishes it (cancel) or the connection closes
//!   (detach, lost network) the host stops and removes the socket.
//! - per client the host accepts on that socket, the host opens a stream
//!   back: header, one JSON line [`FwdOpen`] `{"socket": "<path>"}`, then
//!   raw bytes both ways. The client connects it to the local socket it
//!   mapped for that path; an unknown path is dropped.
//!
//! The host listens only on a path inside its `fwd_root` (the local MCP
//! runtime dir), whose parent dir is a real dir owned by the daemon's user
//! with mode 0700; a stale socket there is unlinked (ssh's
//! `StreamLocalBindUnlink`), any other file refused; the socket is made
//! 0600. The host never learns what the client connects to.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};

use crate::mode::ExecRequest;
use crate::{wire, StreamKind, Ticket, Tunnel, STREAM_HEADER};

/// A client asks the host to listen on a unix socket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FwdRequest {
    pub listen: String,
}

/// The host's answer to a [`FwdRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FwdReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The port a TCP listen ([`crate::portfwd`]) bound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
}

/// The first line of a stream the host opens for one accepted client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FwdOpen {
    /// The unix socket path the client forwarded (local MCP).
    #[serde(default)]
    pub socket: String,
    /// A TCP `-R` forward instead: the client's `addr:port` key
    /// ([`crate::portfwd`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tcp: Option<String>,
}

/// May the host listen on `path`? `root`: the dir forwards must live in
/// (`None`: fwd is off on this host). Returns the path to bind.
#[cfg(unix)]
pub fn check_listen_path(root: Option<&Path>, path: &str) -> Result<PathBuf, String> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
    let root = root.ok_or("fwd streams are off on this host")?;
    let p = Path::new(path);
    if !p.is_absolute() || p.components().any(|c| c.as_os_str() == "..") {
        return Err(format!(
            "forward path {path:?} is not a plain absolute path"
        ));
    }
    let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else {
        return Err(format!("forward path {path:?} has no file name"));
    };
    let root = std::fs::canonicalize(root)
        .map_err(|_| "this host has no local MCP runtime dir yet".to_string())?;
    let real_parent = std::fs::canonicalize(parent)
        .map_err(|_| format!("the forward's dir {} does not exist", parent.display()))?;
    if !real_parent.starts_with(&root) {
        return Err(format!(
            "forward path {path:?} is outside the host's local MCP runtime dir"
        ));
    }
    let pm = std::fs::symlink_metadata(&real_parent).map_err(|e| e.to_string())?;
    let owner = std::fs::metadata(&root).map_err(|e| e.to_string())?.uid();
    if !pm.is_dir() || pm.uid() != owner || pm.permissions().mode() & 0o077 != 0 {
        return Err(format!(
            "the forward's dir {} must be a 0700 dir owned by the host's user",
            real_parent.display()
        ));
    }
    let target = real_parent.join(name);
    match std::fs::symlink_metadata(&target) {
        Ok(m) if m.file_type().is_socket() => {
            std::fs::remove_file(&target).map_err(|e| format!("removing a stale socket: {e}"))?
        }
        Ok(_) => return Err(format!("{} exists and is not a socket", target.display())),
        Err(_) => {}
    }
    Ok(target)
}

/// Host side of one control stream (the header and `req` are read
/// already): listen, open a stream back per client, stop and remove the
/// socket when the control stream or the connection ends.
#[cfg(unix)]
pub async fn serve(
    conn: Connection,
    root: Option<PathBuf>,
    mut send: SendStream,
    mut r: BufReader<RecvStream>,
    req: FwdRequest,
) -> Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let bound = check_listen_path(root.as_deref(), &req.listen).and_then(|path| {
        let l = tokio::net::UnixListener::bind(&path).map_err(|e| format!("listening: {e}"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        let ino = std::fs::symlink_metadata(&path).map(|m| m.ino()).ok();
        Ok((l, path, ino))
    });
    let (listener, path, ino) = match bound {
        Ok(b) => b,
        Err(why) => {
            let reply = FwdReply {
                ok: false,
                error: Some(why),
                port: None,
            };
            wire::write_json(&mut send, &reply).await?;
            send.finish()?;
            return Ok(());
        }
    };
    wire::write_json(
        &mut send,
        &FwdReply {
            ok: true,
            error: None,
            port: None,
        },
    )
    .await?;
    let mut sink = [0u8; 64];
    loop {
        tokio::select! {
            a = listener.accept() => {
                let Ok((unix, _)) = a else { break };
                let conn = conn.clone();
                let socket = req.listen.clone();
                tokio::spawn(async move {
                    let _ = carry_back(conn, socket, unix).await;
                });
            }
            n = r.read(&mut sink) => {
                // The client finished (cancel) or reset the control stream.
                if !matches!(n, Ok(k) if k > 0) { break }
            }
            _ = conn.closed() => break,
        }
    }
    drop(listener);
    // Remove the socket only if it is still the one bound here.
    if std::fs::symlink_metadata(&path).map(|m| m.ino()).ok() == ino {
        let _ = std::fs::remove_file(&path);
    }
    let _ = send.finish();
    Ok(())
}

#[cfg(unix)]
async fn carry_back(conn: Connection, socket: String, unix: tokio::net::UnixStream) -> Result<()> {
    let (mut send, recv) = conn.open_bi().await?;
    send.write_all(STREAM_HEADER).await?;
    wire::write_json(&mut send, &FwdOpen { socket, tcp: None }).await?;
    let (ur, uw) = unix.into_split();
    pipe(ur, uw, send, recv).await;
    Ok(())
}

/// Bytes both ways between a local socket and a QUIC stream until both
/// sides end.
#[cfg(unix)]
async fn pipe(
    mut ur: tokio::net::unix::OwnedReadHalf,
    mut uw: tokio::net::unix::OwnedWriteHalf,
    mut send: SendStream,
    mut recv: RecvStream,
) {
    let up = async {
        let _ = tokio::io::copy(&mut ur, &mut send).await;
        let _ = send.finish();
    };
    let down = async {
        let _ = tokio::io::copy(&mut recv, &mut uw).await;
        let _ = uw.shutdown().await;
    };
    tokio::join!(up, down);
}

/// The client side of fwd on one connection: control streams by remote
/// path, and the local socket each remote path leads to.
#[derive(Clone)]
pub struct FwdClient {
    conn: Connection,
    map: Arc<Mutex<HashMap<String, PathBuf>>>,
    controls: Arc<tokio::sync::Mutex<HashMap<String, SendStream>>>,
}

impl FwdClient {
    /// Wraps a connection dialed on the fwd ALPN and starts accepting the
    /// streams the host opens back.
    #[cfg(unix)]
    pub fn new(conn: Connection) -> Self {
        let c = FwdClient {
            conn,
            map: Arc::default(),
            controls: Arc::default(),
        };
        let (conn, map) = (c.conn.clone(), Arc::clone(&c.map));
        tokio::spawn(async move {
            while let Ok((send, recv)) = conn.accept_bi().await {
                let map = Arc::clone(&map);
                tokio::spawn(async move {
                    let _ = connect_back(map, send, recv).await;
                });
            }
        });
        c
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Ask the host to listen on `remote` and lead each client to `local`.
    pub async fn forward(&self, remote: &str, local: &Path) -> Result<()> {
        self.map
            .lock()
            .unwrap()
            .insert(remote.to_string(), local.to_path_buf());
        let r = self.open_control(remote).await;
        if r.is_err() {
            self.map.lock().unwrap().remove(remote);
        }
        r
    }

    async fn open_control(&self, remote: &str) -> Result<()> {
        let closed = |e: anyhow::Error| match self.conn.close_reason() {
            Some(c) => anyhow!("{}", crate::client::describe_close(&c)),
            None => e,
        };
        let mut s = Tunnel::open_on(self.conn.clone(), StreamKind::Fwd)
            .await
            .map_err(closed)?;
        wire::write_json(
            &mut s.send,
            &FwdRequest {
                listen: remote.to_string(),
            },
        )
        .await?;
        let mut r = BufReader::new(s.recv);
        let reply: FwdReply = wire::read_json(&mut r)
            .await
            .map_err(|e| closed(e.context("reading the host's fwd answer")))?;
        if !reply.ok {
            bail!(
                "the host refused the forward: {}",
                reply.error.unwrap_or_default()
            );
        }
        if let Some(mut old) = self
            .controls
            .lock()
            .await
            .insert(remote.to_string(), s.send)
        {
            let _ = old.finish();
        }
        Ok(())
    }

    /// Stop the forward on `remote` (the host removes its socket).
    pub async fn cancel(&self, remote: &str) {
        self.map.lock().unwrap().remove(remote);
        if let Some(mut s) = self.controls.lock().await.remove(remote) {
            let _ = s.finish();
        }
    }
}

#[cfg(unix)]
async fn connect_back(
    map: Arc<Mutex<HashMap<String, PathBuf>>>,
    send: SendStream,
    mut recv: RecvStream,
) -> Result<()> {
    let mut h = [0u8; 4];
    recv.read_exact(&mut h).await?;
    if &h != STREAM_HEADER {
        bail!("bad stream header");
    }
    let mut r = BufReader::new(recv);
    let open: FwdOpen = wire::read_json(&mut r).await?;
    let local = map
        .lock()
        .unwrap()
        .get(&open.socket)
        .cloned()
        .ok_or_else(|| anyhow!("no forward for {}", open.socket))?;
    let unix = tokio::net::UnixStream::connect(&local)
        .await
        .with_context(|| format!("connecting {}", local.display()))?;
    let (ur, mut uw) = unix.into_split();
    // Bytes the line reader buffered past the JSON line go first.
    let buffered = r.buffer().to_vec();
    uw.write_all(&buffered).await?;
    pipe(ur, uw, send, r.into_inner()).await;
    Ok(())
}

/// A blocking client link to one tunnel machine, for local MCP forwarding
/// from `attach --remote` over the tunnel: exec requests (the
/// `mcp-forward` calls) on one connection, forwards on another. Its own
/// runtime; dropping it (or [`Link::close`]) closes both connections, so
/// the host removes its sockets.
pub struct Link {
    rt: tokio::runtime::Runtime,
    tunnel: Tunnel,
    ticket: Ticket,
    exec: Mutex<Option<Connection>>,
    fwd: Mutex<Option<FwdClient>>,
}

impl Link {
    /// Dial the saved machine `host` with this device's key.
    pub fn connect(dir: &crate::store::TunnelDir, host: &str) -> Result<Link> {
        let machines = crate::store::Machines::load(&dir.machines())?;
        let (_, ticket) = crate::client::resolve_machine(&machines, host)?;
        let key_path = dir.device_key();
        if !key_path.exists() {
            bail!("this machine has no tunnel device key: pair it first (`jonggrang tunnel join <ticket>`)");
        }
        let key = crate::load_or_create_secret_key(&key_path)?;
        Link::with(key, ticket.clone(), crate::client_config(&ticket))
    }

    /// Bind an endpoint with `key` and `config` to reach `ticket`.
    pub fn with(key: iroh::SecretKey, ticket: Ticket, config: crate::Config) -> Result<Link> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let tunnel = rt.block_on(Tunnel::bind(key, config))?;
        Ok(Link {
            rt,
            tunnel,
            ticket,
            exec: Mutex::new(None),
            fwd: Mutex::new(None),
        })
    }

    fn exec_conn(&self) -> Result<Connection> {
        let mut g = self.exec.lock().unwrap();
        if let Some(c) = g.as_ref().filter(|c| c.close_reason().is_none()) {
            return Ok(c.clone());
        }
        let c = self
            .rt
            .block_on(crate::client::dial(&self.tunnel, &self.ticket))?;
        *g = Some(c.clone());
        Ok(c)
    }

    fn fwd(&self) -> Result<FwdClient> {
        let mut g = self.fwd.lock().unwrap();
        if let Some(c) = g.as_ref().filter(|c| c.conn.close_reason().is_none()) {
            return Ok(c.clone());
        }
        let c = self.rt.block_on(async {
            let conn =
                crate::client::dial_kind(&self.tunnel, &self.ticket, StreamKind::Fwd).await?;
            anyhow::Ok(FwdClient::new(conn))
        })?;
        *g = Some(c.clone());
        Ok(c)
    }

    /// Run `req` on the host with `stdin`, within `limit`.
    pub fn exec(
        &self,
        req: &ExecRequest,
        stdin: &[u8],
        limit: Duration,
    ) -> Result<wire::ExecOutput> {
        let conn = self.exec_conn()?;
        self.rt
            .block_on(async {
                tokio::time::timeout(limit, crate::daemon::exec_on(conn, req, stdin)).await
            })
            .map_err(|_| anyhow!("the host did not answer within {limit:?}"))?
    }

    /// See [`FwdClient::forward`].
    pub fn forward(&self, remote: &str, local: &Path) -> Result<()> {
        let f = self.fwd()?;
        self.rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(20), f.forward(remote, local))
                .await
                .map_err(|_| anyhow!("the host did not answer the forward"))?
        })
    }

    /// See [`FwdClient::cancel`].
    pub fn cancel(&self, remote: &str) {
        let f = self.fwd.lock().unwrap().clone();
        if let Some(f) = f {
            self.rt.block_on(f.cancel(remote));
        }
    }

    /// Close both connections (bounded).
    pub fn close(&self) {
        let exec = self.exec.lock().unwrap().take();
        let fwd = self.fwd.lock().unwrap().take();
        for c in exec.into_iter().chain(fwd.map(|f| f.conn)) {
            c.close(crate::daemon::CLOSE_DONE.into(), b"detach");
        }
        let t = self.tunnel.clone();
        self.rt.block_on(async {
            let _ = tokio::time::timeout(Duration::from_secs(1), t.close()).await;
        });
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.close();
    }
}

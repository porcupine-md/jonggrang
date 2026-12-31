//! The lite transport (docs/protocol.md, "Lite transport") on std: one
//! stream per plain TCP connection (or WebSocket on the same port),
//! encrypted with the `Noise_IK` handshake of [`jonggrang_sdk_core::lite`]
//! on this device's ed25519 key. For hosts reached on a LAN or a VPN
//! without iroh (`jonggrang tunnel up --lite`). The host serves the
//! operator, pair, term and pane streams over lite.
//!
//! A pump task owns the socket and the Noise transport and bridges it to
//! an in-memory duplex stream, so the operator code reads and writes plain
//! bytes exactly as over an iroh stream.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use jonggrang_sdk_core::lite::{
    frame_message, take_message, Initiator, LiteError, Record, Transport, MAX_MESSAGE,
};
use jonggrang_sdk_core::{close, StreamKind};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};

use crate::device::DeviceKey;
use crate::error::{classify_close, Error, Result};

/// The port `jonggrang tunnel up --lite` listens on when none is given.
pub const LITE_PORT: u16 = 7394;
/// The WebSocket path of the lite transport.
pub const LITE_WS_PATH: &str = "/jonggrang-lite/1";

/// Where a host serves the lite transport, as `jonggrang tunnel pair
/// --lite` prints it: `HOST:PORT` (or `tcp://HOST:PORT`) for raw TCP,
/// `ws://HOST:PORT/jonggrang-lite/1` for WebSocket. The port defaults to
/// [`LITE_PORT`].
///
/// ```
/// use jonggrang_sdk::LiteAddr;
/// let a: LiteAddr = "192.168.1.5".parse().unwrap();
/// assert_eq!(a.to_string(), "192.168.1.5:7394");
/// let w: LiteAddr = "ws://10.0.0.2:9000/jonggrang-lite/1".parse().unwrap();
/// assert!(w.is_websocket());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiteAddr {
    host_port: String,
    ws_path: Option<String>,
}

impl LiteAddr {
    /// Raw TCP to `host_port` (`HOST:PORT`).
    pub fn tcp(host_port: impl Into<String>) -> Self {
        LiteAddr {
            host_port: host_port.into(),
            ws_path: None,
        }
    }

    /// WebSocket to `host_port` on [`LITE_WS_PATH`].
    pub fn websocket(host_port: impl Into<String>) -> Self {
        LiteAddr {
            host_port: host_port.into(),
            ws_path: Some(LITE_WS_PATH.into()),
        }
    }

    /// `HOST:PORT`.
    pub fn host_port(&self) -> &str {
        &self.host_port
    }

    /// True for a WebSocket address.
    pub fn is_websocket(&self) -> bool {
        self.ws_path.is_some()
    }
}

fn with_port(h: &str) -> String {
    let has_port = match h.rfind(']') {
        Some(i) => h[i..].contains(':'),
        None => h.matches(':').count() == 1,
    };
    if has_port {
        h.to_string()
    } else {
        format!("{h}:{LITE_PORT}")
    }
}

impl FromStr for LiteAddr {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        let s = s.trim();
        let bad = || {
            Error::Invalid(format!(
                "lite address {s:?}: want HOST[:PORT] or ws://HOST[:PORT]/path"
            ))
        };
        if let Some(rest) = s.strip_prefix("ws://") {
            let (hp, path) = match rest.find('/') {
                Some(i) => (&rest[..i], &rest[i..]),
                None => (rest, LITE_WS_PATH),
            };
            if hp.is_empty() {
                return Err(bad());
            }
            return Ok(LiteAddr {
                host_port: with_port(hp),
                ws_path: Some(path.to_string()),
            });
        }
        let hp = s.strip_prefix("tcp://").unwrap_or(s);
        if hp.is_empty() || hp.contains('/') || hp.contains("://") {
            return Err(bad());
        }
        Ok(LiteAddr::tcp(with_port(hp)))
    }
}

impl fmt::Display for LiteAddr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.ws_path {
            Some(p) => write!(f, "ws://{}{}", self.host_port, p),
            None => f.write_str(&self.host_port),
        }
    }
}

/// Parses a host id (the host's iroh endpoint id) into its key bytes.
pub(crate) fn host_key(host_id: &str) -> Result<[u8; 32]> {
    let id = iroh_base::EndpointId::from_str(host_id.trim())
        .map_err(|e| Error::Invalid(format!("host id {host_id:?}: {e}")))?;
    Ok(*id.as_bytes())
}

/// How a lite connection ended.
#[derive(Debug, Clone)]
enum Ended {
    /// The host sent a close record.
    Host(u32, String),
    /// This client closed it.
    Local,
    /// The socket broke or a record failed.
    Broken(String),
}

/// One open lite connection (cheap to clone): close it, or ask why it
/// ended.
#[derive(Debug, Clone)]
pub(crate) struct LiteConn {
    ended: watch::Receiver<Option<Ended>>,
    close: mpsc::UnboundedSender<(u32, String)>,
    _pump: Arc<PumpGuard>,
}

#[derive(Debug)]
struct PumpGuard(tokio::task::AbortHandle);

impl Drop for PumpGuard {
    fn drop(&mut self) {
        // Give a close record a moment to go out, then stop the pump.
        let h = self.0.clone();
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            rt.spawn(async move {
                tokio::time::sleep(Duration::from_secs(2)).await;
                h.abort();
            });
        } else {
            h.abort();
        }
    }
}

impl LiteConn {
    /// Sends a close record and ends the connection.
    pub(crate) fn close(&self, code: u32, reason: &str) {
        let _ = self.close.send((code, reason.to_string()));
    }

    /// The error for how the connection ended (waiting up to 500 ms for
    /// the end), else `fallback`.
    pub(crate) async fn error(&self, fallback: Error) -> Error {
        let mut rx = self.ended.clone();
        let ended = tokio::time::timeout(Duration::from_millis(500), rx.wait_for(Option::is_some))
            .await
            .ok()
            .and_then(|r| r.ok().and_then(|v| v.clone()));
        match ended {
            Some(Ended::Host(code, reason)) => classify_close(code as u64, reason),
            Some(Ended::Local) => Error::Closed("closed by this client".into()),
            Some(Ended::Broken(why)) => Error::Closed(why),
            None => fallback,
        }
    }
}

/// Dials `addr`, runs the handshake for `kind` as `key` against the host
/// `host`, and returns the connection and its stream (the stream header
/// not yet written). A refusal in the handshake is a typed error.
pub(crate) async fn dial(
    key: &DeviceKey,
    host: &[u8; 32],
    addr: &LiteAddr,
    kind: StreamKind,
    timeout: Duration,
) -> Result<(LiteConn, ReadHalf<DuplexStream>, WriteHalf<DuplexStream>)> {
    let setup = async {
        let s = TcpStream::connect(addr.host_port())
            .await
            .map_err(|e| Error::Unreachable(format!("connecting to {addr}: {e}")))?;
        let _ = s.set_nodelay(true);
        let (r, w) = s.into_split();
        let (mut reader, mut writer) = open_socket(r, w, addr).await?;
        let mut init = Initiator::new(&key.to_bytes(), host, random32()).map_err(lite_error)?;
        let hello = init.hello(kind, MAX_MESSAGE as u16).map_err(lite_error)?;
        let mut out = Vec::new();
        frame_message(&hello, &mut out).map_err(lite_error)?;
        writer.send(&out).await.map_err(io_closed)?;
        let Some(reply) = reader.next().await.map_err(io_closed)? else {
            return Err(Error::Closed(
                "the host ended the connection during the lite handshake".into(),
            ));
        };
        let transport = init.finish(&reply).map_err(lite_error)?;
        Ok((reader, writer, transport))
    };
    let (reader, writer, transport) = match tokio::time::timeout(timeout, setup).await {
        Ok(r) => r?,
        Err(_) => {
            return Err(Error::Unreachable(format!(
                "the host did not answer on {addr} within {}s: is its tunnel daemon serving lite (`jonggrang tunnel up --lite`)?",
                timeout.as_secs()
            )))
        }
    };
    let (app, pump_side) = tokio::io::duplex(256 * 1024);
    let (ended_tx, ended) = watch::channel(None);
    let (close, close_rx) = mpsc::unbounded_channel();
    let task = tokio::spawn(pump(
        reader, writer, transport, pump_side, close_rx, ended_tx,
    ));
    let conn = LiteConn {
        ended,
        close,
        _pump: Arc::new(PumpGuard(task.abort_handle())),
    };
    let (r, w) = tokio::io::split(app);
    Ok((conn, r, w))
}

fn random32() -> [u8; 32] {
    iroh_base::SecretKey::generate().to_bytes()
}

fn io_closed(e: std::io::Error) -> Error {
    Error::Closed(e.to_string())
}

fn lite_error(e: LiteError) -> Error {
    match e {
        LiteError::Refused { code, reason } => classify_close(code as u64, reason),
        other => Error::Protocol(format!("lite handshake: {other}")),
    }
}

/// Moves bytes between the app's duplex stream and encrypted records on
/// the socket until either side ends.
async fn pump(
    mut reader: MsgReader,
    mut writer: MsgWriter,
    mut t: Transport,
    side: DuplexStream,
    mut close_rx: mpsc::UnboundedReceiver<(u32, String)>,
    ended: watch::Sender<Option<Ended>>,
) {
    let (mut sr, mut sw) = tokio::io::split(side);
    let mut buf = vec![0u8; t.max_data()];
    let mut out = Vec::new();
    let end = loop {
        tokio::select! {
            msg = reader.next() => {
                let mut msg = match msg {
                    Ok(Some(m)) => m,
                    Ok(None) => break Ended::Broken("the host ended the lite connection".into()),
                    Err(e) => break Ended::Broken(e.to_string()),
                };
                match t.open(&mut msg) {
                    Ok(Record::Data(d)) => {
                        // The app may have stopped reading: drop what it won't take.
                        if sw.write_all(d).await.is_err() {
                            continue;
                        }
                    }
                    Ok(Record::Close { code, reason }) => break Ended::Host(code, reason.to_string()),
                    Err(e) => break Ended::Broken(format!("lite record: {e}")),
                }
            }
            n = sr.read(&mut buf) => {
                out.clear();
                match n {
                    Ok(0) | Err(_) => {
                        // The app finished its side: lite has no half-close,
                        // so the stream is done.
                        if t.seal_close(close::DONE, "done", &mut out).is_ok() {
                            let _ = writer.send(&out).await;
                        }
                        break Ended::Local;
                    }
                    Ok(n) => {
                        if let Err(e) = t.seal_data(&buf[..n], &mut out) {
                            break Ended::Broken(format!("lite record: {e}"));
                        }
                        if let Err(e) = writer.send(&out).await {
                            break Ended::Broken(e.to_string());
                        }
                    }
                }
            }
            c = close_rx.recv() => {
                if let Some((code, reason)) = c {
                    out.clear();
                    if t.seal_close(code, &reason, &mut out).is_ok() {
                        let _ = writer.send(&out).await;
                    }
                }
                break Ended::Local;
            }
        }
    };
    let _ = ended.send(Some(end));
    writer.shutdown().await;
    // Dropping the duplex halves ends the app's reads.
}

/// Reads length-prefixed lite messages from raw TCP or WebSocket binary
/// frames. `next` is cancel-safe (bytes are buffered between calls).
struct MsgReader {
    r: OwnedReadHalf,
    ws: bool,
    raw: Vec<u8>,
    stream: Vec<u8>,
    /// The host sent a WebSocket close frame.
    ws_closed: bool,
}

impl MsgReader {
    async fn next(&mut self) -> std::io::Result<Option<Vec<u8>>> {
        let mut tmp = [0u8; 16 * 1024];
        loop {
            if let Some((a, b)) = take_message(&self.stream) {
                let msg = self.stream[a..b].to_vec();
                self.stream.drain(..b);
                return Ok(Some(msg));
            }
            if self.ws && self.ws_frames()? {
                continue;
            }
            if self.ws_closed {
                return Ok(None);
            }
            let n = self.r.read(&mut tmp).await?;
            if n == 0 {
                return Ok(None);
            }
            if self.ws {
                self.raw.extend_from_slice(&tmp[..n]);
            } else {
                self.stream.extend_from_slice(&tmp[..n]);
            }
        }
    }

    /// Moves the payloads of complete WebSocket frames from `raw` to
    /// `stream`; true if any frame was taken.
    fn ws_frames(&mut self) -> std::io::Result<bool> {
        let mut took = false;
        while let Some((op, start, end)) = ws_frame_at(&self.raw)? {
            match op {
                0..=2 => {
                    let mut payload = self.raw[start..end].to_vec();
                    if self.raw[1] & 0x80 != 0 {
                        let mask: [u8; 4] = self.raw[start - 4..start].try_into().expect("4 bytes");
                        for (i, b) in payload.iter_mut().enumerate() {
                            *b ^= mask[i % 4];
                        }
                    }
                    self.stream.extend_from_slice(&payload);
                }
                8 => {
                    // Messages before the close frame are still delivered.
                    self.ws_closed = true;
                    self.raw.clear();
                    return Ok(took);
                }
                _ => {} // ping, pong: the host sends none we must answer
            }
            self.raw.drain(..end);
            took = true;
        }
        Ok(took)
    }
}

/// A complete WebSocket frame at the start of `b`: (opcode, payload start,
/// payload end).
fn ws_frame_at(b: &[u8]) -> std::io::Result<Option<(u8, usize, usize)>> {
    if b.len() < 2 {
        return Ok(None);
    }
    let op = b[0] & 0x0f;
    let masked = b[1] & 0x80 != 0;
    let (len, mut at) = match b[1] & 0x7f {
        126 if b.len() >= 4 => (u16::from_be_bytes([b[2], b[3]]) as u64, 4),
        127 if b.len() >= 10 => (
            u64::from_be_bytes(b[2..10].try_into().expect("8 bytes")),
            10,
        ),
        126 | 127 => return Ok(None),
        n => (n as u64, 2),
    };
    if len > (1 << 17) {
        return Err(std::io::Error::other("WebSocket frame too large"));
    }
    if masked {
        at += 4;
    }
    let end = at + len as usize;
    Ok((b.len() >= end).then_some((op, at, end)))
}

/// Writes lite messages as raw TCP bytes or masked WebSocket binary frames.
struct MsgWriter {
    w: OwnedWriteHalf,
    ws: bool,
}

impl MsgWriter {
    async fn send(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if self.ws {
            let frame = ws_frame(2, bytes);
            self.w.write_all(&frame).await?;
        } else {
            self.w.write_all(bytes).await?;
        }
        self.w.flush().await
    }

    async fn shutdown(&mut self) {
        if self.ws {
            let _ = self.w.write_all(&ws_frame(8, &[])).await;
        }
        let _ = self.w.shutdown().await;
    }
}

/// One masked client frame (RFC 6455).
fn ws_frame(op: u8, payload: &[u8]) -> Vec<u8> {
    let mut f = vec![0x80 | op];
    match payload.len() {
        n if n < 126 => f.push(0x80 | n as u8),
        n if n <= u16::MAX as usize => {
            f.push(0x80 | 126);
            f.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            f.push(0x80 | 127);
            f.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    let mask: [u8; 4] = random32()[..4].try_into().expect("4 bytes");
    f.extend_from_slice(&mask);
    f.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    f
}

/// Answers the WebSocket upgrade when `addr` is a WebSocket address.
async fn open_socket(
    mut r: OwnedReadHalf,
    mut w: OwnedWriteHalf,
    addr: &LiteAddr,
) -> Result<(MsgReader, MsgWriter)> {
    let mut raw = Vec::new();
    if let Some(path) = &addr.ws_path {
        let key = data_encoding::BASE64.encode(&random32()[..16]);
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: {}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n",
            addr.host_port
        );
        w.write_all(req.as_bytes()).await.map_err(io_closed)?;
        let mut tmp = [0u8; 4096];
        let head_end = loop {
            if let Some(i) = raw.windows(4).position(|x| x == b"\r\n\r\n") {
                break i + 4;
            }
            if raw.len() > 16 * 1024 {
                return Err(Error::Protocol("WebSocket upgrade answer too long".into()));
            }
            let n = r.read(&mut tmp).await.map_err(io_closed)?;
            if n == 0 {
                return Err(Error::Closed("WebSocket upgrade cut off".into()));
            }
            raw.extend_from_slice(&tmp[..n]);
        };
        let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
        let status = head.lines().next().unwrap_or("");
        if !status.starts_with("HTTP/1.1 101") {
            return Err(Error::Refused(format!(
                "WebSocket upgrade refused: {status}"
            )));
        }
        raw.drain(..head_end);
    }
    let ws = addr.ws_path.is_some();
    let reader = MsgReader {
        r,
        ws,
        raw: if ws { raw.clone() } else { Vec::new() },
        stream: if ws { Vec::new() } else { raw },
        ws_closed: false,
    };
    Ok((reader, MsgWriter { w, ws }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_parse_and_print() {
        let a: LiteAddr = "10.0.0.1:9000".parse().unwrap();
        assert_eq!((a.host_port(), a.is_websocket()), ("10.0.0.1:9000", false));
        assert_eq!("tcp://h".parse::<LiteAddr>().unwrap().to_string(), "h:7394");
        assert_eq!(
            "[::1]".parse::<LiteAddr>().unwrap().to_string(),
            "[::1]:7394"
        );
        assert_eq!(
            "[::1]:5".parse::<LiteAddr>().unwrap().to_string(),
            "[::1]:5"
        );
        let w: LiteAddr = "ws://h:1".parse().unwrap();
        assert_eq!(w.to_string(), "ws://h:1/jonggrang-lite/1");
        assert!(w.is_websocket());
        assert!("".parse::<LiteAddr>().is_err());
        assert!("http://x".parse::<LiteAddr>().is_err());
    }

    #[test]
    fn websocket_frames_round_trip() {
        let f = ws_frame(2, &[7u8; 300]);
        let (op, a, b) = ws_frame_at(&f).unwrap().unwrap();
        assert_eq!((op, b - a), (2, 300));
        assert!(ws_frame_at(&f[..f.len() - 1]).unwrap().is_none());
    }
}

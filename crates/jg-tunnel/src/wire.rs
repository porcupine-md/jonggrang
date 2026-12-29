//! Framing on top of a stream, after [`crate::STREAM_HEADER`]:
//!
//! - every request starts with one JSON line (pair: [`PairRequest`]; exec:
//!   [`crate::mode::ExecRequest`]; candi: [`CandiRequest`]);
//! - a pair stream answers with one JSON line ([`PairReply`]);
//! - an exec stream answers with frames `[tag u8][len u32 BE][payload]`:
//!   [`TAG_STDOUT`], [`TAG_STDERR`], then [`TAG_EXIT`] (i32 BE) or
//!   [`TAG_ERROR`] (a refusal, UTF-8); the client's stdin follows its
//!   request line as raw bytes until it finishes the stream;
//! - candi and ssh streams are raw bytes both ways after the request line;
//! - an operator stream has no request line: newline-delimited JSON-RPC
//!   (MCP's stdio framing) both ways;
//! - a term stream starts with a [`TermRequest`] line, then frames both
//!   ways: the client sends [`TAG_DATA`] (keyboard bytes) and
//!   [`TAG_RESIZE`] (cols u16 BE, rows u16 BE); the host sends
//!   [`TAG_DATA`] (screen bytes), then [`TAG_EXIT`] (i32 BE) or
//!   [`TAG_ERROR`] (a refusal, UTF-8). Full spec: docs/protocol.md.
//!
//! Transport-agnostic: works on any tokio reader/writer.

use anyhow::{bail, Result};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};

use crate::mode::Mode;

pub const TAG_STDOUT: u8 = 1;
pub const TAG_STDERR: u8 = 2;
pub const TAG_EXIT: u8 = 3;
pub const TAG_ERROR: u8 = 4;
/// Term streams: terminal bytes, both ways (same value as [`TAG_STDOUT`]).
pub const TAG_DATA: u8 = 1;
/// Term streams, client to host: the new size, cols u16 BE then rows u16 BE.
pub const TAG_RESIZE: u8 = 5;

/// Longest request line.
pub const MAX_LINE: usize = 64 * 1024;
/// Longest frame payload.
pub const MAX_FRAME: usize = 1 << 20;

/// A new device asks to be paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairRequest {
    /// The one-time code `tunnel pair` printed on the host.
    pub code: String,
    /// The device's name, shown to whoever approves.
    pub name: String,
}

/// The host's answer to a [`PairRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairReply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl PairReply {
    pub fn refused(why: impl Into<String>) -> Self {
        PairReply {
            ok: false,
            mode: None,
            expires: None,
            error: Some(why.into()),
        }
    }
}

/// What a candi stream runs on the host: `jonggrang runtime <args…>`,
/// its stdin and stdout piped raw over the stream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CandiRequest {
    pub args: Vec<String>,
}

/// What a term stream runs on the host: `jonggrang attach [--session S]`
/// in a pty of this size.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TermRequest {
    pub cols: u16,
    pub rows: u16,
    /// The candi session to attach to (default: the one `attach` picks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `$TERM` for the pty (default `xterm-256color`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
}

/// A [`TAG_RESIZE`] payload.
pub fn resize_payload(cols: u16, rows: u16) -> [u8; 4] {
    let mut p = [0u8; 4];
    p[..2].copy_from_slice(&cols.to_be_bytes());
    p[2..].copy_from_slice(&rows.to_be_bytes());
    p
}

/// Parses a [`TAG_RESIZE`] payload: `(cols, rows)`.
pub fn parse_resize(p: &[u8]) -> Option<(u16, u16)> {
    (p.len() == 4).then(|| {
        (
            u16::from_be_bytes([p[0], p[1]]),
            u16::from_be_bytes([p[2], p[3]]),
        )
    })
}

/// Reads one `\n`-terminated JSON line (at most [`MAX_LINE`] bytes).
pub async fn read_json<T: DeserializeOwned, R: AsyncBufRead + Unpin>(r: &mut R) -> Result<T> {
    let mut line = Vec::new();
    let n = (&mut *r)
        .take(MAX_LINE as u64 + 1)
        .read_until(b'\n', &mut line)
        .await?;
    if n == 0 {
        bail!("stream ended before the request");
    }
    if line.last() != Some(&b'\n') {
        bail!("request line too long or cut off");
    }
    Ok(serde_json::from_slice(&line)?)
}

/// Writes `v` as one JSON line.
pub async fn write_json<T: Serialize, W: AsyncWrite + Unpin>(w: &mut W, v: &T) -> Result<()> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    w.write_all(&line).await?;
    w.flush().await?;
    Ok(())
}

/// Writes one frame.
pub async fn write_frame<W: AsyncWrite + Unpin>(w: &mut W, tag: u8, payload: &[u8]) -> Result<()> {
    let mut head = [0u8; 5];
    head[0] = tag;
    head[1..].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    w.write_all(&head).await?;
    w.write_all(payload).await?;
    Ok(())
}

/// Reads one frame; `None` at a clean end of stream.
pub async fn read_frame<R: AsyncRead + Unpin>(r: &mut R) -> Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 5];
    match r.read_exact(&mut head[..1]).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e.into()),
    }
    r.read_exact(&mut head[1..]).await?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        bail!("frame of {len} bytes is too large");
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    Ok(Some((head[0], payload)))
}

/// What an exec stream returned.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// The exit status; `None` when the host refused or the stream broke.
    pub code: Option<i32>,
    /// The host's refusal.
    pub error: Option<String>,
}

/// Reads exec frames to the end.
pub async fn read_exec_output<R: AsyncRead + Unpin>(r: &mut R) -> Result<ExecOutput> {
    let mut out = ExecOutput::default();
    while let Some((tag, data)) = read_frame(r).await? {
        match tag {
            TAG_STDOUT => out.stdout.extend_from_slice(&data),
            TAG_STDERR => out.stderr.extend_from_slice(&data),
            TAG_EXIT if data.len() == 4 => {
                out.code = Some(i32::from_be_bytes([data[0], data[1], data[2], data[3]]))
            }
            TAG_ERROR => out.error = Some(String::from_utf8_lossy(&data).into_owned()),
            _ => bail!("unknown exec frame {tag}"),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_and_lines_round_trip() {
        let mut buf = Vec::new();
        write_json(
            &mut buf,
            &CandiRequest {
                args: vec!["a".into()],
            },
        )
        .await
        .unwrap();
        write_frame(&mut buf, TAG_STDOUT, b"out").await.unwrap();
        write_frame(&mut buf, TAG_STDERR, b"err").await.unwrap();
        write_frame(&mut buf, TAG_EXIT, &7i32.to_be_bytes())
            .await
            .unwrap();
        let mut r = tokio::io::BufReader::new(&buf[..]);
        let req: CandiRequest = read_json(&mut r).await.unwrap();
        assert_eq!(req.args, ["a"]);
        let out = read_exec_output(&mut r).await.unwrap();
        assert_eq!(out.stdout, b"out");
        assert_eq!(out.stderr, b"err");
        assert_eq!(out.code, Some(7));
        let long = vec![b'x'; MAX_LINE + 10];
        let mut r = tokio::io::BufReader::new(&long[..]);
        assert!(read_json::<CandiRequest, _>(&mut r).await.is_err());
        assert_eq!(parse_resize(&resize_payload(120, 40)), Some((120, 40)));
        assert_eq!(parse_resize(b"abc"), None);
        let t: TermRequest = serde_json::from_str(r#"{"cols":80,"rows":24}"#).unwrap();
        assert_eq!((t.cols, t.rows, t.session, t.term), (80, 24, None, None));
    }
}

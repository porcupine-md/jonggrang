//! Framing on a stream, after [`crate::STREAM_HEADER`]:
//!
//! - a request starts with one `\n`-terminated JSON line (pair:
//!   [`crate::PairRequest`]; term: [`crate::TermRequest`]; pane:
//!   [`crate::PaneRequest`]);
//! - an operator stream has no request line: newline-delimited JSON-RPC
//!   both ways ([`crate::rpc`]);
//! - term, pane and exec streams then carry frames `[tag u8][len u32 BE][payload]`
//!   of at most [`MAX_FRAME`] bytes.
//!
//! Sans-I/O: [`encode`] appends a frame to a buffer, [`decode`] takes one
//! from the front of a buffer once it is complete.

use alloc::vec::Vec;
use core::fmt;

use serde::{de::DeserializeOwned, Serialize};

/// Exec frames: the command's stdout.
pub const TAG_STDOUT: u8 = 1;
/// Exec frames: the command's stderr.
pub const TAG_STDERR: u8 = 2;
/// Host to client: the exit status (`i32` BE); last frame.
pub const TAG_EXIT: u8 = 3;
/// Host to client: a refusal (UTF-8); last frame.
pub const TAG_ERROR: u8 = 4;
/// Term frames: terminal bytes, both ways (same value as [`TAG_STDOUT`]).
pub const TAG_DATA: u8 = 1;
/// Term frames, client to host: the new size, cols `u16` BE then rows `u16` BE.
/// Pane frames, host to client: the pane's new size (same payload).
pub const TAG_RESIZE: u8 = 5;
/// Pane frames, host to client: the first frame, a [`crate::PaneSnapshot`]
/// as JSON.
pub const TAG_SNAPSHOT: u8 = 6;
/// Pane frames, host to client: the viewer fell behind the pane's output
/// and was cut off (empty payload); last frame. Open the stream again.
pub const TAG_LAGGED: u8 = 7;

/// Longest frame payload.
pub const MAX_FRAME: usize = 1 << 20;
/// Longest request line the host reads.
pub const MAX_REQUEST_LINE: usize = 64 * 1024;
/// Bytes in a frame header.
pub const FRAME_HEADER: usize = 5;

/// A frame that cannot be encoded or decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameError {
    /// The payload is longer than [`MAX_FRAME`].
    TooLarge(usize),
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FrameError::TooLarge(n) => write!(f, "frame of {n} bytes is too large"),
        }
    }
}

impl core::error::Error for FrameError {}

/// The 5-byte header of a frame with this tag and payload length.
pub fn header(tag: u8, len: usize) -> Result<[u8; FRAME_HEADER], FrameError> {
    if len > MAX_FRAME {
        return Err(FrameError::TooLarge(len));
    }
    let mut h = [0u8; FRAME_HEADER];
    h[0] = tag;
    h[1..].copy_from_slice(&(len as u32).to_be_bytes());
    Ok(h)
}

/// Parses a frame header: `(tag, payload length)`.
pub fn parse_header(h: &[u8; FRAME_HEADER]) -> Result<(u8, usize), FrameError> {
    let len = u32::from_be_bytes([h[1], h[2], h[3], h[4]]) as usize;
    if len > MAX_FRAME {
        return Err(FrameError::TooLarge(len));
    }
    Ok((h[0], len))
}

/// Appends one frame to `out`.
pub fn encode(out: &mut Vec<u8>, tag: u8, payload: &[u8]) -> Result<(), FrameError> {
    out.extend_from_slice(&header(tag, payload.len())?);
    out.extend_from_slice(payload);
    Ok(())
}

/// A decoded frame: `(tag, payload, bytes consumed)`.
pub type Decoded<'a> = (u8, &'a [u8], usize);

/// Takes one frame from the front of `buf`: `Ok(Some((tag, payload,
/// consumed)))` once it is complete, `Ok(None)` while more bytes are needed.
pub fn decode(buf: &[u8]) -> Result<Option<Decoded<'_>>, FrameError> {
    let Some(h) = buf.first_chunk::<FRAME_HEADER>() else {
        return Ok(None);
    };
    let (tag, len) = parse_header(h)?;
    let end = FRAME_HEADER + len;
    Ok(buf.get(FRAME_HEADER..end).map(|p| (tag, p, end)))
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

/// Parses a [`TAG_EXIT`] payload.
pub fn parse_exit(p: &[u8]) -> Option<i32> {
    <[u8; 4]>::try_from(p).ok().map(i32::from_be_bytes)
}

/// `v` as one JSON line (with the trailing `\n`).
pub fn to_line<T: Serialize + ?Sized>(v: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut line = serde_json::to_vec(v)?;
    line.push(b'\n');
    Ok(line)
}

/// Parses one JSON line (the trailing `\n` and surrounding whitespace are
/// allowed).
pub fn from_line<T: DeserializeOwned>(line: &[u8]) -> Result<T, serde_json::Error> {
    serde_json::from_slice(line)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;

    #[test]
    fn frames_round_trip() {
        let mut buf = Vec::new();
        encode(&mut buf, TAG_DATA, b"hi").unwrap();
        encode(&mut buf, TAG_RESIZE, &resize_payload(80, 24)).unwrap();
        encode(&mut buf, TAG_EXIT, &7i32.to_be_bytes()).unwrap();
        assert_eq!(&buf[..7], &[1, 0, 0, 0, 2, b'h', b'i']);
        assert_eq!(buf.len(), 7 + 9 + 9);

        let (tag, p, n) = decode(&buf).unwrap().unwrap();
        assert_eq!((tag, p), (TAG_DATA, &b"hi"[..]));
        let rest = &buf[n..];
        let (tag, p, n) = decode(rest).unwrap().unwrap();
        assert_eq!((tag, parse_resize(p)), (TAG_RESIZE, Some((80, 24))));
        let (tag, p, _) = decode(&rest[n..]).unwrap().unwrap();
        assert_eq!((tag, parse_exit(p)), (TAG_EXIT, Some(7)));

        // Incomplete header or payload: wait for more.
        assert_eq!(decode(&buf[..3]).unwrap(), None);
        assert_eq!(decode(&buf[..6]).unwrap(), None);
        // Oversized: refused both ways.
        let big = vec![0u8; MAX_FRAME + 1];
        assert_eq!(
            encode(&mut Vec::new(), TAG_DATA, &big),
            Err(FrameError::TooLarge(MAX_FRAME + 1))
        );
        assert!(decode(&[1, 0xff, 0xff, 0xff, 0xff]).is_err());
        assert_eq!(parse_resize(b"abc"), None);
        assert_eq!(parse_exit(b"abc"), None);
    }

    #[test]
    fn lines_round_trip() {
        let line = to_line(&serde_json::json!({"a": 1})).unwrap();
        assert_eq!(line, b"{\"a\":1}\n");
        let v: serde_json::Value = from_line(&line).unwrap();
        assert_eq!(v["a"], 1);
    }
}

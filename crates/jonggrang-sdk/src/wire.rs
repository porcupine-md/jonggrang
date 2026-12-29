//! Framing (docs/protocol.md): the stream header, JSON lines and
//! `[tag u8][len u32 BE][payload]` frames.

use serde::{de::DeserializeOwned, Serialize};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};

/// Bytes the opener of every stream writes first.
pub const STREAM_HEADER: &[u8; 4] = b"JGT\x01";

/// Term frames: terminal bytes, both ways.
pub const TAG_DATA: u8 = 1;
/// Term frames, host to client: the exit status (`i32` BE); last frame.
pub const TAG_EXIT: u8 = 3;
/// Term frames, host to client: a refusal (UTF-8); last frame.
pub const TAG_ERROR: u8 = 4;
/// Term frames, client to host: cols `u16` BE, rows `u16` BE.
pub const TAG_RESIZE: u8 = 5;

/// Longest frame payload.
pub const MAX_FRAME: usize = 1 << 20;
/// Longest JSON line this SDK reads (operator results can be large).
pub const MAX_LINE: usize = 16 << 20;

/// Writes `v` as one JSON line and flushes.
pub(crate) async fn write_json<T: Serialize + ?Sized, W: AsyncWrite + Unpin>(
    w: &mut W,
    v: &T,
) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(v).map_err(std::io::Error::other)?;
    line.push(b'\n');
    w.write_all(&line).await?;
    w.flush().await
}

/// Reads one JSON line; `Ok(None)` at a clean end of stream.
pub(crate) async fn read_json<T: DeserializeOwned, R: AsyncBufRead + Unpin>(
    r: &mut R,
) -> std::io::Result<Option<T>> {
    let mut line = Vec::new();
    loop {
        line.clear();
        let n = (&mut *r)
            .take(MAX_LINE as u64 + 1)
            .read_until(b'\n', &mut line)
            .await?;
        if n == 0 {
            return Ok(None);
        }
        if line.last() != Some(&b'\n') && n > MAX_LINE {
            return Err(std::io::Error::other("line too long"));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        return serde_json::from_slice(&line)
            .map(Some)
            .map_err(std::io::Error::other);
    }
}

/// Writes one frame.
pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(
    w: &mut W,
    tag: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    if payload.len() > MAX_FRAME {
        return Err(std::io::Error::other("frame too large"));
    }
    let mut head = [0u8; 5];
    head[0] = tag;
    head[1..].copy_from_slice(&(payload.len() as u32).to_be_bytes());
    w.write_all(&head).await?;
    w.write_all(payload).await?;
    w.flush().await
}

/// Reads one frame; `None` at a clean end of stream.
pub(crate) async fn read_frame<R: AsyncRead + Unpin>(
    r: &mut R,
) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; 5];
    match r.read_exact(&mut head[..1]).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    r.read_exact(&mut head[1..]).await?;
    let len = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        return Err(std::io::Error::other(format!(
            "frame of {len} bytes is too large"
        )));
    }
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    Ok(Some((head[0], payload)))
}

/// A resize payload.
pub(crate) fn resize_payload(cols: u16, rows: u16) -> [u8; 4] {
    let mut p = [0u8; 4];
    p[..2].copy_from_slice(&cols.to_be_bytes());
    p[2..].copy_from_slice(&rows.to_be_bytes());
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_and_lines_round_trip() {
        let mut buf = Vec::new();
        write_frame(&mut buf, TAG_DATA, b"hi").await.unwrap();
        write_frame(&mut buf, TAG_RESIZE, &resize_payload(80, 24))
            .await
            .unwrap();
        assert_eq!(&buf[..7], &[1, 0, 0, 0, 2, b'h', b'i']);
        let mut r = &buf[..];
        assert_eq!(
            read_frame(&mut r).await.unwrap(),
            Some((TAG_DATA, b"hi".to_vec()))
        );
        assert_eq!(
            read_frame(&mut r).await.unwrap(),
            Some((TAG_RESIZE, vec![0, 80, 0, 24]))
        );
        assert_eq!(read_frame(&mut r).await.unwrap(), None);

        let mut buf = Vec::new();
        write_json(&mut buf, &serde_json::json!({"a": 1}))
            .await
            .unwrap();
        buf.extend_from_slice(b"\n");
        write_json(&mut buf, &serde_json::json!({"b": 2}))
            .await
            .unwrap();
        let mut r = tokio::io::BufReader::new(&buf[..]);
        let a: serde_json::Value = read_json(&mut r).await.unwrap().unwrap();
        let b: serde_json::Value = read_json(&mut r).await.unwrap().unwrap();
        assert_eq!((a["a"].as_i64(), b["b"].as_i64()), (Some(1), Some(2)));
        assert!(read_json::<serde_json::Value, _>(&mut r)
            .await
            .unwrap()
            .is_none());
    }
}

//! Framing (docs/protocol.md): the stream header, JSON lines and
//! `[tag u8][len u32 BE][payload]` frames.

use serde::{de::DeserializeOwned, Serialize};
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
};

use jonggrang_sdk_core::frame;
#[cfg_attr(not(feature = "iroh"), allow(unused_imports))]
pub(crate) use jonggrang_sdk_core::frame::resize_payload;
pub use jonggrang_sdk_core::frame::{MAX_FRAME, TAG_DATA, TAG_ERROR, TAG_EXIT, TAG_RESIZE};
pub use jonggrang_sdk_core::STREAM_HEADER;

/// Longest JSON line this SDK reads (operator results can be large).
pub const MAX_LINE: usize = 16 << 20;

/// Writes `v` as one JSON line and flushes.
pub(crate) async fn write_json<T: Serialize + ?Sized, W: AsyncWrite + Unpin>(
    w: &mut W,
    v: &T,
) -> std::io::Result<()> {
    let line = frame::to_line(v).map_err(std::io::Error::other)?;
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
#[cfg_attr(not(feature = "iroh"), allow(dead_code))]
pub(crate) async fn write_frame<W: AsyncWrite + Unpin>(
    w: &mut W,
    tag: u8,
    payload: &[u8],
) -> std::io::Result<()> {
    let head = frame::header(tag, payload.len()).map_err(std::io::Error::other)?;
    w.write_all(&head).await?;
    w.write_all(payload).await?;
    w.flush().await
}

/// Reads one frame; `None` at a clean end of stream.
#[cfg_attr(not(feature = "iroh"), allow(dead_code))]
pub(crate) async fn read_frame<R: AsyncRead + Unpin>(
    r: &mut R,
) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut head = [0u8; frame::FRAME_HEADER];
    match r.read_exact(&mut head[..1]).await {
        Ok(_) => {}
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    r.read_exact(&mut head[1..]).await?;
    let (tag, len) = frame::parse_header(&head).map_err(std::io::Error::other)?;
    let mut payload = vec![0u8; len];
    r.read_exact(&mut payload).await?;
    Ok(Some((tag, payload)))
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

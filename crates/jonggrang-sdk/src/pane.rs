//! The pane stream: watch one candi pane live (a snapshot, then its raw
//! output, resizes and exit). Viewing only: input goes through
//! [`crate::Operator`]'s `pane_send` / `pane_keys`, and watching never
//! resizes the pane.

use std::pin::Pin;
use std::task::{Context, Poll};

use jonggrang_sdk_core::frame::{
    parse_exit, parse_resize, TAG_DATA, TAG_ERROR, TAG_EXIT, TAG_LAGGED, TAG_RESIZE, TAG_SNAPSHOT,
};
use tokio::sync::mpsc;

use crate::client::{Conn, StreamRead, StreamWrite};
use crate::error::{close, Error, Result};
use crate::wire;

pub use jonggrang_sdk_core::{PaneCursor, PaneRequest as PaneOptions, PaneSnapshot};

/// What a pane stream delivers.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum PaneEvent {
    /// The first event: the pane's size, cursor, scrollback and screen
    /// (ANSI rows). Render at this size.
    Snapshot(PaneSnapshot),
    /// Raw output (VT sequences), starting exactly where the snapshot
    /// ends: feed it to your terminal emulator.
    Data(Vec<u8>),
    /// The pane's new size.
    Resize {
        /// Columns.
        cols: u16,
        /// Rows.
        rows: u16,
    },
    /// The pane is gone; last event.
    Exit,
    /// This viewer fell behind the pane's output and was cut off; last
    /// event. Open a new stream (a fresh snapshot) to keep watching.
    Lagged,
}

/// The events of [`crate::Session::pane_stream`]: a
/// [`futures_core::Stream`] of `Result<PaneEvent>`, or [`PaneStream::next`]
/// without a stream library. Dropping it (or [`PaneStream::close`]) stops
/// watching.
#[derive(Debug)]
pub struct PaneStream {
    rx: mpsc::Receiver<Result<PaneEvent>>,
    task: tokio::task::JoinHandle<()>,
    conn: Conn,
}

impl PaneStream {
    pub(crate) async fn start(
        conn: Conn,
        mut send: StreamWrite,
        recv: StreamRead,
        opts: &PaneOptions,
    ) -> Result<PaneStream> {
        if let Err(e) = wire::write_json(&mut send, opts).await {
            return Err(conn.error(Error::Closed(e.to_string())).await);
        }
        let (tx, rx) = mpsc::channel(64);
        let c = conn.clone();
        let task = tokio::spawn(async move {
            // Kept open: finishing it tells the host to stop.
            let _send = send;
            let mut recv = recv;
            loop {
                let ev = match wire::read_frame(&mut recv).await {
                    Ok(Some((tag, p))) => match decode(tag, p) {
                        Some(ev) => ev,
                        None => continue,
                    },
                    Ok(None) => Err(c.error(Error::Closed("the pane stream ended".into())).await),
                    Err(e) => Err(c.error(Error::Closed(e.to_string())).await),
                };
                let last = !matches!(
                    ev,
                    Ok(PaneEvent::Snapshot(_) | PaneEvent::Data(_) | PaneEvent::Resize { .. })
                );
                if tx.send(ev).await.is_err() || last {
                    c.close(close::DONE, "done");
                    return;
                }
            }
        });
        Ok(PaneStream { rx, task, conn })
    }

    /// The next event; `None` after the last one ([`PaneEvent::Exit`],
    /// [`PaneEvent::Lagged`] or an error).
    pub async fn next(&mut self) -> Option<Result<PaneEvent>> {
        self.rx.recv().await
    }

    /// Stops watching (the pane keeps running).
    pub fn close(self) {}
}

/// One frame as an event; `None` for tags this SDK does not know
/// (protocol 1 is additive).
fn decode(tag: u8, p: Vec<u8>) -> Option<Result<PaneEvent>> {
    Some(match tag {
        TAG_SNAPSHOT => serde_json::from_slice(&p)
            .map(PaneEvent::Snapshot)
            .map_err(|e| Error::Protocol(format!("pane snapshot: {e}"))),
        TAG_DATA => Ok(PaneEvent::Data(p)),
        TAG_RESIZE => parse_resize(&p)
            .map(|(cols, rows)| PaneEvent::Resize { cols, rows })
            .ok_or_else(|| Error::Protocol("bad resize frame".into())),
        TAG_EXIT if parse_exit(&p).is_some() => Ok(PaneEvent::Exit),
        TAG_LAGGED => Ok(PaneEvent::Lagged),
        TAG_ERROR => Err(Error::Refused(String::from_utf8_lossy(&p).into_owned())),
        _ => return None,
    })
}

impl futures_core::Stream for PaneStream {
    type Item = Result<PaneEvent>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx)
    }
}

impl Drop for PaneStream {
    fn drop(&mut self) {
        self.task.abort();
        self.conn.close(close::DONE, "done");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_decode_to_events() {
        let snap = br#"{"cols":80,"rows":24,"screen":"$ "}"#.to_vec();
        match decode(TAG_SNAPSHOT, snap) {
            Some(Ok(PaneEvent::Snapshot(s))) => assert_eq!((s.cols, s.screen.as_str()), (80, "$ ")),
            other => panic!("{other:?}"),
        }
        assert_eq!(
            decode(TAG_DATA, b"hi".to_vec()).unwrap().unwrap(),
            PaneEvent::Data(b"hi".to_vec())
        );
        assert_eq!(
            decode(TAG_RESIZE, vec![0, 100, 0, 30]).unwrap().unwrap(),
            PaneEvent::Resize {
                cols: 100,
                rows: 30
            }
        );
        assert_eq!(
            decode(TAG_EXIT, vec![0; 4]).unwrap().unwrap(),
            PaneEvent::Exit
        );
        assert_eq!(
            decode(TAG_LAGGED, vec![]).unwrap().unwrap(),
            PaneEvent::Lagged
        );
        assert!(matches!(
            decode(TAG_ERROR, b"no pane".to_vec()),
            Some(Err(Error::Refused(m))) if m == "no pane"
        ));
        assert!(decode(99, vec![]).is_none());
    }
}

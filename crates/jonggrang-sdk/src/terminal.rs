//! The term stream: the host's candi UI (`jonggrang attach`) in a pty,
//! with input, output, resize and the exit status.

use iroh::endpoint::{Connection, RecvStream, SendStream};
use serde::Serialize;

use crate::client::conn_error;
use crate::error::{close, Error, Result};
use crate::wire;

/// What to open with [`crate::Session::terminal_with`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TermOptions {
    /// Columns, at least 1.
    pub cols: u16,
    /// Rows, at least 1.
    pub rows: u16,
    /// A candi session name (letters, digits, `-`, `_`, `.`); `None`:
    /// the one `attach` picks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// `$TERM` for the pty (default `xterm-256color`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
}

impl TermOptions {
    /// `cols` × `rows`, default session and `$TERM`.
    pub fn new(cols: u16, rows: u16) -> Self {
        TermOptions {
            cols,
            rows,
            session: None,
            term: None,
        }
    }

    /// Attach to this candi session.
    pub fn session(mut self, name: impl Into<String>) -> Self {
        self.session = Some(name.into());
        self
    }

    /// Use this `$TERM`.
    pub fn term(mut self, term: impl Into<String>) -> Self {
        self.term = Some(term.into());
        self
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.cols == 0 || self.rows == 0 {
            return Err(Error::Invalid(format!(
                "terminal size {}x{} (both must be at least 1)",
                self.cols, self.rows
            )));
        }
        if let Some(s) = &self.session {
            let ok = !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            if !ok {
                return Err(Error::Invalid(format!("candi session name {s:?}")));
            }
        }
        Ok(())
    }
}

/// What the host sent on a terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TermEvent {
    /// Screen bytes (VT sequences): write them to your terminal emulator.
    Output(Vec<u8>),
    /// The attach exited with this status (128 + signal when killed); last event.
    Exit(i32),
}

/// A terminal on the host. Write keyboard bytes, read screen bytes, resize.
/// [`Terminal::split`] gives halves for separate tasks.
#[derive(Debug)]
pub struct Terminal {
    writer: TermWriter,
    reader: TermReader,
}

/// The input half of a [`Terminal`].
#[derive(Debug)]
pub struct TermWriter {
    conn: Connection,
    send: SendStream,
}

/// The output half of a [`Terminal`].
#[derive(Debug)]
pub struct TermReader {
    conn: Connection,
    recv: RecvStream,
    done: bool,
}

impl Terminal {
    pub(crate) async fn start(
        conn: Connection,
        mut send: SendStream,
        recv: RecvStream,
        opts: &TermOptions,
    ) -> Result<Terminal> {
        if let Err(e) = wire::write_json(&mut send, opts).await {
            return Err(conn_error(&conn, Error::Closed(e.to_string())).await);
        }
        Ok(Terminal {
            writer: TermWriter {
                conn: conn.clone(),
                send,
            },
            reader: TermReader {
                conn,
                recv,
                done: false,
            },
        })
    }

    /// Sends keyboard bytes.
    pub async fn write(&mut self, input: &[u8]) -> Result<()> {
        self.writer.write(input).await
    }

    /// Tells the host the new size.
    pub async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        self.writer.resize(cols, rows).await
    }

    /// The next thing the host sent; `None` once the terminal ended.
    pub async fn read(&mut self) -> Result<Option<TermEvent>> {
        self.reader.read().await
    }

    /// Detaches (the candi session keeps running on the host).
    pub async fn detach(self) {
        self.writer.detach().await
    }

    /// Input and output halves, for separate tasks.
    pub fn split(self) -> (TermWriter, TermReader) {
        (self.writer, self.reader)
    }
}

impl TermWriter {
    /// Sends keyboard bytes (in frames of at most 1 MiB).
    pub async fn write(&mut self, input: &[u8]) -> Result<()> {
        for chunk in input.chunks(wire::MAX_FRAME) {
            self.frame(wire::TAG_DATA, chunk).await?;
        }
        Ok(())
    }

    /// Tells the host the new size.
    pub async fn resize(&mut self, cols: u16, rows: u16) -> Result<()> {
        if cols == 0 || rows == 0 {
            return Err(Error::Invalid(format!("terminal size {cols}x{rows}")));
        }
        self.frame(wire::TAG_RESIZE, &wire::resize_payload(cols, rows))
            .await
    }

    async fn frame(&mut self, tag: u8, payload: &[u8]) -> Result<()> {
        if let Err(e) = wire::write_frame(&mut self.send, tag, payload).await {
            return Err(conn_error(&self.conn, Error::Closed(e.to_string())).await);
        }
        Ok(())
    }

    /// Finishes the input side: the host hangs up the attach (the candi
    /// session keeps running), then closes the connection.
    pub async fn detach(mut self) {
        let _ = self.send.finish();
        let _ = tokio::time::timeout(std::time::Duration::from_secs(1), self.send.stopped()).await;
        self.conn.close(close::DONE.into(), b"detached");
    }
}

impl TermReader {
    /// The next thing the host sent; `None` once the terminal ended. A
    /// refusal (bad size, session or `$TERM`) is [`Error::Refused`]; the
    /// host refusing the stream kind is a typed error such as
    /// [`Error::ModeTooLow`].
    pub async fn read(&mut self) -> Result<Option<TermEvent>> {
        loop {
            if self.done {
                return Ok(None);
            }
            let frame = match wire::read_frame(&mut self.recv).await {
                Ok(f) => f,
                Err(e) => {
                    self.done = true;
                    return Err(conn_error(&self.conn, Error::Closed(e.to_string())).await);
                }
            };
            match frame {
                None => {
                    self.done = true;
                    return Ok(None);
                }
                Some((wire::TAG_DATA, d)) => return Ok(Some(TermEvent::Output(d))),
                Some((wire::TAG_EXIT, d)) if d.len() == 4 => {
                    self.done = true;
                    return Ok(Some(TermEvent::Exit(i32::from_be_bytes([
                        d[0], d[1], d[2], d[3],
                    ]))));
                }
                Some((wire::TAG_ERROR, d)) => {
                    self.done = true;
                    return Err(Error::Refused(String::from_utf8_lossy(&d).into_owned()));
                }
                // Unknown tags: ignore (protocol 1 is additive).
                Some(_) => continue,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_checked_and_serialised() {
        assert!(TermOptions::new(0, 10).check().is_err());
        assert!(TermOptions::new(80, 24)
            .session("bad name")
            .check()
            .is_err());
        let o = TermOptions::new(80, 24).session("work-1").term("xterm");
        o.check().unwrap();
        assert_eq!(
            serde_json::to_value(&o).unwrap(),
            serde_json::json!({"cols": 80, "rows": 24, "session": "work-1", "term": "xterm"})
        );
        assert_eq!(
            serde_json::to_value(TermOptions::new(1, 2)).unwrap(),
            serde_json::json!({"cols": 1, "rows": 2})
        );
    }
}

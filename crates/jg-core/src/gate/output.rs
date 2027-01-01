//! The last gate output of each task, kept in the ledger (`meta` key
//! `gate_output:<task>`) with the gate's outcome, so the operator's
//! `gate_log` can still answer when the log file under `.jonggrang/gates/`
//! was cleaned, or the gate ran in another checkout or an isolated copy
//! whose logs this project root does not have.
//!
//! [`super::run_task_gate`] notes the tail of every run it makes on the
//! current thread ([`note`]); `finish` takes the note of the run that
//! decided the outcome ([`take`]) and writes it in the same transaction as
//! the outcome.

use serde::{Deserialize, Serialize};
use std::cell::RefCell;

/// Most output kept per task: the last 64 KiB, cut at a line start.
pub const KEEP_BYTES: usize = 65536;

/// The `meta` key of `task`'s last gate output.
pub fn key(task: &str) -> String {
    format!("gate_output:{task}")
}

/// One task's last gate output, as the ledger keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GateOutput {
    /// When the gate finished (seconds since the epoch).
    pub at: i64,
    pub passed: bool,
    /// Which run: `shared` or `isolated`.
    pub run: String,
    /// How it ended, e.g. `exit code 1`.
    pub exit: String,
    /// The whole output's size in bytes.
    pub bytes: u64,
    /// Only the last [`KEEP_BYTES`] are kept.
    pub truncated: bool,
    /// The kept text (lossy UTF-8, not redacted).
    pub text: String,
}

thread_local! {
    static LAST: RefCell<Option<GateOutput>> = const { RefCell::new(None) };
}

/// Note the output of a gate run on this thread (replacing an earlier one).
pub(crate) fn note(run: &str, exit: super::summary::Exit, output: &[u8]) {
    let (text, truncated) = tail(output, KEEP_BYTES);
    let out = GateOutput {
        at: crate::now(),
        passed: exit == super::summary::Exit::Code(0),
        run: run.to_string(),
        exit: exit.to_string(),
        bytes: output.len() as u64,
        truncated,
        text,
    };
    LAST.with(|l| l.replace(Some(out)));
}

/// Take this thread's last noted gate output.
pub(crate) fn take() -> Option<GateOutput> {
    LAST.with(|l| l.take())
}

/// The last `max` bytes of `buf`, from the first line start inside them
/// when cut.
pub fn tail(buf: &[u8], max: usize) -> (String, bool) {
    if buf.len() <= max {
        return (String::from_utf8_lossy(buf).into_owned(), false);
    }
    let mut part = &buf[buf.len() - max..];
    if let Some(i) = part.iter().position(|b| *b == b'\n') {
        part = &part[i + 1..];
    }
    (String::from_utf8_lossy(part).into_owned(), true)
}

impl crate::SqliteLedger {
    /// `task`'s last gate output kept in the ledger, if its gate ran since
    /// the ledger kept them.
    pub fn last_gate_output(&self, task: &str) -> jg_proto::Result<Option<GateOutput>> {
        Ok(self
            .get_meta(&key(task))?
            .and_then(|v| serde_json::from_str(&v).ok()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_cuts_at_a_line_start() {
        let (t, cut) = tail(b"aaaa\nbbbb\ncc", 6);
        assert!(cut);
        assert_eq!(t, "cc");
        let (t, cut) = tail(b"short", 64);
        assert!(!cut);
        assert_eq!(t, "short");
    }

    #[test]
    fn note_and_take() {
        note("shared", super::super::summary::Exit::Code(2), b"boom\n");
        let o = take().expect("noted");
        assert!(!o.passed);
        assert_eq!(o.exit, "exit code 2");
        assert_eq!(o.text, "boom\n");
        assert!(take().is_none());
    }
}

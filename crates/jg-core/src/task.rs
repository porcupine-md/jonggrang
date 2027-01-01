//! Checkpoint notes on a task (`task_note`), and the board's one-time
//! request for one when an agent's context fills up.
//!
//! A note is a `task.note` event on the task: its data holds the text. The
//! latest one is shown to whoever holds the task next (`task_next`,
//! `task_get`), and `task_handoff` reuses it when it gets no note of its own.
//! The board's request is a `meta` mark per task and agent
//! ([`checkpoint_key`]), so each agent is asked at most once per task.

use crate::{tx_emit, tx_get_task, SqliteLedger};
use jg_proto::{Error, Result, TaskStatus};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::json;

/// Event kind of a checkpoint note.
pub const NOTE_EVENT: &str = "task.note";
/// Event kind of the board's request for one.
pub const ASKED_EVENT: &str = "task.checkpoint_asked";
/// Longest note kept, in chars.
pub const NOTE_MAX_CHARS: usize = 4000;

/// The latest checkpoint note of a task.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TaskNote {
    /// Agent id of its writer.
    pub by: String,
    /// Unix seconds.
    pub at: i64,
    pub text: String,
}

/// `meta` key marking that `agent` was asked for a checkpoint on `task`.
pub fn checkpoint_key(task: &str, agent: &str) -> String {
    format!("checkpoint.asked.{task}.{agent}")
}

impl SqliteLedger {
    /// Store `text` as the checkpoint note of task `id`, written by agent
    /// id `agent`. Refused for a finished task, an empty or secret-looking
    /// text; a text over [`NOTE_MAX_CHARS`] is cut.
    pub fn add_task_note(&self, id: &str, agent: &str, text: &str) -> Result<TaskNote> {
        let text = text.trim();
        if text.is_empty() {
            return Err(Error::Refused("the note is empty".into()));
        }
        if let Some(why) = jg_hook::security::looks_secret(text) {
            return Err(Error::Refused(format!(
                "the note looks like it holds a secret ({why}); leave it out"
            )));
        }
        let text: String = if text.chars().count() > NOTE_MAX_CHARS {
            let mut t: String = text.chars().take(NOTE_MAX_CHARS).collect();
            t.push('…');
            t
        } else {
            text.to_string()
        };
        self.write(|tx| {
            let t = tx_get_task(tx, id)?;
            if t.status.is_finished() {
                return Err(Error::Refused(format!(
                    "task {id} is {}: notes are for unfinished tasks",
                    t.status.as_str()
                )));
            }
            tx_emit(
                tx,
                NOTE_EVENT,
                Some(id),
                Some(agent),
                &json!({ "text": text }),
            )?;
            Ok(())
        })?;
        Ok(TaskNote {
            by: agent.to_string(),
            at: crate::now(),
            text,
        })
    }

    /// The latest checkpoint note of task `id`, if any.
    pub fn task_note(&self, id: &str) -> Result<Option<TaskNote>> {
        self.read(|tx| {
            let row: Option<(i64, Option<String>, String)> = tx
                .query_row(
                    "SELECT at, agent, data FROM events WHERE task_id = ?1 AND kind = ?2 \
                     ORDER BY seq DESC LIMIT 1",
                    params![id, NOTE_EVENT],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| Error::Other(format!("task note: {e}")))?;
            Ok(row.and_then(|(at, by, data)| {
                let v: serde_json::Value = serde_json::from_str(&data).ok()?;
                Some(TaskNote {
                    by: by.unwrap_or_default(),
                    at,
                    text: v["text"].as_str()?.to_string(),
                })
            }))
        })
    }

    /// Mark that `agent` is asked for a checkpoint on `task` now. True the
    /// first time; false when it was already asked (ask once per task).
    pub fn ask_checkpoint(&self, task: &str, agent: &str, context_pct: u8) -> Result<bool> {
        let key = checkpoint_key(task, agent);
        self.write(|tx| {
            let n = tx
                .execute(
                    "INSERT OR IGNORE INTO meta (key, value) VALUES (?1, ?2)",
                    params![key, crate::now().to_string()],
                )
                .map_err(|e| Error::Other(format!("checkpoint mark: {e}")))?;
            if n == 1 {
                tx_emit(
                    tx,
                    ASKED_EVENT,
                    Some(task),
                    Some(agent),
                    &json!({ "context": context_pct }),
                )?;
            }
            Ok(n == 1)
        })
    }
}

/// Is `s` a task status a checkpoint can be asked for (the task is in hand)?
pub fn in_hand(s: TaskStatus) -> bool {
    matches!(s, TaskStatus::Claimed | TaskStatus::Running)
}

#[path = "task/meta.rs"]
pub mod meta;

#[cfg(test)]
#[path = "task/tests.rs"]
mod tests;

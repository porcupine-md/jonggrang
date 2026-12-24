use std::collections::HashMap;

use super::{TerminalId, TerminalRuntime};

/// Extra resume attempts for a pane whose handoff resume did not take.
#[cfg(unix)]
const HANDOFF_RESUME_RETRIES: usize = 2;

/// Server-owned live terminal runtimes, keyed by durable terminal id.
///
/// This sits outside `AppState` so pure state can stay focused on workspace,
/// pane, and terminal metadata while the server/application layer owns PTYs,
/// parser backends, detector tasks, and channels.
#[derive(Default)]
pub(crate) struct TerminalRuntimeRegistry {
    runtimes: HashMap<TerminalId, TerminalRuntime>,
}

impl TerminalRuntimeRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn get(&self, terminal_id: &TerminalId) -> Option<&TerminalRuntime> {
        self.runtimes.get(terminal_id)
    }

    pub(crate) fn insert(
        &mut self,
        terminal_id: TerminalId,
        runtime: TerminalRuntime,
    ) -> Option<TerminalRuntime> {
        self.runtimes.insert(terminal_id, runtime)
    }

    pub(crate) fn remove(&mut self, terminal_id: &TerminalId) -> Option<TerminalRuntime> {
        self.runtimes.remove(terminal_id)
    }

    pub(crate) fn values(&self) -> impl Iterator<Item = &TerminalRuntime> {
        self.runtimes.values()
    }

    #[cfg(unix)]
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&TerminalId, &TerminalRuntime)> {
        self.runtimes.iter()
    }

    /// Resume the PTY reader of every runtime after a handoff import (each
    /// pane, whatever tab it is in or whether a client shows it), retrying a
    /// pane whose resume did not take. Returns the terminals still stalled.
    #[cfg(unix)]
    pub(crate) fn resume_handoff_readers(&self) -> Vec<TerminalId> {
        let all: Vec<TerminalId> = self.runtimes.keys().cloned().collect();
        for runtime in self.runtimes.values() {
            runtime.set_handoff_reader_paused(false);
        }
        self.retry_stalled_handoff_readers(&all, HANDOFF_RESUME_RETRIES)
    }

    /// Of `terminal_ids`, the runtimes whose reader is still stalled after
    /// up to `retries` more resume attempts.
    #[cfg(unix)]
    pub(crate) fn retry_stalled_handoff_readers(
        &self,
        terminal_ids: &[TerminalId],
        retries: usize,
    ) -> Vec<TerminalId> {
        let stalled = |id: &&TerminalId| {
            self.runtimes
                .get(*id)
                .is_some_and(|runtime| runtime.handoff_reader_stalled())
        };
        let mut left: Vec<TerminalId> = terminal_ids.iter().filter(stalled).cloned().collect();
        for _ in 0..retries {
            if left.is_empty() {
                break;
            }
            for id in &left {
                if let Some(runtime) = self.runtimes.get(id) {
                    runtime.set_handoff_reader_paused(false);
                }
            }
            left = left.iter().filter(stalled).cloned().collect();
        }
        left
    }

    #[cfg(unix)]
    pub(crate) fn assume_handoff_ownership(&mut self) {
        for runtime in self.runtimes.values_mut() {
            runtime.assume_handoff_ownership();
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.runtimes.len()
    }

    #[cfg(unix)]
    pub(crate) fn nudge_child_redraw_after_handoff(&self) {
        for runtime in self.runtimes.values() {
            runtime.nudge_child_redraw_after_handoff();
        }
    }

    #[cfg(unix)]
    pub(crate) fn drain_for_handoff(
        &mut self,
    ) -> impl Iterator<Item = (TerminalId, TerminalRuntime)> + '_ {
        self.runtimes.drain()
    }

    #[cfg(test)]
    pub(crate) fn drain(&mut self) -> impl Iterator<Item = (TerminalId, TerminalRuntime)> + '_ {
        self.runtimes.drain()
    }
}

impl From<HashMap<TerminalId, TerminalRuntime>> for TerminalRuntimeRegistry {
    fn from(runtimes: HashMap<TerminalId, TerminalRuntime>) -> Self {
        Self { runtimes }
    }
}

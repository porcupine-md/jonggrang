use std::collections::HashMap;

use super::{TerminalId, TerminalRuntime};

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

    /// Ask the PTY reader of every runtime to resume after a handoff import
    /// (each pane, whatever tab it is in or whether a client shows it). Never
    /// waits on a reader: a wedged one is left to the server's watchdog.
    #[cfg(unix)]
    pub(crate) fn resume_handoff_readers(&self) {
        for runtime in self.runtimes.values() {
            runtime.request_handoff_resume();
        }
    }

    /// The runtimes whose reader is still stalled after a handoff
    /// (non-blocking: reads each actor's mirrored state).
    #[cfg(unix)]
    pub(crate) fn stalled_handoff_readers(&self) -> Vec<TerminalId> {
        self.runtimes
            .iter()
            .filter(|(_, runtime)| runtime.handoff_reader_stalled())
            .map(|(terminal_id, _)| terminal_id.clone())
            .collect()
    }

    /// Ask the readers of `terminal_ids` to resume again, without waiting.
    #[cfg(unix)]
    pub(crate) fn request_handoff_resume(&self, terminal_ids: &[TerminalId]) {
        for terminal_id in terminal_ids {
            if let Some(runtime) = self.runtimes.get(terminal_id) {
                runtime.request_handoff_resume();
            }
        }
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

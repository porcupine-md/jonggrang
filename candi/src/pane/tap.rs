//! Output taps: viewers of one pane's raw PTY output (`pane.subscribe`).
//!
//! A tap is registered under the pane's terminal lock together with a
//! snapshot of the screen, so the bytes it then receives continue exactly
//! where the snapshot ends. Viewers never resize the pane: they get the
//! pane's size in the snapshot and a [`PaneTapEvent::Resize`] when it
//! changes. A viewer that falls [`TAP_CAPACITY`] chunks behind is cut off
//! (its channel closes) and resubscribes for a fresh snapshot.

use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};

/// Chunks a tap may queue before it is dropped as too slow.
pub(crate) const TAP_CAPACITY: usize = 1024;

/// What a tap receives after its snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaneTapEvent {
    /// Raw PTY output, ANSI sequences included.
    Data(Vec<u8>),
    /// The pane now has this size.
    Resize { cols: u16, rows: u16 },
}

/// The pane's state at subscription time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PaneTapSnapshot {
    pub cols: u16,
    pub rows: u16,
    pub alternate_screen: bool,
    pub cursor: Option<super::TerminalCursorState>,
    /// History above the screen, ANSI, rows separated by `\n` (oldest first).
    pub scrollback: String,
    /// The screen's rows, ANSI, separated by `\n`.
    pub screen: String,
    pub title: Option<String>,
}

/// The taps of one pane.
#[derive(Default)]
pub(crate) struct Taps {
    senders: Vec<SyncSender<PaneTapEvent>>,
}

impl Taps {
    /// A new tap.
    pub(crate) fn add(&mut self) -> Receiver<PaneTapEvent> {
        self.add_with_capacity(TAP_CAPACITY)
    }

    pub(crate) fn add_with_capacity(&mut self, capacity: usize) -> Receiver<PaneTapEvent> {
        let (tx, rx) = sync_channel(capacity.max(1));
        self.senders.push(tx);
        rx
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.senders.is_empty()
    }

    /// Sends `event` to every tap; drops taps that are gone or too slow.
    pub(crate) fn send(&mut self, event: &PaneTapEvent) {
        self.senders.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_) | TrySendError::Disconnected(_)) => false,
        });
    }
}

/// Receivers between the app thread that made them and the socket thread
/// that streams them, by token.
static PARKED: std::sync::Mutex<Vec<(u64, Receiver<PaneTapEvent>)>> =
    std::sync::Mutex::new(Vec::new());
static NEXT_TOKEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Parks `rx` until [`take`]; returns its token.
pub(crate) fn park(rx: Receiver<PaneTapEvent>) -> u64 {
    let token = NEXT_TOKEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
    // A reply nobody streamed leaves its receiver behind: keep only a few.
    if parked.len() >= 64 {
        parked.remove(0);
    }
    parked.push((token, rx));
    token
}

/// The receiver parked under `token`.
pub(crate) fn take(token: u64) -> Option<Receiver<PaneTapEvent>> {
    let mut parked = PARKED.lock().unwrap_or_else(|e| e.into_inner());
    let i = parked.iter().position(|(t, _)| *t == token)?;
    Some(parked.remove(i).1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_get_events_and_slow_or_gone_taps_are_dropped() {
        let mut taps = Taps::default();
        let fast = taps.add();
        let slow = taps.add_with_capacity(1);
        let gone = taps.add();
        drop(gone);
        taps.send(&PaneTapEvent::Data(b"a".to_vec()));
        assert_eq!(taps.senders.len(), 2);
        taps.send(&PaneTapEvent::Resize { cols: 3, rows: 2 });
        assert_eq!(taps.senders.len(), 1, "the full tap is cut off");
        assert_eq!(fast.try_recv().unwrap(), PaneTapEvent::Data(b"a".to_vec()));
        assert_eq!(
            fast.try_recv().unwrap(),
            PaneTapEvent::Resize { cols: 3, rows: 2 }
        );
        assert_eq!(slow.try_recv().unwrap(), PaneTapEvent::Data(b"a".to_vec()));
        assert!(slow.recv().is_err(), "a dropped tap's channel closes");
    }
}

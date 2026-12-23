//! Compact mode on a small terminal ([ui] `auto_compact`).
//!
//! Below `auto_compact_width` columns OR `auto_compact_height` rows the client
//! collapses the sidebar (unless the user toggled it by hand) and, for every
//! jonggrang project among the session's panes, runs `jonggrang compact on`
//! on the server (workers hidden, board in its own `board` tab). Compact mode
//! ends only once the terminal is [`LEAVE_EXTRA_COLS`] columns AND
//! [`LEAVE_EXTRA_ROWS`] rows past the thresholds (hysteresis). A change must
//! hold for [`DEBOUNCE`] before it applies, so dragging a window edge does
//! not flap. The mobile layout keeps its own behaviour: at or below its width
//! compact mode neither starts nor ends.
//!
//! The server's compact state is shared by every client attached to the
//! project: the last client whose size changed wins.

use super::*;

/// How long a size must stay on the other side of a threshold.
pub(super) const DEBOUNCE: std::time::Duration = std::time::Duration::from_secs(1);
/// Compact mode ends only this many columns past `auto_compact_width`…
pub(super) const LEAVE_EXTRA_COLS: u16 = 10;
/// …and this many rows past `auto_compact_height`.
pub(super) const LEAVE_EXTRA_ROWS: u16 = 5;

const TOAST_TITLE: &str = "Compact mode";
const TOAST_BODY: &str = "workers hidden, board in tab 'board'";

/// Client-side compact state.
#[derive(Debug, Default)]
pub(crate) struct AutoCompact {
    /// Compact mode is on.
    pub(super) active: bool,
    /// A wanted change and since when it has been wanted.
    pending: Option<(bool, std::time::Instant)>,
    /// Compact mode collapsed the sidebar (restored when it ends).
    pub(super) collapsed_sidebar: bool,
    /// Projects `jonggrang compact on` was sent for, per server.
    pub(super) roots: Vec<(ClientEndpointId, String)>,
}

/// Whether a `cols`×`rows` terminal wants compact mode, given whether it is
/// on now (hysteresis: leaving needs the extra margin).
pub(super) fn wants_compact(active: bool, cols: u16, rows: u16, width: u16, height: u16) -> bool {
    if active {
        cols < width.saturating_add(LEAVE_EXTRA_COLS)
            || rows < height.saturating_add(LEAVE_EXTRA_ROWS)
    } else {
        cols < width || rows < height
    }
}

impl AutoCompact {
    /// Debounce: the state to switch to now, if `want` has held long enough.
    pub(super) fn settle(&mut self, want: bool, now: std::time::Instant) -> Option<bool> {
        if want == self.active {
            self.pending = None;
            return None;
        }
        match self.pending {
            Some((pending, since)) if pending == want => {
                if now.duration_since(since) >= DEBOUNCE {
                    self.pending = None;
                    Some(want)
                } else {
                    None
                }
            }
            _ => {
                self.pending = Some((want, now));
                None
            }
        }
    }
}

impl ClientShellState {
    /// Timer tick: enter or leave compact mode for the last composed size,
    /// and send `jonggrang compact on` to projects that appeared meanwhile.
    pub(crate) fn tick_auto_compact(
        &mut self,
        now: std::time::Instant,
        outcome: &mut ClientShellInput,
    ) {
        let Some((cols, rows)) = self.last_composed_size else {
            return;
        };
        let active = self.auto_compact.active;
        let want = if !self.config.auto_compact {
            false
        } else if cols <= self.config.mobile_width_threshold {
            // The mobile layout takes precedence: no change below its width.
            active
        } else {
            wants_compact(
                active,
                cols,
                rows,
                self.config.auto_compact_width,
                self.config.auto_compact_height,
            )
        };
        match self.auto_compact.settle(want, now) {
            Some(true) => self.enter_compact(outcome),
            Some(false) => self.leave_compact(outcome),
            None if self.auto_compact.active => self.compact_new_projects(outcome),
            None => {}
        }
    }

    fn enter_compact(&mut self, outcome: &mut ClientShellInput) {
        self.auto_compact.active = true;
        if !self.sidebar_collapsed && !self.sidebar_collapsed_manual {
            self.set_compact_sidebar(true, outcome);
            self.auto_compact.collapsed_sidebar = true;
        }
        self.compact_new_projects(outcome);
    }

    fn leave_compact(&mut self, outcome: &mut ClientShellInput) {
        self.auto_compact.active = false;
        // A toggle by hand during compact mode wins over the restore.
        if std::mem::take(&mut self.auto_compact.collapsed_sidebar)
            && self.sidebar_collapsed
            && !self.sidebar_collapsed_manual
        {
            self.set_compact_sidebar(false, outcome);
        }
        let endpoint_id = self.active_endpoint_id.clone();
        for (endpoint, root) in std::mem::take(&mut self.auto_compact.roots) {
            // A project on another server is left alone: its client is not active.
            if endpoint == endpoint_id {
                self.run_compact(root, "off", outcome);
            }
        }
    }

    fn set_compact_sidebar(&mut self, collapsed: bool, outcome: &mut ClientShellInput) {
        self.sidebar_collapsed = collapsed;
        self.invalidate_pane_surface();
        outcome.repaint = true;
        outcome.resize = true;
    }

    /// The jonggrang projects of the session's panes (as the server
    /// resolved them), in pane order.
    pub(super) fn session_projects(&self) -> Vec<String> {
        let Some(snapshot) = self.snapshot.as_deref() else {
            return Vec::new();
        };
        let roots = Self::server_roots(&self.jonggrang_servers, &self.active_endpoint_id);
        let mut out: Vec<String> = Vec::new();
        for pane in &snapshot.panes {
            if let Some(root) = super::jonggrang::pane_project_root(pane, roots) {
                if !out.contains(&root) {
                    out.push(root);
                }
            }
        }
        out
    }

    /// `jonggrang compact on` for each project not sent yet. Plain candi
    /// sessions have none, so they get only the sidebar part.
    fn compact_new_projects(&mut self, outcome: &mut ClientShellInput) {
        let endpoint_id = self.active_endpoint_id.clone();
        let fresh: Vec<String> = self
            .session_projects()
            .into_iter()
            .filter(|root| {
                !self
                    .auto_compact
                    .roots
                    .iter()
                    .any(|(e, r)| *e == endpoint_id && r == root)
            })
            .collect();
        if fresh.is_empty() {
            return;
        }
        for root in fresh {
            self.auto_compact
                .roots
                .push((endpoint_id.clone(), root.clone()));
            self.run_compact(root, "on", outcome);
        }
        self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, TOAST_TITLE, TOAST_BODY, 4);
        outcome.repaint = true;
    }

    fn run_compact(&mut self, root: String, action: &str, outcome: &mut ClientShellInput) {
        self.start_jonggrang(
            root,
            vec!["compact".to_owned(), action.to_owned()],
            super::jonggrang::JonggrangPurpose::Quiet {
                title: format!("jonggrang compact {action}"),
            },
            outcome,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thresholds_and_hysteresis() {
        // Enter below either threshold.
        assert!(wants_compact(false, 139, 50, 140, 35));
        assert!(wants_compact(false, 200, 34, 140, 35));
        assert!(!wants_compact(false, 140, 35, 140, 35));
        // Leave only past both margins.
        assert!(wants_compact(true, 145, 50, 140, 35));
        assert!(wants_compact(true, 200, 39, 140, 35));
        assert!(!wants_compact(true, 150, 40, 140, 35));
    }

    #[test]
    fn a_change_must_hold_for_the_debounce() {
        let t0 = std::time::Instant::now();
        let mut c = AutoCompact::default();
        assert_eq!(c.settle(true, t0), None);
        assert_eq!(c.settle(true, t0 + DEBOUNCE / 2), None);
        // Back to normal size before the debounce: nothing happens.
        assert_eq!(c.settle(false, t0 + DEBOUNCE / 2), None);
        assert_eq!(c.settle(true, t0 + DEBOUNCE), None, "the clock restarts");
        assert_eq!(c.settle(true, t0 + DEBOUNCE * 2), Some(true));
    }
}

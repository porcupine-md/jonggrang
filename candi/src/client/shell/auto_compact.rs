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
    /// Projects `jonggrang compact on` was sent for, per server, until their
    /// `off` succeeds. Only the active server is reachable, so a project on
    /// another one waits until that server is active (and online) again.
    pub(super) roots: Vec<CompactRoot>,
    /// The active server and whether it was online at the last tick: a
    /// change is an activation, which retries failed `off`s.
    seen: Option<(ClientEndpointId, bool)>,
}

/// A project compact mode turned on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompactRoot {
    pub(super) endpoint_id: ClientEndpointId,
    pub(super) root: String,
    pub(super) off: OffState,
}

/// Where a project's `jonggrang compact off` stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OffState {
    /// Compact, as wanted.
    No,
    /// Wanted: sent while its server is active and no `off` is in flight.
    Wanted,
    /// The last `off` failed: retried when its server is next activated.
    Failed,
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
        self.note_endpoint_activation();
        match self.auto_compact.settle(want, now) {
            Some(true) => self.enter_compact(outcome),
            Some(false) => self.leave_compact(outcome),
            None if self.auto_compact.active => self.compact_new_projects(outcome),
            None => {}
        }
        if !self.auto_compact.active {
            self.send_wanted_offs(outcome);
        }
    }

    /// A server became active, or the active one came back online: its
    /// failed `off`s are wanted again.
    fn note_endpoint_activation(&mut self) {
        let endpoint_id = self.active_endpoint_id.clone();
        let online = self.endpoint_is_online(&endpoint_id);
        let now = Some((endpoint_id.clone(), online));
        if self.auto_compact.seen == now {
            return;
        }
        self.auto_compact.seen = now;
        if online {
            for entry in &mut self.auto_compact.roots {
                if entry.endpoint_id == endpoint_id && entry.off == OffState::Failed {
                    entry.off = OffState::Wanted;
                }
            }
        }
    }

    /// `jonggrang compact off` for the active server's projects that want
    /// it and have none in flight.
    fn send_wanted_offs(&mut self, outcome: &mut ClientShellInput) {
        let endpoint_id = self.active_endpoint_id.clone();
        if !self.endpoint_is_online(&endpoint_id) {
            return;
        }
        let due: Vec<String> = self
            .auto_compact
            .roots
            .iter()
            .filter(|entry| entry.endpoint_id == endpoint_id && entry.off == OffState::Wanted)
            .map(|entry| entry.root.clone())
            .filter(|root| !self.compact_off_in_flight(&endpoint_id, root))
            .collect();
        for root in due {
            self.start_jonggrang(
                root.clone(),
                vec!["compact".to_owned(), "off".to_owned()],
                super::jonggrang::JonggrangPurpose::CompactOff {
                    endpoint_id: endpoint_id.clone(),
                    root,
                },
                outcome,
            );
        }
    }

    /// An `off` for `root` is being started or polled. A request whose
    /// answer was dropped (its server was switched away) is not, so it is
    /// sent again.
    fn compact_off_in_flight(&self, endpoint_id: &ClientEndpointId, root: &str) -> bool {
        let ours = |purpose: &super::jonggrang::JonggrangPurpose| {
            matches!(
                purpose,
                super::jonggrang::JonggrangPurpose::CompactOff { endpoint_id: e, root: r }
                    if e == endpoint_id && r == root
            )
        };
        self.jonggrang_jobs.iter().any(|job| ours(&job.purpose))
            || self.pending_requests.values().any(|pending| {
                matches!(
                    &pending.kind,
                    PendingEndpointKind::Jonggrang(super::jonggrang::JonggrangRequest::Start {
                        purpose
                    }) if ours(purpose)
                )
            })
    }

    /// An `off` ended: forget the project once it succeeded.
    pub(super) fn compact_off_finished(
        &mut self,
        endpoint_id: &ClientEndpointId,
        root: &str,
        success: bool,
    ) {
        let index = self
            .auto_compact
            .roots
            .iter()
            .position(|entry| &entry.endpoint_id == endpoint_id && entry.root == root);
        let Some(index) = index else {
            return;
        };
        if success {
            // Compact again meanwhile: the next tick sends a fresh `on`.
            self.auto_compact.roots.remove(index);
        } else if self.auto_compact.roots[index].off == OffState::Wanted {
            self.auto_compact.roots[index].off = OffState::Failed;
        }
    }

    fn enter_compact(&mut self, outcome: &mut ClientShellInput) {
        self.auto_compact.active = true;
        // Projects whose `off` has not gone out yet are still compact.
        let endpoint_id = self.active_endpoint_id.clone();
        let roots = std::mem::take(&mut self.auto_compact.roots);
        self.auto_compact.roots = roots
            .into_iter()
            .map(|mut entry| {
                let in_flight = entry.off == OffState::Wanted
                    && entry.endpoint_id == endpoint_id
                    && self.compact_off_in_flight(&entry.endpoint_id, &entry.root);
                if !in_flight {
                    entry.off = OffState::No;
                }
                entry
            })
            .collect();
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
        // Every server's projects want `off`; the tick sends the active
        // server's now and the others' once their server is active again.
        for entry in &mut self.auto_compact.roots {
            entry.off = OffState::Wanted;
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
                    .any(|entry| entry.endpoint_id == endpoint_id && &entry.root == root)
            })
            .collect();
        if fresh.is_empty() {
            return;
        }
        for root in fresh {
            self.auto_compact.roots.push(CompactRoot {
                endpoint_id: endpoint_id.clone(),
                root: root.clone(),
                off: OffState::No,
            });
            self.start_jonggrang(
                root,
                vec!["compact".to_owned(), "on".to_owned()],
                super::jonggrang::JonggrangPurpose::Quiet {
                    title: "jonggrang compact on".to_owned(),
                },
                outcome,
            );
        }
        self.jonggrang_notice_with(ClientEndpointNoticeKind::Info, TOAST_TITLE, TOAST_BODY, 4);
        outcome.repaint = true;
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

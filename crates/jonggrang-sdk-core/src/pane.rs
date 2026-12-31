//! The pane stream's request line and snapshot (frames: [`crate::frame`]).
//!
//! A pane stream watches one candi pane: the host answers the request with
//! a [`crate::frame::TAG_SNAPSHOT`] frame (this [`PaneSnapshot`]), then
//! [`crate::frame::TAG_DATA`] frames with the pane's raw output (VT
//! sequences included, starting exactly where the snapshot ends),
//! [`crate::frame::TAG_RESIZE`] when the pane's size changes, and one last
//! frame: [`crate::frame::TAG_EXIT`] (the pane is gone),
//! [`crate::frame::TAG_LAGGED`] (the viewer fell behind) or
//! [`crate::frame::TAG_ERROR`] (a refusal). Watching never resizes the
//! pane: render it at the size the snapshot and resize frames give.

use alloc::string::String;

use serde::{Deserialize, Serialize};

/// The pane a pane stream watches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneRequest {
    /// The pane id, as the operator's `pane_list` gives it.
    pub pane: String,
    /// History rows above the screen in the snapshot (host default 1000,
    /// at most 10000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrollback_lines: Option<u32>,
}

impl PaneRequest {
    /// Watch pane `id` with the default scrollback.
    pub fn new(id: impl Into<String>) -> Self {
        PaneRequest {
            pane: id.into(),
            scrollback_lines: None,
        }
    }

    /// Include `n` history rows in the snapshot.
    pub fn scrollback_lines(mut self, n: u32) -> Self {
        self.scrollback_lines = Some(n);
        self
    }

    /// Is `id` a plausible pane id (non-empty, at most 128 printable ASCII
    /// characters, no spaces)? The host checks the scope.
    pub fn valid_pane(id: &str) -> bool {
        !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_graphic())
    }
}

/// The cursor in a [`PaneSnapshot`] (0-based, on the screen).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneCursor {
    /// Column.
    pub x: u16,
    /// Row.
    pub y: u16,
    /// Shown?
    pub visible: bool,
    /// DECSCUSR shape (0 = the terminal's default).
    #[serde(default)]
    pub shape: u8,
}

/// A pane's state when the stream starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaneSnapshot {
    /// Columns.
    pub cols: u16,
    /// Rows.
    pub rows: u16,
    /// Is the alternate screen on (a full-screen program)?
    #[serde(default)]
    pub alternate_screen: bool,
    /// The cursor, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<PaneCursor>,
    /// History above the screen: ANSI rows separated by `\n`.
    #[serde(default)]
    pub scrollback: String,
    /// The screen: ANSI rows separated by `\n`.
    #[serde(default)]
    pub screen: String,
    /// The pane's title, when it set one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{from_line, to_line};

    #[test]
    fn pane_request_round_trips() {
        let r = PaneRequest::new("w1:p2");
        assert_eq!(to_line(&r).unwrap(), b"{\"pane\":\"w1:p2\"}\n");
        let r = r.scrollback_lines(50);
        assert_eq!(from_line::<PaneRequest>(&to_line(&r).unwrap()).unwrap(), r);
        assert!(PaneRequest::valid_pane("w1:p2"));
        assert!(!PaneRequest::valid_pane(""));
        assert!(!PaneRequest::valid_pane("a b"));
    }

    #[test]
    fn snapshot_reads_candi_fields_and_ignores_extras() {
        let s: PaneSnapshot = from_line(
            br#"{"pane_id":"p","cols":80,"rows":24,"alternate_screen":true,
                "cursor":{"x":1,"y":2,"visible":true,"shape":0},
                "scrollback":"a","screen":"b\nc","title":"t"}"#,
        )
        .unwrap();
        assert_eq!((s.cols, s.rows, s.alternate_screen), (80, 24, true));
        assert_eq!(s.cursor.unwrap().y, 2);
        assert_eq!(s.screen, "b\nc");
        let s: PaneSnapshot = from_line(br#"{"cols":1,"rows":1}"#).unwrap();
        assert_eq!((s.cursor, s.title), (None, None));
    }
}

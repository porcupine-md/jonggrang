//! Pure layout planner. `up` and `jonggrang layout` turn these steps into
//! `pane.split` / `pane.move` calls; this module does not talk to candi.
//!
//! Pane 0 already exists. Each step splits `target` in `dir`; `target` keeps
//! `ratio` of that pane and `new` gets the rest. A board split, when asked
//! for, is always first so the preset arranges panes in the remaining region.
use serde::{Deserialize, Serialize};

/// Share of the pane the agents keep when the board is split off.
pub const AGENTS_RATIO: f32 = 0.64;
/// Share of the height the main pane keeps above the rest (`main-top`).
pub const LEAD_RATIO: f32 = 0.34;
/// Share of the width the main pane keeps left of the rest (`main-left`).
pub const MAIN_LEFT_RATIO: f32 = 0.5;

/// A pane in the plan: an agent pane (0-based, member order) or the board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    Member(usize),
    Board,
}

/// One split. `dir` is `"right"` or `"down"`.
#[derive(Debug, Clone, PartialEq)]
pub struct SplitStep {
    pub target: Slot,
    pub dir: &'static str,
    pub ratio: f32,
    pub new: Slot,
}

/// Where the board pane sits, if the tab has one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Board {
    Right,
    Bottom,
    None,
}

/// How the agent panes are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Preset {
    /// Stacked top to bottom.
    Rows,
    /// Side by side.
    Columns,
    /// Near-square: `ceil(sqrt(n))` columns.
    Grid,
    /// First pane full width on top; the rest below, stacked when there are
    /// at most two and two per row from three up (today's `up` layout).
    MainTop,
    /// First pane full height on the left; the rest stacked on the right.
    MainLeft,
}

impl Preset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Rows => "rows",
            Self::Columns => "columns",
            Self::Grid => "grid",
            Self::MainTop => "main-top",
            Self::MainLeft => "main-left",
        }
    }
}

impl std::fmt::Display for Preset {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

impl std::str::FromStr for Preset {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "rows" => Ok(Self::Rows),
            "columns" => Ok(Self::Columns),
            "grid" => Ok(Self::Grid),
            "main-top" => Ok(Self::MainTop),
            "main-left" => Ok(Self::MainLeft),
            _ => Err(format!("unknown layout preset {s:?}")),
        }
    }
}

impl std::fmt::Display for Board {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::None => "none",
        })
    }
}

impl std::str::FromStr for Board {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "right" => Ok(Self::Right),
            "bottom" => Ok(Self::Bottom),
            "none" => Ok(Self::None),
            _ => Err(format!("unknown board placement {s:?}")),
        }
    }
}

/// Splits that turn member 0's pane into `n_panes` agent panes plus `board`.
/// `n_panes == 0` yields nothing (there is no pane to split).
pub fn plan(preset: Preset, n_panes: usize, board: Board) -> Vec<SplitStep> {
    if n_panes == 0 {
        return Vec::new();
    }
    let mut steps = Vec::new();
    if let Some(step) = board_step(board) {
        steps.push(step);
    }
    match preset {
        Preset::Rows => tile(&mut steps, 0, n_panes, 1),
        Preset::Columns => tile(&mut steps, 0, n_panes, n_panes),
        Preset::Grid => tile(&mut steps, 0, n_panes, grid_cols(n_panes)),
        Preset::MainTop => {
            if n_panes >= 2 {
                steps.push(SplitStep {
                    target: Slot::Member(0),
                    dir: "down",
                    ratio: LEAD_RATIO,
                    new: Slot::Member(1),
                });
                let rest = n_panes - 1;
                let cols = if rest <= 2 { 1 } else { 2 };
                tile(&mut steps, 1, rest, cols);
            }
        }
        Preset::MainLeft => {
            if n_panes >= 2 {
                steps.push(SplitStep {
                    target: Slot::Member(0),
                    dir: "right",
                    ratio: MAIN_LEFT_RATIO,
                    new: Slot::Member(1),
                });
                tile(&mut steps, 1, n_panes - 1, 1);
            }
        }
    }
    steps
}

fn board_step(board: Board) -> Option<SplitStep> {
    let (dir, ratio) = match board {
        Board::None => return None,
        Board::Right => ("right", AGENTS_RATIO),
        Board::Bottom => ("down", AGENTS_RATIO),
    };
    Some(SplitStep {
        target: Slot::Member(0),
        dir,
        ratio,
        new: Slot::Board,
    })
}

/// Columns in a near-square grid. 1, 2, 3, 4, 6 → 1, 2, 2, 2, 3.
fn grid_cols(n: usize) -> usize {
    if n <= 1 {
        1
    } else {
        (n as f64).sqrt().ceil() as usize
    }
}

/// Tile `count` panes starting at `origin` into rows of `cols`.
/// Rows are split top to bottom (each keeps `1/rows_left`), then each row is
/// split left to right the same way. A short last row is fine.
fn tile(steps: &mut Vec<SplitStep>, origin: usize, count: usize, cols: usize) {
    if count <= 1 {
        return;
    }
    let cols = cols.clamp(1, count);
    let rows = count.div_ceil(cols);
    for r in 1..rows {
        let below = origin + r * cols;
        if below >= origin + count {
            break;
        }
        steps.push(SplitStep {
            target: Slot::Member(origin + (r - 1) * cols),
            dir: "down",
            ratio: 1.0 / (rows - r + 1) as f32,
            new: Slot::Member(below),
        });
    }
    for r in 0..rows {
        let head = origin + r * cols;
        let width = (origin + count - head).min(cols);
        for c in 1..width {
            steps.push(SplitStep {
                target: Slot::Member(head + c - 1),
                dir: "right",
                ratio: 1.0 / (width - c + 1) as f32,
                new: Slot::Member(head + c),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{plan, Board, Preset, Slot, AGENTS_RATIO, LEAD_RATIO, MAIN_LEFT_RATIO};
    use Slot::Member;

    fn steps(preset: Preset, n: usize, board: Board) -> Vec<(Slot, &'static str, Slot)> {
        plan(preset, n, board)
            .into_iter()
            .map(|s| (s.target, s.dir, s.new))
            .collect()
    }

    #[test]
    fn preset_names_round_trip() {
        for name in ["rows", "columns", "grid", "main-top", "main-left"] {
            let p: Preset = name.parse().unwrap();
            assert_eq!(p.to_string(), name);
            assert_eq!(serde_json::to_string(&p).unwrap(), format!("\"{name}\""));
            assert_eq!(
                serde_json::from_str::<Preset>(&format!("\"{name}\"")).unwrap(),
                p
            );
        }
        assert!("wide".parse::<Preset>().is_err());
        assert_eq!("bottom".parse::<Board>().unwrap(), Board::Bottom);
        assert_eq!(Board::None.to_string(), "none");
    }

    /// Today's `plan_layout(has_lead, workers)` with the board on the right,
    /// expressed as `main-top` (the lead is pane 0; no lead is not this preset).
    #[test]
    fn layout_plans() {
        // Board always first, to the right of member 0, 36% wide.
        let p = plan(Preset::MainTop, 3, Board::Right);
        assert_eq!(p[0].new, Slot::Board);
        assert!((p[0].ratio - AGENTS_RATIO).abs() < 1e-6);
        // lead + 2 workers: lead on top, workers stacked below.
        assert_eq!(
            steps(Preset::MainTop, 3, Board::Right),
            [
                (Member(0), "right", Slot::Board),
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(2)),
            ]
        );
        assert!((p[1].ratio - LEAD_RATIO).abs() < 1e-6);
        // One pane: just the board.
        assert_eq!(
            steps(Preset::MainTop, 1, Board::Right),
            [(Member(0), "right", Slot::Board)]
        );
        // lead + 4 workers: 2×2 grid under the lead.
        assert_eq!(
            steps(Preset::MainTop, 5, Board::Right),
            [
                (Member(0), "right", Slot::Board),
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(3)),
                (Member(1), "right", Member(2)),
                (Member(3), "right", Member(4)),
            ]
        );
        // Every member gets exactly one pane (plus the board).
        for n in [1usize, 2, 4, 8] {
            let mut made: Vec<Slot> = plan(Preset::MainTop, n, Board::Right)
                .into_iter()
                .map(|s| s.new)
                .collect();
            made.push(Member(0));
            assert_eq!(made.len(), n + 1, "n={n}");
            assert!(made.contains(&Slot::Board));
        }
    }

    #[test]
    fn rows_columns_grid_and_main_left() {
        assert_eq!(
            steps(Preset::Rows, 3, Board::None),
            [
                (Member(0), "down", Member(1)),
                (Member(1), "down", Member(2)),
            ]
        );
        let rows = plan(Preset::Rows, 3, Board::None);
        assert!((rows[0].ratio - 1.0 / 3.0).abs() < 1e-6);
        assert!((rows[1].ratio - 0.5).abs() < 1e-6);

        assert_eq!(
            steps(Preset::Columns, 3, Board::Bottom),
            [
                (Member(0), "down", Slot::Board),
                (Member(0), "right", Member(1)),
                (Member(1), "right", Member(2)),
            ]
        );

        // 6 panes: ceil(sqrt(6)) = 3 columns, two rows.
        let g = plan(Preset::Grid, 6, Board::None);
        let downs: Vec<f32> = g
            .iter()
            .filter(|s| s.dir == "down")
            .map(|s| s.ratio)
            .collect();
        assert_eq!(downs, vec![0.5]);
        assert_eq!(
            steps(Preset::Grid, 3, Board::None),
            [
                (Member(0), "down", Member(2)),
                (Member(0), "right", Member(1)),
            ]
        );

        assert_eq!(
            steps(Preset::MainLeft, 4, Board::None),
            [
                (Member(0), "right", Member(1)),
                (Member(1), "down", Member(2)),
                (Member(2), "down", Member(3)),
            ]
        );
        assert!((plan(Preset::MainLeft, 4, Board::None)[0].ratio - MAIN_LEFT_RATIO).abs() < 1e-6);
        assert!(plan(Preset::Rows, 0, Board::Right).is_empty());
    }
}

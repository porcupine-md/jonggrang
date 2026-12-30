//! jg-view: jonggrang's read-only file viewer (`jonggrang files`).
//!
//! A file tree (gitignore-aware, git status marks), a code view with syntax
//! highlighting and change markers, a markdown preview, and a diffs mode
//! (changed files with unified diffs against HEAD), all read-only, and a
//! lazygit-style Git view (stage files, hunks and lines; commit; branches;
//! stash; push/pull/fetch), the one part that writes, and an Issues view
//! (the repository's open issues; pickup and pull requests run through
//! `jonggrang issues`).
//!
//! State lives in [`app::App`]; [`draw::draw`] renders it purely, so views
//! are snapshot-tested with ratatui's `TestBackend`.
pub mod app;
pub mod changes;
pub mod changesview;
pub mod diffview;
pub mod doc;
pub mod draw;
pub mod filesel;
pub mod fuzzy;
pub mod git;
pub mod gitdata;
pub mod gitdraw;
pub mod gitview;
pub mod highlight;
pub mod hints;
pub mod issues;
pub mod issuesview;
pub mod keys;
pub mod markdown;
pub mod patch;
pub mod review;
pub mod target;
pub mod text;
pub mod theme;
pub mod tree;

#[cfg(test)]
mod changestests;
#[cfg(test)]
mod gittests;
#[cfg(test)]
mod issuestests;
#[cfg(test)]
mod keystests;
#[cfg(test)]
mod tests;

pub use app::Opts;
use app::{App, Flow};
use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyEventKind,
};
use ratatui::crossterm::execute;
use std::io::IsTerminal;
use std::time::{Duration, Instant};

/// How often git status, the tree and the open file are re-read.
const REFRESH: Duration = Duration::from_secs(2);

/// Run the viewer full-screen in this terminal until the user quits.
pub fn run(opts: Opts) -> anyhow::Result<()> {
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        anyhow::bail!("the jonggrang viewer needs a terminal");
    }
    let mut app = App::new(opts);
    let mut term = ratatui::init();
    let _ = execute!(std::io::stdout(), EnableMouseCapture);
    let res = event_loop(&mut term, &mut app);
    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();
    res
}

fn event_loop(term: &mut ratatui::DefaultTerminal, app: &mut App) -> anyhow::Result<()> {
    let mut last = Instant::now();
    loop {
        let size = term.size()?;
        app.prepare(size.width, size.height);
        term.draw(|f| draw::draw(f, app))?;
        if event::poll(Duration::from_millis(250))? {
            match event::read()? {
                Event::Key(k) if k.kind == KeyEventKind::Press => {
                    if let Flow::Quit = app.on_key(k) {
                        return Ok(());
                    }
                }
                Event::Mouse(m) => app.on_mouse(m),
                _ => {}
            }
        }
        app.poll();
        app.poll_changes_request();
        app.poll_issues();
        if last.elapsed() >= REFRESH {
            app.tick();
            last = Instant::now();
        }
    }
}

//! The Files tab's copy and download: select lines of the open file (mouse
//! drag, click a line number, shift+click, `v` then j/k), copy them or the
//! whole file through OSC 52, copy its path, save a copy (`S`, Save as…)
//! and open it with the system's default app (`o`, `O` reveals it).
//!
//! The selection is the diff review's [`Selection`] over logical lines of
//! the source view, painted with the same colors; copying goes through the
//! same OSC 52 writer and the right-click menu is drawn by the same code.
//! Selection works in the source view only: the markdown preview shows
//! laid-out rows, not file lines (`m` switches to the source to select).
use crate::app::{App, Focus, Input, Mode, Show};
use crate::keys::{b, Bind, DOWN, ESC, K, UP};
use crate::review::{clipboard, cols_text, draw_menu, menu_hit, menu_rect, Menu, Selection, Side};
use crate::text::str_width;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::Frame;
use std::path::{Path, PathBuf};

/// `Y` (copy the whole file) refuses files larger than this: OSC 52 sends
/// the text through the terminal, and many terminals cap or drop big ones.
pub const COPY_MAX: u64 = 256 * 1024;

/// Keys while lines of the open file are selected.
pub const FILE_SEL_KEYS: &[Bind] = &[
    b(
        &[K::Ch('j'), K::Ch('k'), DOWN, UP],
        "j/k",
        "extend",
        "extend",
    ),
    b(&[K::Ch('y')], "y", "copy selection", "copy"),
    b(&[K::Ch('Y')], "Y", "copy whole file", "copy all"),
    b(&[K::Ch('v'), ESC], "v/Esc", "clear selection", "clear"),
];

/// Keys of the Save as line.
pub const SAVE_HINTS: &[crate::hints::Hint] = &[
    ("⏎", "save", "save"),
    ("Ctrl-U", "clear", "clear"),
    ("Esc", "cancel", "cancel"),
];
/// Keys while asking to overwrite.
pub const OVERWRITE_HINTS: &[crate::hints::Hint] = &[
    ("y", "overwrite", "overwrite"),
    ("n", "save as a new name", "new name"),
    ("Esc", "cancel", "cancel"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Copy,
    CopyAll,
    CopyPath,
    CopyPathLine,
    SaveAs,
    Open,
    Reveal,
    Cancel,
}

/// The Files tab's selection, menu and last outputs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FileSel {
    pub sel: Option<Selection>,
    pub menu: Option<Menu>,
    /// The file the menu acts on (the open file, or the tree's selection).
    pub menu_file: Option<PathBuf>,
    /// The last text copied (tests read it; the terminal gets OSC 52).
    pub copied: Option<String>,
    /// The last command `o`/`O` ran (tests read it).
    pub opened: Option<Vec<String>>,
}

/// The Save as line: the target typed so far, the file it copies and, once
/// the target exists, the path waiting for y/n.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveAs {
    pub src: PathBuf,
    pub text: String,
    pub confirm: Option<PathBuf>,
}

// ───────────────────────────── pure helpers ─────────────────────────────

/// The text a selection copies from `lines`: the selected columns when a
/// drag stayed inside one line, else the whole lines, newline-terminated.
pub fn sel_text(lines: &[String], sel: &Selection) -> String {
    let (lo, hi) = sel.range();
    if let (Some((a, b)), true) = (sel.span, sel.anchor == sel.cursor) {
        if b > a {
            return cols_text(lines.get(lo).map_or("", |s| s.as_str()), a, b);
        }
    }
    lines
        .iter()
        .take(hi + 1)
        .skip(lo)
        .map(|l| format!("{l}\n"))
        .collect()
}

/// `~` and `~/…` expanded against `home`; anything else unchanged.
pub fn expand_tilde(s: &str, home: Option<&Path>) -> PathBuf {
    match (s, home) {
        ("~", Some(h)) => h.to_path_buf(),
        (s, Some(h)) if s.starts_with("~/") => h.join(&s[2..]),
        _ => PathBuf::from(s),
    }
}

/// `name (1).ext`, `name (2).ext`, … : the first that does not exist.
pub fn free_name(p: &Path) -> PathBuf {
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let dir = p.parent().unwrap_or(Path::new(""));
    (1..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|c| !c.exists())
        .expect("some name is free")
}

/// Where Save as puts `src` for the typed `text`: `~` expanded, relative
/// paths against `home`, a folder gets the source's file name.
pub fn save_target(text: &str, src: &Path, home: Option<&Path>) -> PathBuf {
    let mut p = expand_tilde(text.trim(), home);
    if p.is_relative() {
        if let Some(h) = home {
            p = h.join(p);
        }
    }
    if p.is_dir() || text.trim_end().ends_with('/') {
        if let Some(n) = src.file_name() {
            p = p.join(n);
        }
    }
    p
}

/// Copy `src` to `dst` (bytes, binary too). Creates no folder: the parent
/// must exist. `overwrite` false refuses an existing target.
pub fn save_copy(src: &Path, dst: &Path, overwrite: bool) -> Result<(), String> {
    let parent = dst.parent().filter(|p| !p.as_os_str().is_empty());
    if let Some(p) = parent {
        if !p.is_dir() {
            return Err(format!("no such folder: {}", p.display()));
        }
    }
    if !overwrite && dst.exists() {
        return Err(format!("{} exists", dst.display()));
    }
    if dst.canonicalize().ok() == src.canonicalize().ok() && dst.exists() {
        return Err("that is the file itself".into());
    }
    std::fs::copy(src, dst)
        .map(|_| ())
        .map_err(|e| format!("cannot save: {e}"))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The download folder: `xdg-user-dir DOWNLOAD` on Linux, else
/// `~/Downloads` when it exists, else the home folder.
pub fn download_dir() -> Option<PathBuf> {
    let home = home();
    if cfg!(target_os = "linux") && !cfg!(test) {
        let out = std::process::Command::new("xdg-user-dir")
            .arg("DOWNLOAD")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output();
        if let Some(o) = out.ok().filter(|o| o.status.success()) {
            let p = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            if p.is_absolute() && p.is_dir() && Some(&p) != home.as_ref() {
                return Some(p);
            }
        }
    }
    let h = home?;
    let d = h.join("Downloads");
    Some(if d.is_dir() { d } else { h })
}

/// The command that opens `p` with the default app (`reveal`: shows it in
/// the file manager instead). No shell.
pub fn open_cmd(p: &Path, reveal: bool) -> Vec<String> {
    let s = |p: &Path| p.display().to_string();
    if cfg!(target_os = "macos") {
        if reveal {
            vec!["open".into(), "-R".into(), s(p)]
        } else {
            vec!["open".into(), s(p)]
        }
    } else {
        let target = if reveal {
            p.parent().unwrap_or(p).to_path_buf()
        } else {
            p.to_path_buf()
        };
        vec!["xdg-open".into(), s(&target)]
    }
}

/// Run `cmd` detached (no shell, no terminal I/O); a thread reaps it.
fn spawn_detached(cmd: &[String]) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let mut c = Command::new(&cmd[0]);
    c.args(&cmd[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| format!("{}: {e}", cmd[0]))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

// ───────────────────────────── the app side ─────────────────────────────

impl App {
    /// Lines can be selected: the Files tab shows a text file's source.
    pub(crate) fn fsel_on(&self) -> bool {
        self.mode == Mode::Files
            && self.show == Show::Source
            && self.doc.as_ref().is_some_and(|d| d.is_text())
    }

    /// The Files view wants every key (a selection or its menu is open).
    pub fn fsel_captures(&self) -> bool {
        self.mode == Mode::Files && (self.fsel.sel.is_some() || self.fsel.menu.is_some())
    }

    pub(crate) fn fsel_clear(&mut self) {
        self.fsel.sel = None;
        self.fsel.menu = None;
    }

    /// The file `S`/`o`/`O` act on: the tree's selected file when the tree
    /// has focus, else the open file.
    pub(crate) fn action_file(&self) -> Option<PathBuf> {
        if self.focus == Focus::Tree {
            if let Some(r) = self.tree.selected() {
                return (!r.is_dir).then(|| r.path.clone());
            }
        }
        self.doc
            .as_ref()
            .filter(|d| d.path.is_file())
            .map(|d| d.path.clone())
    }

    /// The viewer body (the viewer minus its heading row and left column).
    fn body(&self) -> Option<Rect> {
        self.areas.viewer.map(|r| {
            Rect::new(
                r.x + 1,
                r.y + 1,
                r.width.saturating_sub(1),
                r.height.saturating_sub(1),
            )
        })
    }

    /// The logical line and its wrapped row shown on body row `y`.
    fn line_at(&self, y: usize) -> Option<(usize, usize)> {
        let n = self.line_count();
        if !self.wrap {
            let i = self.scroll + y;
            return (i < n).then_some((i, 0));
        }
        let cw = self.view_w.saturating_sub(self.gutter_width()).max(1);
        let mut left = y;
        let mut i = self.scroll;
        let mut skip = self.skip;
        while i < n {
            let rows = crate::text::wrap_rows(&self.line_text(i), cw, None).0;
            if left < rows - skip {
                return Some((i, left + skip));
            }
            left -= rows - skip;
            skip = 0;
            i += 1;
        }
        None
    }

    /// The code column under body column `x` on wrapped row `row`; None on
    /// the line-number gutter.
    fn col_at(&self, x: usize, row: usize) -> Option<usize> {
        let gw = self.gutter_width();
        let cw = self.view_w.saturating_sub(gw).max(1);
        (x >= gw).then(|| {
            if self.wrap {
                row * cw + (x - gw)
            } else {
                x - gw + self.hscroll
            }
        })
    }

    fn keep_line_visible(&mut self, line: usize) {
        if line < self.scroll {
            self.scroll = line;
            self.skip = 0;
        } else if !self.wrap && line >= self.scroll + self.view_h.max(1) {
            self.scroll = line + 1 - self.view_h.max(1);
        } else if self.wrap
            && self
                .line_at(self.view_h.saturating_sub(1))
                .is_some_and(|(l, _)| l < line)
        {
            self.scroll = line;
            self.skip = 0;
        }
    }

    /// `v`: select the top line.
    pub(crate) fn fsel_start(&mut self) {
        if !self.fsel_on() {
            self.flash = Some(match self.show {
                Show::Rendered => "select in the source: m, then v".into(),
                _ => "nothing to select here".into(),
            });
            return;
        }
        if self.line_count() == 0 {
            self.flash = Some("empty file".into());
            return;
        }
        let i = self.scroll.min(self.line_count() - 1);
        self.fsel.sel = Some(Selection::lines(i, i, Side::Both));
    }

    fn fsel_extend(&mut self, d: isize) {
        let n = self.line_count();
        let Some(s) = &mut self.fsel.sel else { return };
        let c = (s.cursor as isize + d).clamp(0, n.saturating_sub(1) as isize) as usize;
        s.cursor = c;
        s.span = None;
        self.keep_line_visible(c);
    }

    /// `y`: copy the selection.
    pub(crate) fn fsel_copy(&mut self) {
        let (Some(sel), Some(d)) = (self.fsel.sel, &self.doc) else {
            self.flash = Some("select lines first: v, or drag with the mouse".into());
            return;
        };
        let t = sel_text(&d.lines, &sel);
        clipboard(&t);
        let msg = if sel.span.is_some() && sel.anchor == sel.cursor {
            format!("copied {} characters", t.chars().count())
        } else {
            let n = sel.range().1 - sel.range().0 + 1;
            format!("copied {n} line{}", plural(n))
        };
        self.fsel.copied = Some(t);
        self.flash = Some(msg);
    }

    /// `Y`: copy the whole open file, up to [`COPY_MAX`].
    pub(crate) fn fsel_copy_all(&mut self) {
        let Some(p) = self.doc.as_ref().map(|d| d.path.clone()) else {
            self.flash = Some("no file open".into());
            return;
        };
        let rel = self.rel(&p);
        let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
        if size > COPY_MAX {
            self.flash = Some(format!(
                "{rel} is {} KiB, over the {} KiB copy limit: S saves a copy",
                size.div_ceil(1024),
                COPY_MAX / 1024
            ));
            return;
        }
        let text = match std::fs::read(&p).map(String::from_utf8) {
            Ok(Ok(t)) => t,
            Ok(Err(_)) => {
                self.flash = Some(format!("{rel} is not text: S saves a copy"));
                return;
            }
            Err(e) => {
                self.flash = Some(format!("cannot read {rel}: {e}"));
                return;
            }
        };
        clipboard(&text);
        self.fsel.copied = Some(text);
        self.flash = Some(format!("copied {rel} ({} KiB)", size.div_ceil(1024)));
    }

    /// The `path:line` (or `path:a-b`) of the selection, or the top line.
    pub fn path_line(&self) -> Option<String> {
        let d = self.doc.as_ref()?;
        let rel = self.rel(&d.path);
        let (a, b) = match self.fsel.sel {
            Some(s) => s.range(),
            None => (self.scroll, self.scroll),
        };
        Some(if a == b || self.show != Show::Source {
            format!("{rel}:{}", a + 1)
        } else {
            format!("{rel}:{}-{}", a + 1, b + 1)
        })
    }

    fn copy_str(&mut self, s: String) {
        clipboard(&s);
        self.flash = Some(format!("copied {s}"));
        self.fsel.copied = Some(s);
    }

    /// `S`: open the Save as line for the action file.
    pub(crate) fn save_as(&mut self, file: Option<PathBuf>) {
        let Some(src) = file.or_else(|| self.action_file()) else {
            self.flash = Some("Save as: select a file".into());
            return;
        };
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = download_dir()
            .map(|d| {
                let h = home();
                match h.as_ref().and_then(|h| d.strip_prefix(h).ok()) {
                    Some(r) if r.as_os_str().is_empty() => "~".to_string(),
                    Some(r) => format!("~/{}", r.display()),
                    None => d.display().to_string(),
                }
            })
            .unwrap_or_default();
        let text = if dir.is_empty() {
            name
        } else {
            format!("{dir}/{name}")
        };
        self.input = Some(Input::Save(SaveAs {
            src,
            text,
            confirm: None,
        }));
    }

    fn finish_save(&mut self, src: &Path, dst: &Path, overwrite: bool) {
        self.flash = Some(match save_copy(src, dst, overwrite) {
            Ok(()) => format!("saved {}", dst.display()),
            Err(e) => e,
        });
    }

    /// Keys of the Save as line.
    pub(crate) fn on_save_key(&mut self, mut s: SaveAs, k: KeyEvent) {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        if let Some(dst) = s.confirm.clone() {
            match k.code {
                KeyCode::Char('y') => self.finish_save(&s.src, &dst, true),
                KeyCode::Char('n') => {
                    let free = free_name(&dst);
                    self.finish_save(&s.src, &free, false);
                }
                KeyCode::Esc => self.flash = Some("not saved".into()),
                _ => self.input = Some(Input::Save(s)),
            }
            return;
        }
        match k.code {
            KeyCode::Esc => self.flash = Some("not saved".into()),
            KeyCode::Char('c') if ctrl => self.flash = Some("not saved".into()),
            KeyCode::Enter => {
                if s.text.trim().is_empty() {
                    self.input = Some(Input::Save(s));
                    return;
                }
                let dst = save_target(&s.text, &s.src, home().as_deref());
                if dst.exists() {
                    s.confirm = Some(dst);
                    self.input = Some(Input::Save(s));
                } else {
                    self.finish_save(&s.src, &dst, false);
                }
            }
            KeyCode::Char('u') if ctrl => {
                s.text.clear();
                self.input = Some(Input::Save(s));
            }
            KeyCode::Backspace => {
                s.text.pop();
                self.input = Some(Input::Save(s));
            }
            KeyCode::Char(c) if !ctrl => {
                s.text.push(c);
                self.input = Some(Input::Save(s));
            }
            _ => self.input = Some(Input::Save(s)),
        }
    }

    /// `o` / `O`: open the action file with the default app, or reveal it.
    pub(crate) fn open_external(&mut self, file: Option<PathBuf>, reveal: bool) {
        let Some(p) = file.or_else(|| self.action_file()) else {
            self.flash = Some("open: select a file".into());
            return;
        };
        let cmd = open_cmd(&p, reveal);
        let res = if cfg!(test) {
            Ok(())
        } else {
            spawn_detached(&cmd)
        };
        self.flash = Some(match res {
            Ok(()) if reveal => format!("revealed {}", self.rel(&p)),
            Ok(()) => format!("opened {}", self.rel(&p)),
            Err(e) => format!("cannot open: {e}"),
        });
        self.fsel.opened = Some(cmd);
    }

    /// Items of the Files view's right-click menu.
    pub fn fmenu_items(&self) -> Vec<(Item, &'static str)> {
        let mut v = vec![];
        if self.fsel.sel.is_some() {
            v.push((Item::Copy, "Copy"));
        }
        let text = self.doc.as_ref().is_some_and(|d| d.is_text());
        if text {
            v.push((Item::CopyAll, "Copy all"));
        }
        v.push((Item::CopyPath, "Copy path"));
        if text {
            v.push((Item::CopyPathLine, "Copy path:line"));
        }
        v.push((Item::SaveAs, "Save as…"));
        v.push((Item::Open, "Open"));
        v.push((Item::Reveal, "Reveal in file manager"));
        v.push((Item::Cancel, "Cancel"));
        v
    }

    fn fmenu_labels(&self) -> Vec<String> {
        self.fmenu_items()
            .into_iter()
            .map(|i| i.1.to_string())
            .collect()
    }

    fn fmenu_choose(&mut self, it: Item) {
        self.fsel.menu = None;
        let file = self.fsel.menu_file.take();
        match it {
            Item::Copy => self.fsel_copy(),
            Item::CopyAll => self.fsel_copy_all(),
            Item::CopyPath => {
                if let Some(p) = file.or_else(|| self.action_file()) {
                    let r = self.rel(&p);
                    self.copy_str(r);
                }
            }
            Item::CopyPathLine => {
                if let Some(s) = self.path_line() {
                    self.copy_str(s);
                }
            }
            Item::SaveAs => self.save_as(file),
            Item::Open => self.open_external(file, false),
            Item::Reveal => self.open_external(file, true),
            Item::Cancel => {}
        }
    }

    /// Keys while a selection or the menu is open (see [`Self::fsel_captures`]).
    pub(crate) fn on_fsel_key(&mut self, k: KeyEvent) {
        if let Some(mut m) = self.fsel.menu {
            let items = self.fmenu_items();
            let n = items.len();
            match k.code {
                KeyCode::Char('j') | KeyCode::Down => m.sel = (m.sel + 1).min(n - 1),
                KeyCode::Char('k') | KeyCode::Up => m.sel = m.sel.saturating_sub(1),
                KeyCode::Enter => return self.fmenu_choose(items[m.sel.min(n - 1)].0),
                KeyCode::Esc | KeyCode::Char('q') => {
                    self.fsel.menu = None;
                    return;
                }
                _ => {}
            }
            self.fsel.menu = Some(m);
            return;
        }
        match k.code {
            KeyCode::Char('j') | KeyCode::Down => self.fsel_extend(1),
            KeyCode::Char('k') | KeyCode::Up => self.fsel_extend(-1),
            KeyCode::Char('y') => self.fsel_copy(),
            KeyCode::Char('Y') => self.fsel_copy_all(),
            KeyCode::Char('v') | KeyCode::Esc => self.fsel.sel = None,
            _ => {}
        }
    }

    /// Mouse in the Files view: drag selects, a line-number click selects
    /// its line, shift+click extends, right click opens the menu. True when
    /// the event was used.
    pub(crate) fn on_fsel_mouse(&mut self, m: MouseEvent) -> bool {
        let Some(body) = self.body() else {
            return false;
        };
        let inside = m.column >= body.x
            && m.column < body.x + body.width
            && m.row >= body.y
            && m.row < body.y + body.height;
        if let Some(menu) = self.fsel.menu {
            if let MouseEventKind::Down(_) = m.kind {
                let labels = self.fmenu_labels();
                let r = menu_rect(body, &menu, &labels);
                match menu_hit(r, m.column, m.row) {
                    Some(k) if k < labels.len() => {
                        let it = self.fmenu_items()[k].0;
                        self.fmenu_choose(it);
                    }
                    _ => self.fsel.menu = None,
                }
                return true;
            }
            return inside;
        }
        let x = m.column.saturating_sub(body.x) as usize;
        let y = m.row.saturating_sub(body.y) as usize;
        let dragging = self.fsel.sel.is_some_and(|s| s.drag.is_some());
        match m.kind {
            MouseEventKind::Down(MouseButton::Right) if inside && self.mode == Mode::Files => {
                if self.doc.is_none() {
                    return false;
                }
                if self.fsel_on() {
                    if let Some((i, _)) = self.line_at(y) {
                        let within = self
                            .fsel
                            .sel
                            .is_some_and(|s| (s.range().0..=s.range().1).contains(&i));
                        if !within {
                            self.fsel.sel = Some(Selection::lines(i, i, Side::Both));
                        }
                    }
                }
                self.focus = Focus::Viewer;
                self.fsel.menu_file = self.doc.as_ref().map(|d| d.path.clone());
                self.fsel.menu = Some(Menu {
                    x: x as u16,
                    y: y as u16,
                    sel: 0,
                });
                true
            }
            MouseEventKind::Down(MouseButton::Left) if inside && self.fsel_on() => {
                self.focus = Focus::Viewer;
                let Some((i, row)) = self.line_at(y) else {
                    self.fsel.sel = None;
                    return true;
                };
                let col = self.col_at(x, row);
                if m.modifiers.contains(KeyModifiers::SHIFT) {
                    if let Some(s) = &mut self.fsel.sel {
                        s.cursor = i;
                        s.span = None;
                        return true;
                    }
                }
                let mut s = Selection::lines(i, i, Side::Both);
                s.drag = Some(col);
                s.on_gutter = col.is_none();
                self.fsel.sel = Some(s);
                true
            }
            MouseEventKind::Drag(MouseButton::Left) if dragging => {
                let Some(s) = self.fsel.sel else { return true };
                if m.row < body.y {
                    self.scroll_by(-1);
                } else if m.row >= body.y + body.height.saturating_sub(1) {
                    self.scroll_by(1);
                }
                let yy =
                    (m.row.clamp(body.y, body.y + body.height.saturating_sub(1)) - body.y) as usize;
                let Some((i, row)) = self.line_at(yy).or(Some((s.cursor, 0))) else {
                    return true;
                };
                let span = match (i == s.anchor, s.drag.flatten()) {
                    (true, Some(start)) => self
                        .col_at(x, row)
                        .map(|c| (start.min(c), start.max(c) + 1)),
                    _ => None,
                };
                if let Some(sel) = &mut self.fsel.sel {
                    sel.cursor = i;
                    sel.span = span;
                }
                true
            }
            MouseEventKind::Up(MouseButton::Left) if dragging => {
                if let Some(s) = &mut self.fsel.sel {
                    s.drag = None;
                    // A plain click on code (no drag) selects nothing.
                    if s.anchor == s.cursor && s.span.is_none() && !s.on_gutter {
                        self.fsel.sel = None;
                    }
                }
                true
            }
            _ => false,
        }
    }

    /// `N lines selected` for the status line.
    pub(crate) fn fsel_status(&self) -> Option<String> {
        let s = self.fsel.sel?;
        let n = s.range().1 - s.range().0 + 1;
        Some(match (s.span, n) {
            (Some((a, b)), 1) if b > a => format!("{} columns selected", b - a),
            _ => format!("{n} line{} selected", plural(n)),
        })
    }

    /// Paint the selection over viewer row `k` (wrapped row `row` of
    /// logical line `i`), whose text column starts at `gw`.
    pub(crate) fn fsel_paint(
        &self,
        i: usize,
        row: usize,
        line: ratatui::text::Line<'static>,
    ) -> ratatui::text::Line<'static> {
        use crate::review::patch_cols;
        use crate::theme::t;
        use ratatui::style::Style;
        let Some(s) = self.fsel.sel else { return line };
        let (lo, hi) = s.range();
        if i < lo || i > hi || self.show != Show::Source {
            return line;
        }
        let gw = self.gutter_width();
        let bg = if i == s.cursor {
            t().review_cur_bg
        } else {
            t().review_sel_bg
        };
        let st = Style::new().bg(bg).fg(t().review_fg);
        let mut line = patch_cols(line, 0, gw.saturating_sub(2), st);
        let span = s.span.filter(|_| s.anchor == s.cursor);
        let cw = self.view_w.saturating_sub(gw).max(1);
        let (from, to) = match span {
            Some((a, b)) if self.wrap => {
                let base = row * cw;
                (a.max(base) - base, b.min(base + cw).saturating_sub(base))
            }
            Some((a, b)) => (
                a.saturating_sub(self.hscroll),
                b.saturating_sub(self.hscroll),
            ),
            // Whole lines: paint the text too.
            None => (0, cw),
        };
        if to > from {
            let span_st = if span.is_some() {
                Style::new().bg(t().review_span_bg).fg(t().review_fg)
            } else {
                Style::new().bg(t().review_sel_bg)
            };
            line = patch_cols(line, gw + from, gw + to, span_st);
        }
        line
    }

    /// Draw the menu over the viewer.
    pub(crate) fn draw_fmenu(&self, f: &mut Frame) {
        let (Some(m), Some(body)) = (&self.fsel.menu, self.body()) else {
            return;
        };
        let labels = self.fmenu_labels();
        draw_menu(f, menu_rect(body, m, &labels), &labels, m.sel);
    }
}

/// The status line while saving: the prompt, or the overwrite question.
pub(crate) fn save_prompt(s: &SaveAs, w: usize) -> ratatui::text::Line<'static> {
    use crate::hints::accent;
    use ratatui::text::Span;
    match &s.confirm {
        Some(p) => ratatui::text::Line::from(vec![
            Span::styled(" exists: ", accent().bold()),
            Span::raw(p.display().to_string()),
            Span::styled("  overwrite? y/n (n: new name)", accent()),
        ]),
        None => {
            let label = " save as: ";
            let room = w.saturating_sub(str_width(label) + 1);
            let text: String = {
                let cs: Vec<char> = s.text.chars().collect();
                let n = cs.len();
                // Keep the end visible (the file name).
                let mut start = 0;
                while start < n && str_width(&cs[start..].iter().collect::<String>()) > room {
                    start += 1;
                }
                cs[start..].iter().collect()
            };
            ratatui::text::Line::from(vec![
                Span::styled(label, accent().bold()),
                Span::raw(text),
                Span::styled("▏", accent()),
            ])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{app, fixture, key, render};
    use ratatui::crossterm::event::KeyCode;

    fn mouse(a: &mut App, kind: MouseEventKind, x: u16, y: u16, mods: KeyModifiers) {
        a.on_mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: mods,
        });
    }

    /// `src/lib.rs` open in a 120×20 Files view; returns the body rect.
    fn open_lib(root: &Path) -> (App, Rect) {
        let mut a = app(root, Some("src/lib.rs"), false);
        render(&mut a, 120, 20);
        let body = a.body().unwrap();
        (a, body)
    }

    #[test]
    fn sel_text_takes_lines_or_columns() {
        let lines: Vec<String> = ["alpha", "beta", "gamma"].map(String::from).to_vec();
        let mut s = Selection::lines(2, 1, Side::Both);
        assert_eq!(s.range(), (1, 2));
        assert_eq!(sel_text(&lines, &s), "beta\ngamma\n");
        s = Selection::lines(0, 0, Side::Both);
        s.span = Some((1, 4));
        assert_eq!(sel_text(&lines, &s), "lph");
        // A span only counts inside one line.
        s.cursor = 1;
        assert_eq!(sel_text(&lines, &s), "alpha\nbeta\n");
    }

    #[test]
    fn keyboard_selection_copies_lines() {
        let (_t, root) = fixture();
        let (mut a, _) = open_lib(&root);
        assert_eq!(a.focus, Focus::Viewer);
        key(&mut a, KeyCode::Char('y'));
        assert!(a.flash.as_deref().unwrap().contains("select lines first"));
        key(&mut a, KeyCode::Char('v'));
        assert!(a.fsel_captures());
        key(&mut a, KeyCode::Char('j'));
        key(&mut a, KeyCode::Down);
        assert_eq!(a.fsel_status().as_deref(), Some("3 lines selected"));
        assert_eq!(
            crate::draw::hint_set(&a),
            crate::keys::bar(FILE_SEL_KEYS, false)
        );
        assert_eq!(a.path_line().as_deref(), Some("src/lib.rs:1-3"));
        key(&mut a, KeyCode::Char('y'));
        assert_eq!(
            a.fsel.copied.as_deref(),
            Some("/// Adds two numbers.\npub fn add(a: i32, b: i32) -> i32 {\n    a + b\n")
        );
        assert_eq!(a.flash.as_deref(), Some("copied 3 lines"));
        // Esc clears the selection, not the viewer.
        key(&mut a, KeyCode::Esc);
        assert!(!a.fsel_captures());
        assert!(matches!(
            a.on_key(KeyEvent::from(KeyCode::Char('x'))),
            crate::app::Flow::Continue
        ));
    }

    #[test]
    fn drag_inside_a_line_copies_text_wrap_off_and_on() {
        let (_t, root) = fixture();
        let (mut a, body) = open_lib(&root);
        let gw = a.gutter_width() as u16;
        // Line 2 `pub fn add(…)`: drag over `fn` (cols 4..=5).
        let (x, y) = (body.x + gw, body.y + 1);
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            x + 4,
            y,
            KeyModifiers::NONE,
        );
        mouse(
            &mut a,
            MouseEventKind::Drag(MouseButton::Left),
            x + 5,
            y,
            KeyModifiers::NONE,
        );
        mouse(
            &mut a,
            MouseEventKind::Up(MouseButton::Left),
            x + 5,
            y,
            KeyModifiers::NONE,
        );
        a.fsel_copy();
        assert_eq!(a.fsel.copied.as_deref(), Some("fn"));
        // A click on the line number selects the line; shift+click extends.
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            body.x + 1,
            y,
            KeyModifiers::NONE,
        );
        mouse(
            &mut a,
            MouseEventKind::Up(MouseButton::Left),
            body.x + 1,
            y,
            KeyModifiers::NONE,
        );
        assert_eq!(a.fsel.sel.unwrap().range(), (1, 1));
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            x + 3,
            y + 2,
            KeyModifiers::SHIFT,
        );
        assert_eq!(a.fsel.sel.unwrap().range(), (1, 3));
        // A plain click on code clears it.
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            x + 3,
            y,
            KeyModifiers::NONE,
        );
        mouse(
            &mut a,
            MouseEventKind::Up(MouseButton::Left),
            x + 3,
            y,
            KeyModifiers::NONE,
        );
        assert!(a.fsel.sel.is_none());

        // Soft wrap in a narrow viewer: the second row of a long line.
        let long = format!("{}TARGET{}\n", "a".repeat(30), "b".repeat(30));
        std::fs::write(root.join("long.txt"), &long).unwrap();
        let mut a = app(&root, Some("long.txt"), false);
        a.wrap = true;
        render(&mut a, 30, 12);
        let body = a.body().unwrap();
        let gw = a.gutter_width();
        let cw = a.view_w - gw;
        assert!(cw < 30, "the line wraps: {cw}");
        // TARGET starts at col 30: row 30 / cw, column 30 % cw.
        let (row, col) = (30 / cw, 30 % cw);
        let x0 = body.x + (gw + col) as u16;
        let yy = body.y + row as u16;
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            x0,
            yy,
            KeyModifiers::NONE,
        );
        mouse(
            &mut a,
            MouseEventKind::Drag(MouseButton::Left),
            x0 + 5,
            yy,
            KeyModifiers::NONE,
        );
        a.fsel_copy();
        assert_eq!(a.fsel.copied.as_deref(), Some("TARGET"));
    }

    #[test]
    fn selection_is_painted() {
        let (_t, root) = fixture();
        let (mut a, body) = open_lib(&root);
        key(&mut a, KeyCode::Char('v'));
        key(&mut a, KeyCode::Char('j'));
        a.prepare(120, 20);
        let mut t = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 20)).unwrap();
        t.draw(|f| crate::draw::draw(f, &a)).unwrap();
        let buf = t.backend().buffer().clone();
        let th = crate::theme::t();
        assert_eq!(buf[(body.x, body.y)].bg, th.review_sel_bg);
        assert_eq!(buf[(body.x, body.y + 1)].bg, th.review_cur_bg);
        assert_ne!(buf[(body.x, body.y + 2)].bg, th.review_sel_bg);
        let s = render(&mut a, 120, 20);
        assert!(s.contains("2 lines selected"), "{s}");
    }

    #[test]
    fn markdown_preview_does_not_select() {
        let (_t, root) = fixture();
        let mut a = app(&root, None, false);
        render(&mut a, 120, 20);
        a.focus = Focus::Viewer;
        assert_eq!(a.show, Show::Rendered);
        key(&mut a, KeyCode::Char('v'));
        assert!(a.fsel.sel.is_none());
        assert!(a.flash.as_deref().unwrap().contains("m, then v"));
        key(&mut a, KeyCode::Char('m'));
        key(&mut a, KeyCode::Char('v'));
        assert!(a.fsel.sel.is_some());
    }

    #[test]
    fn copy_all_has_a_size_limit() {
        let (_t, root) = fixture();
        let (mut a, _) = open_lib(&root);
        key(&mut a, KeyCode::Char('Y'));
        assert_eq!(a.fsel.copied.as_deref(), Some(crate::tests::LIB_RS));
        assert_eq!(a.flash.as_deref(), Some("copied src/lib.rs (1 KiB)"));
        let big = "x".repeat(COPY_MAX as usize + 1);
        std::fs::write(root.join("big.txt"), big).unwrap();
        let mut a = app(&root, Some("big.txt"), false);
        render(&mut a, 120, 20);
        key(&mut a, KeyCode::Char('Y'));
        assert!(a.fsel.copied.is_none());
        let f = a.flash.clone().unwrap();
        assert!(
            f.contains("over the 256 KiB copy limit: S saves a copy"),
            "{f}"
        );
    }

    #[test]
    fn right_click_menu_copies_paths() {
        let (_t, root) = fixture();
        let (mut a, body) = open_lib(&root);
        let gw = a.gutter_width() as u16;
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Right),
            body.x + gw + 2,
            body.y + 2,
            KeyModifiers::NONE,
        );
        let items: Vec<Item> = a.fmenu_items().iter().map(|i| i.0).collect();
        assert_eq!(
            items,
            [
                Item::Copy,
                Item::CopyAll,
                Item::CopyPath,
                Item::CopyPathLine,
                Item::SaveAs,
                Item::Open,
                Item::Reveal,
                Item::Cancel
            ]
        );
        assert_eq!(
            crate::draw::hint_set(&a),
            crate::keys::bar(crate::review::MENU_KEYS, false)
        );
        for _ in 0..3 {
            key(&mut a, KeyCode::Char('j'));
        }
        key(&mut a, KeyCode::Enter);
        assert_eq!(a.fsel.copied.as_deref(), Some("src/lib.rs:3"));
        // Click "Copy path".
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Right),
            body.x + gw + 2,
            body.y + 2,
            KeyModifiers::NONE,
        );
        let labels = a.fmenu_labels();
        let r = menu_rect(body, &a.fsel.menu.unwrap(), &labels);
        mouse(
            &mut a,
            MouseEventKind::Down(MouseButton::Left),
            r.x + 2,
            r.y + 3,
            KeyModifiers::NONE,
        );
        assert_eq!(a.fsel.copied.as_deref(), Some("src/lib.rs"));
        assert!(a.fsel.menu.is_none());
    }

    #[test]
    fn open_and_reveal_build_commands_without_a_shell() {
        let (_t, root) = fixture();
        let (mut a, _) = open_lib(&root);
        key(&mut a, KeyCode::Char('o'));
        let cmd = a.fsel.opened.clone().unwrap();
        assert!(cmd[0] == "xdg-open" || cmd[0] == "open", "{cmd:?}");
        assert!(cmd.last().unwrap().ends_with("src/lib.rs"));
        assert_eq!(a.flash.as_deref(), Some("opened src/lib.rs"));
        // From the tree: its selected file.
        a.focus = Focus::Tree;
        key(&mut a, KeyCode::Char('O'));
        assert!(a.flash.as_deref().unwrap().starts_with("revealed "));
    }

    #[test]
    fn save_target_naming_and_tilde() {
        let t = tempfile::tempdir().unwrap();
        let home = t.path();
        let src = Path::new("/x/src/lib.rs");
        assert_eq!(expand_tilde("~", Some(home)), home);
        assert_eq!(expand_tilde("~/a/b", Some(home)), home.join("a/b"));
        assert_eq!(expand_tilde("~x", Some(home)), PathBuf::from("~x"));
        assert_eq!(
            save_target("~/out.rs", src, Some(home)),
            home.join("out.rs")
        );
        assert_eq!(save_target("rel.rs", src, Some(home)), home.join("rel.rs"));
        // A folder gets the file name.
        assert_eq!(save_target("~", src, Some(home)), home.join("lib.rs"));
        std::fs::write(home.join("a.txt"), "1").unwrap();
        assert_eq!(free_name(&home.join("a.txt")), home.join("a (1).txt"));
        std::fs::write(home.join("a (1).txt"), "1").unwrap();
        assert_eq!(free_name(&home.join("a.txt")), home.join("a (2).txt"));
        assert_eq!(free_name(&home.join("Makefile")), home.join("Makefile (1)"));
    }

    #[test]
    fn save_copies_bytes_creates_no_folders_and_asks_to_overwrite() {
        let (_t, root) = fixture();
        let out = tempfile::tempdir().unwrap();
        let bin = root.join("blob.bin");
        std::fs::write(&bin, [0u8, 159, 146, 150, 255]).unwrap();
        assert!(save_copy(&bin, &out.path().join("no/such/x.bin"), false)
            .unwrap_err()
            .contains("no such folder"));
        assert!(!out.path().join("no").exists());
        let (mut a, _) = open_lib(&root);
        let typ = |a: &mut App, s: &str| {
            for c in s.chars() {
                key(a, KeyCode::Char(c));
            }
        };
        // From the tree: the selected file, even binary.
        a.tree.reveal(&bin);
        a.focus = Focus::Tree;
        key(&mut a, KeyCode::Char('S'));
        // The tree holds canonical paths (macOS: /var is /private/var).
        let canon = bin.canonicalize().unwrap();
        assert!(matches!(&a.input, Some(Input::Save(s)) if s.src == canon));
        a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        let dst = out.path().join("blob.bin");
        typ(&mut a, &dst.display().to_string());
        key(&mut a, KeyCode::Enter);
        assert_eq!(std::fs::read(&dst).unwrap(), [0u8, 159, 146, 150, 255]);
        assert_eq!(a.flash, Some(format!("saved {}", dst.display())));
        // Again: it exists, so y/n is asked; n picks a new name.
        key(&mut a, KeyCode::Char('S'));
        a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        typ(&mut a, &format!("{}/", out.path().display()));
        key(&mut a, KeyCode::Enter);
        assert!(matches!(&a.input, Some(Input::Save(s)) if s.confirm.as_ref() == Some(&dst)));
        assert_eq!(crate::draw::hint_set(&a), OVERWRITE_HINTS.to_vec());
        key(&mut a, KeyCode::Char('n'));
        assert!(out.path().join("blob (1).bin").exists());
        // y overwrites; Esc cancels.
        std::fs::write(&dst, "old").unwrap();
        key(&mut a, KeyCode::Char('S'));
        a.on_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        typ(&mut a, &dst.display().to_string());
        key(&mut a, KeyCode::Enter);
        key(&mut a, KeyCode::Char('y'));
        assert_eq!(std::fs::read(&dst).unwrap().len(), 5);
        key(&mut a, KeyCode::Char('S'));
        key(&mut a, KeyCode::Esc);
        assert!(a.input.is_none());
        assert_eq!(a.flash.as_deref(), Some("not saved"));
    }

    /// No key of a Files screen means two things there.
    #[test]
    fn files_keys_do_not_clash() {
        use crate::draw::{GLOBAL_KEYS, MD_KEYS, TREE_KEYS, VIEW_KEYS};
        for t in [VIEW_KEYS, MD_KEYS, TREE_KEYS, FILE_SEL_KEYS] {
            let mut seen: Vec<(K, &str)> = vec![];
            for x in t {
                for k in x.keys {
                    if let Some((_, other)) = seen.iter().find(|(s, l)| s == k && *l != x.label) {
                        panic!("{k:?} is both {other} and {}", x.label);
                    }
                    seen.push((*k, x.label));
                }
            }
            for g in GLOBAL_KEYS {
                for k in g.keys {
                    let clash = t.iter().find(|x| x.keys.contains(k) && x.label != g.label);
                    assert!(clash.is_none(), "{k:?} clashes with a global key");
                }
            }
        }
    }
}

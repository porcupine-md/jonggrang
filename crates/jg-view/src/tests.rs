//! Snapshot tests: views rendered with `TestBackend` at two widths
//! (`src/snapshots/<name>.txt`; `UPDATE_SNAPSHOTS=1` rewrites them).
use crate::app::{App, Focus, Opts, Show};
use crate::draw::draw;
use crate::markdown;
use crate::text::plain;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const SAMPLE_MD: &str = "# Todo app

A *small* **python** project with `inline code`, ~~old~~ and a [link](https://example.com/docs).

## Features

- add tasks
- list tasks
  - nested item
- [x] done task
- [ ] open task

1. first
2. second

> A quote that is long enough to wrap around the pane at narrow widths, surely.

```python
def add(title):
    return {\"title\": title}
```

| Command | Effect | Notes |
|:--------|:------:|------:|
| add     | adds   | 1     |
| list    | shows  | 22    |

---

Autolink <https://example.org> stays once.
";

const MAIN_PY: &str = "\"\"\"Tiny todo CLI.\"\"\"
import sys


def main(argv):
    if not argv:
        print(\"usage: todo add|list\")
        return 1
    return 0


if __name__ == \"__main__\":
    sys.exit(main(sys.argv[1:]))
";

pub(crate) const LIB_RS: &str = "/// Adds two numbers.
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds() {
        assert_eq!(super::add(2, 2), 4);
    }
}
";

pub(crate) fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

/// `demo/`: a committed project, then one modified, one new and one
/// deleted file.
pub(crate) fn fixture() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let r = t.path().join("demo");
    std::fs::create_dir_all(r.join("todo")).unwrap();
    std::fs::create_dir_all(r.join("src")).unwrap();
    std::fs::write(r.join("README.md"), SAMPLE_MD).unwrap();
    std::fs::write(r.join("todo/main.py"), MAIN_PY).unwrap();
    std::fs::write(r.join("src/lib.rs"), LIB_RS).unwrap();
    std::fs::write(r.join("old.txt"), "bye\n").unwrap();
    std::fs::write(r.join(".gitignore"), "build/\n").unwrap();
    std::fs::create_dir_all(r.join("build")).unwrap();
    std::fs::write(r.join("build/out.o"), "x").unwrap();
    git(&r, &["init", "-q", "-b", "main"]);
    git(&r, &["add", "."]);
    git(&r, &["commit", "-qm", "init"]);
    std::fs::write(
        r.join("todo/main.py"),
        MAIN_PY.replace("return 0", "print(\"ok\")\n    return 0"),
    )
    .unwrap();
    std::fs::write(r.join("todo/store.py"), "DB = []\n").unwrap();
    std::fs::remove_file(r.join("old.txt")).unwrap();
    (t, r)
}

pub(crate) fn app(root: &Path, target: Option<&str>, diffs: bool) -> App {
    App::new(Opts {
        root: root.to_path_buf(),
        target: target.map(String::from),
        diffs,
        git: false,
        cwd: root.to_path_buf(),
        agents: Default::default(),
        review: None,
        changes: false,
        task: None,
        select_file: None,
        issues: false,
        jonggrang: None,
    })
}

pub(crate) fn render(app: &mut App, w: u16, h: u16) -> String {
    app.prepare(w, h);
    let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
    t.draw(|f| draw(f, app)).unwrap();
    let buf = t.backend().buffer().clone();
    let mut out = String::new();
    for y in 0..h {
        let mut line = String::new();
        for x in 0..w {
            line.push_str(buf[(x, y)].symbol());
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
}

pub(crate) fn snapshot(name: &str, got: &str) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/snapshots")
        .join(format!("{name}.txt"));
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, got).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        got, want,
        "snapshot {name} differs (UPDATE_SNAPSHOTS=1 to accept):\n{got}"
    );
}

fn widest(s: &str) -> usize {
    s.lines().map(|l| l.chars().count()).max().unwrap_or(0)
}

pub(crate) fn key(app: &mut App, c: KeyCode) {
    app.on_key(KeyEvent::new(c, KeyModifiers::NONE));
}

#[test]
fn tree_and_code_view() {
    let (_t, r) = fixture();
    let mut a = app(&r, Some("todo/main.py"), false);
    assert_eq!(a.show, Show::Source);
    assert_eq!(a.focus, Focus::Viewer);
    for (w, h) in [(80, 24), (140, 30)] {
        let out = render(&mut a, w, h);
        snapshot(&format!("code_py_{w}"), &out);
        assert!(widest(&out) <= w as usize);
        assert!(out.contains("def main(argv):"), "{out}");
    }
    // Wide: tree beside the code, with marks and the gutter change marker.
    let out = render(&mut a, 140, 30);
    for want in [
        "▾ todo",
        "▎",
        "Python",
        " 1 Files  2 Uncommitted  3 Git  4 Changes  5 Issues  demo · main",
    ] {
        assert!(out.contains(want), "missing {want:?}:\n{out}");
    }
    let row = |name: &str| out.lines().find(|l| l.contains(name)).unwrap().to_string();
    assert!(row("  main.py").contains(" M │"), "{out}");
    assert!(row("  store.py").contains(" U │"), "{out}");
    assert!(!out.contains("build"), "gitignored folder hidden:\n{out}");
    // Narrow: Tab shows the tree alone.
    key(&mut a, KeyCode::Tab);
    let out = render(&mut a, 80, 24);
    snapshot("tree_80", &out);
    assert!(out.contains("README.md") && !out.contains("def main"));
    // `.` shows ignored files.
    key(&mut a, KeyCode::Char('.'));
    assert!(render(&mut a, 80, 24).contains("build"));
}

#[test]
fn rust_file_with_line_target() {
    let (_t, r) = fixture();
    let mut a = app(&r, Some("src/lib.rs:9"), false);
    assert_eq!(a.mark_line, Some(9));
    let out = render(&mut a, 140, 30);
    snapshot("code_rs_140", &out);
    assert!(out.contains("Rust") && out.contains("fn adds()"), "{out}");
}

const CARGO_TOML: &str = r#"[package]
name = "demo"
version = "0.1.0"
edition = "2021"

[dependencies]
serde = { version = "1", features = ["derive"] }

# Release builds
[profile.release]
lto = true
"#;

const APP_TS: &str = r#"// Todo model.
export interface Todo {
  id: number;
  text: string;
  done: boolean;
}

export function toggle(t: Todo): Todo {
  return { ...t, done: !t.done };
}

const list: Array<Todo> = [];
"#;

/// TOML and TypeScript come from build.rs's extra syntaxes, not syntect's
/// bundled set (where they fell back to INI/JavaScript).
#[test]
fn toml_and_typescript_files() {
    let (_t, r) = fixture();
    std::fs::write(r.join("Cargo.toml"), CARGO_TOML).unwrap();
    std::fs::create_dir_all(r.join("web")).unwrap();
    std::fs::write(r.join("web/app.ts"), APP_TS).unwrap();
    for (file, syntax, snap, line) in [
        ("Cargo.toml", "TOML", "code_toml_100", "[profile.release]"),
        (
            "web/app.ts",
            "TypeScript",
            "code_ts_100",
            "export interface Todo {",
        ),
    ] {
        let mut a = app(&r, Some(file), false);
        let out = render(&mut a, 100, 24);
        snapshot(snap, &out);
        assert!(out.contains(syntax) && out.contains(line), "{out}");
    }
}

/// `min.js`: a short line, one 5000-char line (filler a–j, a lone `Q` at
/// char 3000), then `tail`.
fn minified(r: &Path) -> String {
    let mut long: String = "abcdefghij".repeat(500);
    long.replace_range(3000..3001, "Q");
    std::fs::write(r.join("min.js"), format!("// min\n{long}\ntail\n")).unwrap();
    long
}

/// Text rows of the viewer body (header, border and gutter stripped).
fn body_rows(a: &App, out: &str) -> Vec<String> {
    out.lines()
        .skip(2)
        .take(a.view_h)
        .map(|l| l.chars().skip(1 + a.gutter_width()).collect())
        .collect()
}

/// Soft wrap scrolls by screen rows, so a 5000-char line (63 rows at 80
/// columns) can be read to its end, not just its first screen.
#[test]
fn wrap_scrolls_inside_a_long_line() {
    let (_t, r) = fixture();
    minified(&r);
    let mut a = app(&r, Some("min.js"), false);
    a.wrap = true;
    let out = render(&mut a, 80, 24);
    let rows = a.view_h;
    assert!(out.contains("// min"), "{out}");
    // Row by row into line 2.
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('j'));
    assert_eq!((a.scroll, a.skip), (1, 1));
    let out = render(&mut a, 80, 24);
    assert!(!out.contains("// min"), "{out}");
    assert!(out.contains("line 2 row 2"), "status shows the row: {out}");
    // Page down twice: still inside line 2, deeper.
    key(&mut a, KeyCode::PageDown);
    key(&mut a, KeyCode::PageDown);
    assert_eq!((a.scroll, a.skip), (1, 1 + 2 * rows));
    let out = render(&mut a, 80, 24);
    assert!(!out.contains("tail"), "{out}");
    // The end: the last rows of line 2, then line 3 at the bottom.
    key(&mut a, KeyCode::Char('G'));
    let out = render(&mut a, 80, 24);
    let body = body_rows(&a, &out);
    assert_eq!(a.scroll, 1);
    assert!(a.skip > 40, "deep inside line 2: {}", a.skip);
    assert!(body.iter().any(|l| l.ends_with("hij")), "{out}");
    assert!(
        out.contains("   3 ▎ tail") || out.contains("3   tail"),
        "{out}"
    );
    // Further down does nothing; back up row by row crosses into line 1.
    let end = (a.scroll, a.skip);
    key(&mut a, KeyCode::Char('j'));
    assert_eq!((a.scroll, a.skip), end);
    key(&mut a, KeyCode::Char('g'));
    assert_eq!((a.scroll, a.skip), (0, 0));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('k'));
    key(&mut a, KeyCode::Char('k'));
    assert_eq!((a.scroll, a.skip), (0, 0));
    // From line 2 row 1, one row up is line 1.
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('k'));
    assert_eq!((a.scroll, a.skip), (0, 0));
    // Wrap off: back to whole lines.
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('w'));
    assert_eq!(a.skip, 0);
}

/// Search hits and `path:LINE` targets land on the right row when wrapped.
#[test]
fn wrap_search_and_line_target() {
    let (_t, r) = fixture();
    let long = minified(&r);
    let mut a = app(&r, Some("min.js"), false);
    a.wrap = true;
    render(&mut a, 80, 24);
    a.on_key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::NONE));
    a.on_key(KeyEvent::new(KeyCode::Char('Q'), KeyModifiers::NONE));
    a.on_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
    assert_eq!(a.search.as_ref().unwrap().hits, vec![(1, 3000, 3001)]);
    let out = render(&mut a, 80, 24);
    assert_eq!(a.scroll, 1);
    assert!(a.skip > 20, "scrolled into line 2: {}", a.skip);
    let body = body_rows(&a, &out);
    let at = body.iter().position(|l| l.contains('Q'));
    let at = at.unwrap_or_else(|| panic!("hit not on screen:\n{out}"));
    assert!(
        (a.view_h / 4..a.view_h / 2).contains(&at),
        "hit about a third down (row {at} of {}):\n{out}",
        a.view_h
    );
    // The rows shown are consecutive slices of the line.
    let joined: String = body[..at + 1].concat();
    assert!(long.contains(&joined), "rows are a slice of line 2");
    // path:LINE with wrap on: line 3 about a third down, under the end of
    // the long line 2 (the file goes on, so nothing clamps it).
    let more: String = (4..=40).map(|i| format!("line {i}\n")).collect();
    std::fs::write(r.join("long.js"), format!("// min\n{long}\ntail\n{more}")).unwrap();
    a.open(&r.join("long.js"), Some(3));
    let out = render(&mut a, 80, 24);
    assert_eq!(a.mark_line, Some(3));
    assert_eq!(a.scroll, 1, "{out}");
    let at = out.lines().position(|l| l.contains("tail")).unwrap();
    assert_eq!(at - 2, a.view_h / 3, "{out}");
    assert!(body_rows(&a, &out)[0].starts_with(|c: char| c.is_ascii_lowercase()));
    // Without wrap the same target keeps the old line-based placement.
    a.wrap = false;
    a.open(&r.join("long.js"), Some(20));
    render(&mut a, 80, 24);
    assert_eq!((a.scroll, a.skip), (19 - a.view_h / 3, 0));
}

#[test]
fn markdown_preview_and_source() {
    let (_t, r) = fixture();
    let mut a = app(&r, None, false);
    // README opens by default, rendered.
    assert_eq!(a.show, Show::Rendered);
    a.focus = Focus::Viewer;
    for (w, h) in [(80, 40), (160, 44)] {
        let out = render(&mut a, w, h);
        snapshot(&format!("markdown_{w}"), &out);
        assert!(widest(&out) <= w as usize);
        assert!(
            out.contains("Todo app") && !out.contains("# Todo app"),
            "{out}"
        );
    }
    a.focus = Focus::Viewer;
    key(&mut a, KeyCode::Char('m'));
    assert_eq!(a.show, Show::Source);
    assert!(render(&mut a, 140, 30).contains("# Todo app"));
}

#[test]
fn diffs_mode() {
    let (_t, r) = fixture();
    let mut a = app(&r, None, true);
    let rels: Vec<String> = a.changed.iter().map(|c| a.rel(&c.0)).collect();
    assert_eq!(rels, ["old.txt", "todo/main.py", "todo/store.py"]);
    for (w, h) in [(80, 24), (140, 30)] {
        let out = render(&mut a, w, h);
        snapshot(&format!("diffs_{w}"), &out);
        assert!(widest(&out) <= w as usize);
    }
    key(&mut a, KeyCode::Char('j'));
    let out = render(&mut a, 140, 30);
    assert!(out.contains("+     print(\"ok\")"), "{out}");
    key(&mut a, KeyCode::Char('j'));
    assert!(render(&mut a, 140, 30).contains("+ DB = []"));
    // D leaves diffs mode, back to the file.
    key(&mut a, KeyCode::Char('D'));
    assert_eq!(a.show, Show::Source);
}

#[test]
fn search_and_finder() {
    let (_t, r) = fixture();
    let mut a = app(&r, Some("todo/main.py"), false);
    render(&mut a, 140, 30);
    key(&mut a, KeyCode::Char('/'));
    for c in "return".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    key(&mut a, KeyCode::Enter);
    let s = a.search.clone().unwrap();
    assert_eq!(s.hits.len(), 2);
    key(&mut a, KeyCode::Char('n'));
    assert_eq!(a.search.as_ref().unwrap().cur, 1);
    // Finder from the tree.
    a.focus = Focus::Tree;
    key(&mut a, KeyCode::Char('/'));
    for c in "lib".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    let out = render(&mut a, 140, 30);
    assert!(
        out.contains("find file") && out.contains("src/lib.rs"),
        "{out}"
    );
    key(&mut a, KeyCode::Enter);
    assert!(a.doc.as_ref().unwrap().path.ends_with("src/lib.rs"));
    assert_eq!(a.tree.selected().unwrap().name, "lib.rs");
}

#[test]
fn notices_for_binary_large_and_images() {
    let (_t, r) = fixture();
    std::fs::write(r.join("blob.bin"), [0u8, 1, 2]).unwrap();
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
    png.extend(16u32.to_be_bytes());
    png.extend(8u32.to_be_bytes());
    std::fs::write(r.join("logo.png"), png).unwrap();
    let mut a = app(&r, Some("blob.bin"), false);
    assert!(render(&mut a, 140, 30).contains("binary file"));
    let mut a = app(&r, Some("logo.png"), false);
    let out = render(&mut a, 140, 30);
    assert!(
        out.contains("image · PNG") && out.contains("16 × 8 px"),
        "{out}"
    );
}

#[test]
fn help_overlay_and_hint_bar_fit() {
    let (_t, r) = fixture();
    let mut a = app(&r, None, false);
    key(&mut a, KeyCode::Char('?'));
    let out = render(&mut a, 80, 24);
    assert!(
        out.contains("files · help") && out.contains("any key closes"),
        "{out}"
    );
    key(&mut a, KeyCode::Char('x'));
    assert!(!a.help);
    for w in [60u16, 80, 120] {
        let out = render(&mut a, w, 24);
        assert!(widest(&out) <= w as usize);
        assert!(out.contains("q quit"), "hint bar at {w}:\n{out}");
    }
}

fn md_text(w: usize) -> Vec<String> {
    markdown::render(SAMPLE_MD, w)
        .iter()
        .map(|l| plain(&l.spans).trim_end().to_string())
        .collect()
}

#[test]
fn markdown_to_lines() {
    let l = md_text(60);
    let has = |s: &str| l.iter().any(|x| x.contains(s));
    assert_eq!(l[0], " Todo app");
    assert!(l[1].trim_start().starts_with("━━━━"));
    assert!(has(
        "A small python project with inline code, old and a link"
    ));
    assert!(has(" (https://example.com/docs)."));
    assert!(has(" Features"));
    assert!(has(" • add tasks"));
    assert!(has("   ◦ nested item"));
    assert!(has(" ☑ done task"));
    assert!(has(" ☐ open task"));
    assert!(has(" 1. first") && has(" 2. second"));
    assert!(has(" │ A quote"));
    assert!(has("def add(title):") && has("python "));
    assert!(has("Command │ Effect │ Notes"));
    assert!(has("────────┼────────┼──────"));
    assert!(has("add     │  adds  │     1"));
    assert!(has("Autolink https://example.org stays once."));
    assert!(l.iter().any(|x| x.trim() == "─".repeat(59)));
    // Narrow: the quote wraps and keeps its bar on every row.
    let n = md_text(30);
    let quote: Vec<&String> = n.iter().filter(|x| x.starts_with(" │")).collect();
    assert!(quote.len() >= 3, "{n:#?}");
    assert!(n.iter().all(|x| crate::text::str_width(x) <= 30), "{n:#?}");
    // Styles: heading bold cyan, emphasis italic, link underlined.
    let lines = markdown::render(SAMPLE_MD, 60);
    let span = |t: &str| {
        lines
            .iter()
            .flat_map(|l| l.spans.iter())
            .find(|s| s.content.contains(t))
            .unwrap()
            .style
    };
    use ratatui::style::Modifier;
    assert!(span("Todo").add_modifier.contains(Modifier::BOLD));
    assert!(span("small").add_modifier.contains(Modifier::ITALIC));
    assert!(span("link").add_modifier.contains(Modifier::UNDERLINED));
    assert!(span("old").add_modifier.contains(Modifier::CROSSED_OUT));
}

#[test]
fn mouse_clicks_tree_rows_and_wheel_scrolls() {
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};
    let (_t, r) = fixture();
    let mut a = app(&r, Some("todo/main.py"), false);
    render(&mut a, 140, 12);
    let ev = |kind, row| MouseEvent {
        kind,
        column: 3,
        row,
        modifiers: KeyModifiers::NONE,
    };
    // Row 2 is the first tree entry (`src`): a click expands it.
    a.on_mouse(ev(MouseEventKind::Down(MouseButton::Left), 2));
    assert_eq!(a.focus, Focus::Tree);
    assert!(a.tree.rows[0].expanded);
    // Click `lib.rs` (now row 3): opens it.
    a.on_mouse(ev(MouseEventKind::Down(MouseButton::Left), 3));
    assert!(a.doc.as_ref().unwrap().path.ends_with("src/lib.rs"));
    // Wheel over the viewer scrolls it.
    render(&mut a, 140, 12);
    a.on_mouse(MouseEvent {
        column: 80,
        ..ev(MouseEventKind::ScrollDown, 5)
    });
    assert_eq!(a.scroll, 3);
}

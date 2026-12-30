//! Header tabs (keys shown, click hit-testing) and the hint bar generated
//! from the binding tables.
use crate::app::{Focus, Mode};
use crate::draw::{self, header_hit, header_tabs};
use crate::keys::{bar, Bind, K};
use crate::tests::{app, fixture, render, snapshot};
use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::layout::Rect;

fn click(a: &mut crate::app::App, column: u16, row: u16) {
    a.on_mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column,
        row,
        modifiers: KeyModifiers::NONE,
    });
}

#[test]
fn header_tabs_show_their_keys_and_hit_test_by_column() {
    let tabs = header_tabs(Rect::new(0, 0, 120, 1), Mode::Files);
    let modes: Vec<Mode> = tabs.iter().map(|t| t.0).collect();
    assert_eq!(
        modes,
        [
            Mode::Files,
            Mode::Diffs,
            Mode::Git,
            Mode::Changes,
            Mode::Issues
        ]
    );
    // Tabs touch: each starts where the previous one ends.
    for w in tabs.windows(2) {
        assert_eq!(w[0].2, w[1].1);
    }
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    let screen = render(&mut a, 120, 20);
    let header = screen.lines().next().unwrap();
    assert!(
        header.starts_with(" 1 Files  2 Uncommitted  3 Git  4 Changes  5 Issues "),
        "{header}"
    );
    for (m, x0, x1) in header_tabs(a.areas.header, a.mode) {
        assert_eq!(header_hit(&a, x0, 0), Some(m));
        assert_eq!(header_hit(&a, x1 - 1, 0), Some(m));
    }
    let end = header_tabs(a.areas.header, a.mode).last().unwrap().2;
    assert_eq!(header_hit(&a, end, 0), None, "past the last tab");
    assert_eq!(header_hit(&a, 2, 1), None, "below the header");
}

/// A phone-width viewer (46 columns): the inactive tabs show only their
/// key, so the header fits and every tab can still be clicked.
#[test]
fn narrow_header_shows_keys_only_for_inactive_tabs() {
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    let screen = render(&mut a, 46, 20);
    let header = screen.lines().next().unwrap();
    assert!(header.starts_with(" 1 Files  2  3  4  5 "), "{header}");
    assert!(header.chars().count() <= 46, "{header}");
    let tabs = header_tabs(a.areas.header, a.mode);
    assert!(tabs.last().unwrap().2 <= 46);
    click(&mut a, tabs[3].1 + 1, 0);
    let screen = render(&mut a, 46, 20);
    assert_eq!(a.mode, Mode::Changes);
    let header = screen.lines().next().unwrap();
    assert!(header.starts_with(" 1  2  3  4 Changes  5 "), "{header}");
}

#[test]
fn clicking_a_header_tab_switches_the_view() {
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    render(&mut a, 120, 20);
    let tabs = header_tabs(a.areas.header, a.mode);
    for (m, x0, _) in tabs.iter().rev().chain(tabs.iter()) {
        click(&mut a, x0 + 1, 0);
        render(&mut a, 120, 20);
        assert_eq!(a.mode, *m);
    }
    // A click below the header still goes to the panes.
    click(&mut a, tabs[0].1 + 1, 0);
    render(&mut a, 120, 20);
    assert_eq!(a.mode, Mode::Files);
    a.focus = Focus::Viewer;
    let y = a.areas.left.unwrap().y + 1;
    click(&mut a, 2, y);
    assert_eq!(a.focus, Focus::Tree);
    assert_eq!(a.mode, Mode::Files);
}

fn tables() -> Vec<(&'static str, &'static [Bind])> {
    crate::keys::tables()
}

/// A label names the keys it stands for: every letter key appears in it.
#[test]
fn hint_labels_name_their_keys() {
    for (name, t) in tables() {
        for x in t {
            assert!(!x.label.is_empty() && !x.long.is_empty(), "{name}");
            for k in x.keys {
                let c = match k {
                    K::Ch(' ') => continue,
                    K::Ch(c) if c.is_ascii_digit() => continue,
                    K::Ch(c) => *c,
                    K::Ctrl(c) => c.to_ascii_uppercase(),
                    K::Code(_) => continue,
                };
                assert!(
                    x.label.contains(c),
                    "{name}: label {:?} does not name key {c:?}",
                    x.label
                );
            }
        }
    }
}

/// The bar of each plain screen is exactly its table's bar bindings, and
/// every screen ends with `? help` and `q quit` (or a way out).
#[test]
fn the_hint_bar_is_generated_from_the_screen_table() {
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    render(&mut a, 120, 20);
    for mode in [Mode::Files, Mode::Diffs, Mode::Changes, Mode::Issues] {
        a.set_mode(mode);
        for focus in [Focus::Tree, Focus::Viewer] {
            a.focus = focus;
            render(&mut a, 120, 20);
            let t = draw::screen_keys(&a);
            let review = a.dv.as_ref().is_some_and(|d| d.review.is_some());
            assert_eq!(draw::hint_set(&a), bar(t, review), "{mode:?} {focus:?}");
            assert!(t.iter().any(|x| x.label == "?"), "{mode:?} {focus:?}");
        }
    }
    a.set_mode(Mode::Git);
    render(&mut a, 120, 20);
    assert_eq!(draw::hint_set(&a), bar(crate::gitdraw::git_keys(&a), false));
}

/// The full help lists the keys of every screen, from the same tables,
/// each key once.
#[test]
fn help_lists_the_bindings() {
    let secs = draw::help_sections();
    let titles: Vec<&str> = secs.iter().map(|s| s.0).collect();
    assert_eq!(
        titles,
        ["Everywhere", "Tree and lists", "File", "Diff", "Issues"]
    );
    let labels: Vec<&str> = secs.iter().flat_map(|s| s.1.iter().map(|x| x.0)).collect();
    for l in [
        "1 2 3 4 5",
        "Ctrl-P",
        "p",
        "o",
        "PgUp/PgDn",
        "]/[",
        "n/N",
        "s",
        "f",
        "v",
        "m",
    ] {
        assert!(labels.contains(&l), "help misses {l}: {labels:?}");
    }
    assert!(!labels.contains(&"1-5"), "1-5 is covered by 1 2 3 4 5");
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    a.help = true;
    let screen = render(&mut a, 120, 40);
    for d in ["views (see the header)", "split/unified", "select lines"] {
        assert!(screen.contains(d), "help misses {d}:\n{screen}");
    }
}

fn last_lines(s: &str, n: usize) -> String {
    let v: Vec<&str> = s.lines().collect();
    v[v.len() - n..].join("\n") + "\n"
}

#[test]
fn hint_bar_snapshots_at_80_and_160_columns() {
    let (_t, root) = fixture();
    let mut out = String::new();
    for w in [80u16, 160] {
        let mut a = app(&root, None, false);
        for (name, mode, focus) in [
            ("tree", Mode::Files, Focus::Tree),
            ("uncommitted", Mode::Diffs, Focus::Tree),
            ("uncommitted diff", Mode::Diffs, Focus::Viewer),
            ("changes", Mode::Changes, Focus::Tree),
            ("issues", Mode::Issues, Focus::Tree),
            ("git", Mode::Git, Focus::Tree),
        ] {
            a.set_mode(mode);
            a.focus = focus;
            let s = render(&mut a, w, 20);
            out.push_str(&format!("── {w} · {name}\n"));
            out.push_str(&last_lines(&s, 1));
        }
        let s = render(&mut a, w, 20);
        assert!(s.lines().last().unwrap().contains("? help"), "{s}");
    }
    snapshot("hint_bar", &out);
}

// ───────────── configurable keys ([viewer.keys]) ─────────────

use crate::keys::{set_thread_keymaps, Keymap, BOARD_ACTIONS, VIEWER_ACTIONS};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

/// Tables with no configurable keys: text input, modals, help.
const FIXED: &[&str] = &[
    "issues input",
    "jump",
    "select",
    "file select",
    "edit",
    "menu",
    "git confirm",
    "git prompt",
    "git choice",
    "git commit",
    "git message",
    "git help",
];

fn viewer(cfg: &str) -> Keymap {
    Keymap::from_config("viewer", VIEWER_ACTIONS, cfg)
}

fn ev(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE)
}

#[test]
fn every_table_has_a_distinct_name() {
    for (name, t) in tables() {
        assert_eq!(crate::keys::table_name(t), Some(name));
    }
}

/// Every key of every configurable screen belongs to an action of that
/// screen, and the defaults never put two actions on one key.
#[test]
fn every_key_has_an_action_and_defaults_do_not_conflict() {
    let d = viewer("[viewer.keys]\n");
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    let b = Keymap::from_config("board", BOARD_ACTIONS, "[board.keys]\n");
    assert!(b.problems.is_empty(), "{:?}", b.problems);
    for (name, t) in tables() {
        if FIXED.contains(&name) {
            continue;
        }
        for x in t {
            for k in x.keys {
                assert!(
                    VIEWER_ACTIONS
                        .iter()
                        .any(|a| a.tables.contains(&name) && a.keys.contains(k)),
                    "{name}: {k:?} ({}) has no action",
                    x.label
                );
            }
        }
    }
    for a in VIEWER_ACTIONS {
        for t in a.tables {
            assert!(
                tables().iter().any(|x| x.0 == *t),
                "{}: no table {t}",
                a.name
            );
        }
    }
}

#[test]
fn defaults_are_unchanged() {
    let d = viewer("");
    assert_eq!(d, Keymap::defaults("viewer", VIEWER_ACTIONS));
    assert!(d.is_default());
    for c in ['j', 'q', '/', 'D'] {
        assert_eq!(d.remap("tree", ev(c)), Some(ev(c)));
    }
    assert_eq!(d.relabel("tree", "j/k", None), "j/k");
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    render(&mut a, 120, 20);
    assert!(bar(draw::TREE_KEYS, false).contains(&("/", "find file", "find")));
}

/// A rebind works on the real screen and shows in its hint bar; the old
/// key no longer does anything there.
#[test]
fn a_rebind_works_and_shows_in_the_hint_bar() {
    let v = viewer("[viewer.keys]\nsearch = \"F\"\ndown = [\"J\", \"down\"]\n");
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    set_thread_keymaps(Keymap::defaults("board", BOARD_ACTIONS), v);
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    a.focus = Focus::Tree;
    let screen = render(&mut a, 160, 20);
    let last = screen.lines().last().unwrap();
    assert!(last.contains("F find"), "{last}");
    assert!(
        last.contains("J/k move") || last.contains("J/↓/k move"),
        "{last}"
    );
    a.on_key(ev('/'));
    assert!(a.input.is_none(), "the old key is free");
    a.on_key(ev('F'));
    assert!(a.input.is_some(), "the new key searches");
    set_thread_keymaps(
        Keymap::defaults("board", BOARD_ACTIONS),
        Keymap::defaults("viewer", VIEWER_ACTIONS),
    );
}

#[test]
fn conflicts_unknown_actions_and_bad_keys_are_reported_and_ignored() {
    let v = viewer("[viewer.keys]\nsearch = \"j\"\nbogus = \"x\"\nwrap = \"ctrl+\"\nquit = 3\n");
    let p = v.problems.join("\n");
    assert!(p.contains("`j` would take both down and search"), "{p}");
    assert!(p.contains("unknown action `bogus`"), "{p}");
    assert!(p.contains("wrap"), "{p}");
    assert!(p.contains("quit = 3"), "{p}");
    assert!(v.is_default(), "every bad entry is dropped");
    assert_eq!(v.remap("tree", ev('j')), Some(ev('j')));
    assert_eq!(v.remap("tree", ev('/')), Some(ev('/')));
    // A broken file is candi's to report: defaults, no crash.
    assert!(viewer("[viewer.keys\n").is_default());
}

#[test]
fn rebinding_is_per_screen() {
    let v = viewer("[viewer.keys]\ngit_discard = \"X\"\n");
    assert!(v.problems.is_empty(), "{:?}", v.problems);
    assert_eq!(v.remap("git files", ev('X')), Some(ev('d')));
    assert_eq!(v.remap("git files", ev('d')), None);
    // `d` in a file view is toggle_diff, untouched.
    assert_eq!(v.remap("view", ev('d')), Some(ev('d')));
    assert_eq!(v.relabel("git files", "d", Some(&[K::Ch('d')])), "X");
    assert_eq!(v.relabel("view", "d", Some(&[K::Ch('d')])), "d");
}

#[test]
fn docs_list_every_action() {
    let doc = include_str!("../../../docs/keybindings.md");
    for a in VIEWER_ACTIONS.iter().chain(BOARD_ACTIONS) {
        assert!(
            doc.contains(&format!("`{}`", a.name)),
            "docs/keybindings.md misses `{}`",
            a.name
        );
    }
}

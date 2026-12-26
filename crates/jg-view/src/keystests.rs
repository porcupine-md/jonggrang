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

/// Every table a screen of the viewer can show.
fn tables() -> Vec<(&'static str, &'static [Bind])> {
    use crate::diffview::{JUMP_KEYS, KEYS};
    use crate::review::{EDIT_KEYS, MENU_KEYS, QUEUE_KEYS, REVIEW_KEYS, SEL_KEYS};
    let mut v: Vec<(&'static str, &'static [Bind])> = vec![
        ("global", draw::GLOBAL_KEYS),
        ("tree", draw::TREE_KEYS),
        ("diffs list", draw::DIFFS_LIST_KEYS),
        ("view", draw::VIEW_KEYS),
        ("markdown", draw::MD_KEYS),
        ("diff", draw::DIFF_KEYS),
        ("uncommitted diff", draw::UNCOMMITTED_DIFF_KEYS),
        ("commits", draw::COMMITS_LIST_KEYS),
        ("commit diff", draw::COMMIT_DIFF_KEYS),
        ("issues", crate::issuesview::ISSUES_LIST_KEYS),
        ("issue", crate::issuesview::ISSUE_KEYS),
        ("issues input", crate::issuesview::ISSUES_INPUT_KEYS),
        ("diffview", KEYS),
        ("jump", JUMP_KEYS),
        ("select", SEL_KEYS),
        ("edit", EDIT_KEYS),
        ("menu", MENU_KEYS),
        ("review", REVIEW_KEYS),
        ("queue", QUEUE_KEYS),
    ];
    v.extend(crate::gitdraw::TABLES.iter().copied());
    v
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

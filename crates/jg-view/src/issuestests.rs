//! The Issues view: list, detail, filter, pickup and PR prompts, rendered
//! with `TestBackend` (snapshots `issues_*`). Data is set directly: the
//! view has no source here, so nothing runs gh, glab or jonggrang.
use crate::app::{App, Focus, Mode};
use crate::draw;
use crate::issues::{Action, Comment, Detail, ListReply, Msg, Row};
use crate::keys::bar;
use crate::tests::{app, fixture, key, render, snapshot};
use ratatui::crossterm::event::KeyCode;

/// 2026-12-24T10:00:00Z
const NOW: i64 = 1_798_106_400;
const DAY: i64 = 86_400;

fn rows() -> Vec<Row> {
    vec![
        Row {
            number: 42,
            title: "Login form loses the password on a failed submit".into(),
            labels: vec!["bug".into(), "ui".into()],
            assignees: vec!["dewi".into()],
            author: "budi".into(),
            created_at: NOW - 2 * DAY,
            comments: 2,
            url: "https://github.com/acme/todo/issues/42".into(),
            picked: None,
        },
        Row {
            number: 17,
            title: "Dark mode".into(),
            labels: vec!["feature".into()],
            author: "sari".into(),
            created_at: NOW - 3 * 3600,
            url: "https://github.com/acme/todo/issues/17".into(),
            picked: Some("branch issue-17-dark-mode".into()),
            ..Row::default()
        },
        Row {
            number: 5,
            title: "Crash when the list is empty".into(),
            labels: vec!["bug".into()],
            author: "budi".into(),
            created_at: NOW - 40 * DAY,
            comments: 0,
            url: "https://github.com/acme/todo/issues/5".into(),
            ..Row::default()
        },
    ]
}

fn detail() -> Detail {
    Detail {
        number: 42,
        title: "Login form loses the password on a failed submit".into(),
        body: "Steps:\n\n1. Type a wrong password\n2. Press **Sign in**\n\nThe password field is empty again. Keep it.".into(),
        url: "https://github.com/acme/todo/issues/42".into(),
        author: "budi".into(),
        created_at: NOW - 2 * DAY,
        state: "open".into(),
        labels: vec!["bug".into(), "ui".into()],
        assignees: vec!["dewi".into()],
        comments: vec![
            Comment {
                author: "dewi".into(),
                body: "I can reproduce it in `form.py`.".into(),
                created_at: NOW - DAY,
            },
            Comment {
                author: "budi".into(),
                body: "Thanks!".into(),
                created_at: NOW - 3600,
            },
        ],
        picked: None,
    }
}

/// The Issues view with three issues and #42's detail.
fn issues_app(root: &std::path::Path) -> App {
    let mut a = app(root, None, false);
    a.issues.clock = Some(NOW);
    a.set_mode(Mode::Issues);
    a.issues.set_list(ListReply {
        forge: "github".into(),
        error: None,
        issues: rows(),
    });
    a.issues.details.insert(42, detail());
    a
}

#[test]
fn issues_snapshots_at_80_and_120_columns() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    let wide = render(&mut a, 120, 24);
    snapshot("issues_120", &wide);
    for want in [
        " 5 Issues ",
        "open issues",
        "#42 Login form",
        "@dewi",
        "▶#17 Dark mode",
        "#42 Login form loses the password on a failed submit",
        "@budi opened 2d ago · open",
        "labels bug, ui",
        "comments",
        "I can reproduce it in form.py.",
        "3 open · 1 picked up · github",
    ] {
        assert!(wide.contains(want), "missing {want:?}:\n{wide}");
    }
    // Narrow: one pane at a time; Tab shows the issue.
    let narrow = render(&mut a, 80, 24);
    snapshot("issues_80_list", &narrow);
    assert!(
        narrow.contains("#5 Crash when the list is empty"),
        "{narrow}"
    );
    assert!(!narrow.contains("labels bug, ui"), "{narrow}");
    key(&mut a, KeyCode::Tab);
    let narrow = render(&mut a, 80, 24);
    snapshot("issues_80_detail", &narrow);
    assert!(narrow.contains("labels bug, ui"), "{narrow}");
    assert!(narrow.lines().all(|l| l.chars().count() <= 80), "{narrow}");
}

#[test]
fn moving_selects_and_the_detail_follows() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    render(&mut a, 120, 24);
    key(&mut a, KeyCode::Char('j'));
    let s = render(&mut a, 120, 24);
    assert_eq!(a.issues.selected().unwrap().number, 17);
    assert!(s.contains("picked up branch issue-17-dark-mode"), "{s}");
    // No source: the detail says so instead of waiting forever.
    assert!(s.contains("no issue source"), "{s}");
    key(&mut a, KeyCode::Char('G'));
    assert_eq!(a.issues.selected().unwrap().number, 5);
    key(&mut a, KeyCode::Char('g'));
    assert_eq!(a.issues.selected().unwrap().number, 42);
    // ⏎ reads the issue; j then scrolls it; h goes back.
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.focus, Focus::Viewer);
    render(&mut a, 120, 12);
    key(&mut a, KeyCode::Char('j'));
    render(&mut a, 120, 12);
    assert_eq!(a.issues.dscroll, 1);
    key(&mut a, KeyCode::Char('h'));
    assert_eq!(a.focus, Focus::Tree);
}

#[test]
fn slash_filters_the_list() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    render(&mut a, 120, 24);
    key(&mut a, KeyCode::Char('/'));
    for c in "bug".chars() {
        key(&mut a, KeyCode::Char(c));
    }
    let s = render(&mut a, 120, 24);
    assert!(s.contains("/bug▏"), "{s}");
    assert!(!s.contains("#17 Dark mode"), "{s}");
    key(&mut a, KeyCode::Enter);
    assert_eq!(a.issues.filter, "bug");
    let s = render(&mut a, 120, 24);
    assert!(s.contains("/bug 2/3"), "{s}");
    assert!(s.contains("#5 Crash"), "{s}");
    // Esc clears the filter first, then quits.
    key(&mut a, KeyCode::Esc);
    assert_eq!(a.issues.filter, "");
    assert_eq!(a.issues.visible().len(), 3);
}

#[test]
fn pickup_and_pr_ask_first() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    render(&mut a, 120, 24);
    // #42 is free: p asks, any other key cancels.
    key(&mut a, KeyCode::Char('p'));
    assert_eq!(a.issues.confirm, Some(Action::Pickup(42)));
    let s = render(&mut a, 120, 24);
    assert!(s.contains("Pick up #42?"), "{s}");
    assert_eq!(draw::hint_set(&a)[0].0, "y");
    key(&mut a, KeyCode::Char('n'));
    assert_eq!(a.issues.confirm, None);
    assert_eq!(a.flash.as_deref(), Some("cancelled"));
    // o on an issue nobody picked up says what to do.
    key(&mut a, KeyCode::Char('o'));
    assert_eq!(a.issues.confirm, None);
    assert!(a.flash.as_deref().unwrap().contains("p picks it up first"));
    // #17 is picked up: p refuses, o asks.
    key(&mut a, KeyCode::Char('j'));
    key(&mut a, KeyCode::Char('p'));
    assert!(a.flash.as_deref().unwrap().contains("already picked up"));
    key(&mut a, KeyCode::Char('o'));
    assert_eq!(a.issues.confirm, Some(Action::Pr(17)));
    let s = render(&mut a, 120, 24);
    assert!(s.contains("Open a pull request for #17?"), "{s}");
    // y with no source runs nothing and leaves nothing busy.
    key(&mut a, KeyCode::Char('y'));
    assert_eq!(a.issues.busy, None);
}

#[test]
fn a_missing_forge_cli_shows_one_line_with_the_fix() {
    let (_t, root) = fixture();
    let mut a = app(&root, None, false);
    a.set_mode(Mode::Issues);
    a.issues.set_list(ListReply {
        forge: "github".into(),
        error: Some("gh is not logged in: run `gh auth login`".into()),
        issues: vec![],
    });
    let s = render(&mut a, 120, 20);
    assert!(
        s.contains("gh is not logged in: run `gh auth login`"),
        "{s}"
    );
    assert!(s.contains("Fix the line on the left, then press r."), "{s}");
}

#[test]
fn replies_from_the_background_update_the_view() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    render(&mut a, 120, 24);
    let mut d = detail();
    d.number = 5;
    d.title = "Crash when the list is empty".into();
    d.body = "Fresh body".into();
    a.issues.inject(Msg::Show(5, Ok(d)));
    a.issues.inject(Msg::Done(crate::issues::ActionReply {
        ok: false,
        message: "#5 is closed".into(),
        ..Default::default()
    }));
    a.poll_issues();
    assert_eq!(a.flash.as_deref(), Some("#5 is closed"));
    key(&mut a, KeyCode::Char('G'));
    let s = render(&mut a, 120, 24);
    assert!(s.contains("Fresh body"), "{s}");
}

#[test]
fn the_issues_hint_bar_comes_from_its_tables() {
    let (_t, root) = fixture();
    let mut a = issues_app(&root);
    for focus in [Focus::Tree, Focus::Viewer] {
        a.focus = focus;
        render(&mut a, 120, 24);
        let t = draw::screen_keys(&a);
        assert_eq!(draw::hint_set(&a), bar(t, false), "{focus:?}");
        assert!(t.iter().any(|x| x.label == "?"));
    }
    a.focus = Focus::Tree;
    let s = render(&mut a, 160, 24);
    let last = s.lines().last().unwrap();
    for want in ["p pick up", "o open pull request", "/ search", "r refresh"] {
        assert!(last.contains(want), "{last}");
    }
}

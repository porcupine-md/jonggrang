use super::*;
use crate::input::TerminalKey;
use crossterm::event::KeyModifiers;

/// A fake local `jonggrang`: logs each argv line to `log`, answers `list`
/// from `list.json` and `import` / `test` with canned JSON, fails `test bad`.
struct Fake {
    dir: TempDir,
}

/// A temp dir removed on drop.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("candi-local-mcp-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Fake {
    fn new(list: &str) -> Self {
        let dir = TempDir::new();
        std::fs::write(dir.path().join("list.json"), list).unwrap();
        let script = format!(
            r#"#!/bin/sh
D='{d}'
echo "$*" >> "$D/log"
[ "$1 $2 $3" = "machine mcp --json" ] || {{ echo "error: bad prefix" >&2; exit 2; }}
shift 3
case "$1" in
  list) cat "$D/list.json" ;;
  test)
    if [ "$2" = bad ]; then echo "Error: testing local MCP server bad" >&2; echo "Caused by: boom" >&2; exit 1; fi
    echo '{{"ok":true,"name":"'"$2"'","server":"fake","tools":["echo","env","rm"]}}' ;;
  import)
    echo '{{"imported":false,"found":[{{"original":"Git_Hub","source":"x","server":{{"name":"git-hub","transport":"stdio","command":"npx","args":["gh"]}}}},{{"original":"web","source":"x","server":{{"name":"web","transport":"http","url":"https://w"}}}},{{"original":"old","source":"x","skipped":"sse transport is not supported"}}]}}' ;;
  *) echo '{{"ok":true}}' ;;
esac
"#,
            d = dir.path().display()
        );
        let path = dir.path().join("jonggrang");
        std::fs::write(&path, script).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { dir }
    }

    fn program(&self) -> std::path::PathBuf {
        self.dir.path().join("jonggrang")
    }

    /// The argv after `machine mcp --json`, one per call.
    fn calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim_start_matches("machine mcp --json ").to_owned())
            .collect()
    }
}

const LIST: &str = r#"[
 {"name":"gh","enabled":true,"transport":"stdio","scope":{"all":true},"tools":[],"command":"npx","args":["-y","srv"],"env_keys":["TOKEN"]},
 {"name":"docs","enabled":false,"transport":"http","scope":{"all":false,"sessions":["proj"]},"tools":["echo"],"url":"https://x/mcp","header_keys":["Authorization"]},
 {"name":"bad","enabled":true,"transport":"stdio","scope":{"all":false,"machines":["box"]},"tools":[],"command":"x"}
]"#;

fn remote() -> McpConnection {
    McpConnection {
        remote: Some(("dev@box".into(), "proj".into())),
        machine: Some("box".into()),
    }
}

fn open(fake: &Fake, connection: McpConnection) -> LocalMcpOverlay {
    let mut o = LocalMcpOverlay::new(fake.program(), connection);
    o.settle();
    o
}

fn key(o: &mut LocalMcpOverlay, code: KeyCode) {
    o.handle_key(&TerminalKey::new(code, KeyModifiers::NONE));
    o.settle();
}

fn select(o: &mut LocalMcpOverlay, name: &str) {
    o.selected = o.entries().iter().position(|e| e.name == name).unwrap();
}

#[test]
fn list_shows_entries_and_status_for_this_connection() {
    let fake = Fake::new(LIST);
    let o = open(&fake, remote());
    assert_eq!(fake.calls(), ["list"]);
    let status: Vec<McpStatus> = o.entries().iter().map(|e| o.status_of(e)).collect();
    assert_eq!(
        status,
        [
            McpStatus::Forwarded,
            McpStatus::Disabled,
            McpStatus::Forwarded
        ]
    );
    assert_eq!(o.rows().len(), 5, "3 entries, Add…, Import…");
    assert_eq!(o.entries()[0].secrets().unwrap(), "env: TOKEN=***");

    let other = McpConnection {
        remote: Some(("dev@other".into(), "else".into())),
        machine: None,
    };
    let o = open(&fake, other);
    assert_eq!(o.status_of(&o.entries()[2]), McpStatus::NotInScope);
    let o = open(&fake, McpConnection::default());
    assert_eq!(o.status_of(&o.entries()[0]), McpStatus::NotRemote);
}

#[test]
fn toggle_remove_and_actions_run_the_local_cli_then_reread() {
    let fake = Fake::new(LIST);
    let mut o = open(&fake, remote());
    key(&mut o, KeyCode::Char(' ')); // gh: enabled -> disable
    select(&mut o, "docs");
    key(&mut o, KeyCode::Char('e')); // docs: disabled -> enable
    select(&mut o, "gh");
    key(&mut o, KeyCode::Char('d'));
    assert_eq!(o.view, McpView::ConfirmRemove { name: "gh".into() });
    key(&mut o, KeyCode::Esc);
    key(&mut o, KeyCode::Delete);
    key(&mut o, KeyCode::Enter);
    // ↵ on a row opens its actions; the 4th is Test.
    key(&mut o, KeyCode::Enter);
    assert!(matches!(o.view, McpView::Actions { .. }));
    for _ in 0..3 {
        key(&mut o, KeyCode::Down);
    }
    key(&mut o, KeyCode::Enter);
    assert_eq!(
        fake.calls(),
        [
            "list",
            "disable gh",
            "list",
            "enable docs",
            "list",
            "rm gh",
            "list",
            "test gh"
        ]
    );
    assert!(matches!(&o.message, Some(Ok(m)) if m.contains("3 tool(s) from fake")));
}

#[test]
fn a_failed_test_marks_the_server_error() {
    let fake = Fake::new(LIST);
    let mut o = open(&fake, remote());
    select(&mut o, "bad");
    key(&mut o, KeyCode::Char('r'));
    let bad = o.entry("bad").unwrap().clone();
    assert_eq!(
        o.status_of(&bad),
        McpStatus::Error("testing local MCP server bad".into())
    );
    assert!(matches!(&o.message, Some(Err(e)) if e == "testing local MCP server bad"));
}

#[test]
fn add_form_builds_stdio_and_http_commands() {
    let fake = Fake::new("[]");
    let mut o = open(&fake, remote());
    assert_eq!(o.rows(), [McpRow::Add, McpRow::Import]);
    key(&mut o, KeyCode::Char('a'));
    o.insert_text("gh");
    key(&mut o, KeyCode::Tab);
    o.insert_text("npx -y 'my server'");
    key(&mut o, KeyCode::Tab);
    o.insert_text("TOKEN=s3cret");
    let McpView::Add { pairs, .. } = &o.view else {
        panic!("add view")
    };
    assert_eq!(pairs.len(), 2, "a new empty row follows a filled one");
    key(&mut o, KeyCode::Enter);
    key(&mut o, KeyCode::Char('a'));
    key(&mut o, KeyCode::Enter);
    assert!(matches!(&o.message, Some(Err(e)) if e.contains("name")));
    o.insert_text("docs");
    key(&mut o, KeyCode::Tab);
    o.insert_text("https://x/mcp");
    key(&mut o, KeyCode::Tab);
    o.insert_text("Authorization=Bearer t");
    key(&mut o, KeyCode::Enter);
    assert_eq!(
        fake.calls(),
        [
            "list",
            "add gh --env TOKEN=s3cret -- npx -y my server",
            "list",
            "add docs --url https://x/mcp --header Authorization=Bearer t",
            "list"
        ]
    );
}

#[test]
fn import_checks_rows_and_removes_the_unchecked_ones() {
    let fake = Fake::new("[]");
    let mut o = open(&fake, remote());
    key(&mut o, KeyCode::Char('i'));
    let McpView::Import { rows, .. } = &o.view else {
        panic!("import view: {:?}", o.view)
    };
    assert_eq!(rows.len(), 3);
    assert!(rows[0].checked && rows[1].checked && !rows[2].checked);
    assert_eq!(rows[0].name, Ok("git-hub".into()));
    key(&mut o, KeyCode::Down);
    key(&mut o, KeyCode::Char(' ')); // uncheck web
    key(&mut o, KeyCode::Down);
    key(&mut o, KeyCode::Char(' ')); // a skipped row cannot be checked
    key(&mut o, KeyCode::Enter);
    assert_eq!(
        fake.calls(),
        ["list", "import", "import --yes", "rm web", "list"]
    );
    assert!(matches!(&o.message, Some(Ok(m)) if m.contains("imported 1")));
}

#[test]
fn scope_offers_this_machine_and_session() {
    let fake = Fake::new(LIST);
    let mut o = open(&fake, remote());
    key(&mut o, KeyCode::Char('s'));
    let McpView::Scope {
        choices, selected, ..
    } = &o.view
    else {
        panic!("scope view")
    };
    assert_eq!(
        choices,
        &[
            ScopeChoice::All,
            ScopeChoice::Machine("box".into()),
            ScopeChoice::Session("proj".into())
        ]
    );
    assert_eq!(*selected, 0, "gh is scoped to all");
    key(&mut o, KeyCode::Down);
    key(&mut o, KeyCode::Down);
    key(&mut o, KeyCode::Enter);
    select(&mut o, "docs");
    key(&mut o, KeyCode::Char('s'));
    let McpView::Scope { selected, .. } = &o.view else {
        panic!("scope view")
    };
    assert_eq!(*selected, 2, "docs is scoped to this session");
    key(&mut o, KeyCode::Up);
    key(&mut o, KeyCode::Up);
    key(&mut o, KeyCode::Enter);
    assert_eq!(
        fake.calls(),
        [
            "list",
            "scope gh --session proj",
            "list",
            "scope docs --all",
            "list"
        ]
    );
    // A local client can only scope to everything.
    let mut o = open(&fake, McpConnection::default());
    key(&mut o, KeyCode::Char('s'));
    assert!(matches!(&o.view, McpView::Scope { choices, .. } if choices == &[ScopeChoice::All]));
}

#[test]
fn tools_lists_from_test_and_saves_the_checked_ones() {
    let fake = Fake::new(LIST);
    let mut o = open(&fake, remote());
    select(&mut o, "docs");
    key(&mut o, KeyCode::Char('t'));
    let McpView::Tools { tools, .. } = &o.view else {
        panic!("tools view: {:?}", o.view)
    };
    assert_eq!(
        tools,
        &[
            ("echo".to_owned(), true),
            ("env".to_owned(), false),
            ("rm".to_owned(), false)
        ],
        "checked from the allowlist"
    );
    key(&mut o, KeyCode::Down);
    key(&mut o, KeyCode::Char(' '));
    key(&mut o, KeyCode::Enter);
    select(&mut o, "gh");
    key(&mut o, KeyCode::Char('t'));
    key(&mut o, KeyCode::Char('a')); // all -> none
    key(&mut o, KeyCode::Enter);
    assert!(matches!(&o.message, Some(Err(e)) if e.contains("at least one")));
    key(&mut o, KeyCode::Char('a')); // none -> all
    key(&mut o, KeyCode::Enter);
    assert_eq!(
        fake.calls(),
        [
            "list",
            "test docs",
            "tools docs --allow echo,env",
            "list",
            "test gh",
            "tools gh --all",
            "list"
        ]
    );
}

#[test]
fn split_words_and_masking() {
    assert_eq!(
        split_words(r#"npx -y "a b" 'c "d"' e\ f"#).unwrap(),
        ["npx", "-y", "a b", r#"c "d""#, "e f"]
    );
    assert_eq!(split_words(" '' x").unwrap(), ["", "x"]);
    assert!(split_words("'open").is_err());
    assert_eq!(mask_pair("TOKEN=abc"), "TOKEN=•••");
    assert_eq!(mask_pair("TOKEN"), "TOKEN");
    assert!(add_args("x", "cmd", &["=v".into()]).is_err());
    assert!(add_args("x", "  ", &[]).is_err());
    let err = add_args("x", "cmd", &["novalue".into()]).unwrap_err();
    assert!(err.contains("novalue"));
}

#[test]
fn the_menus_open_the_dialog() {
    let items = super::super::super::global_menu::global_menu_items(
        &crate::client::shell::tests::snapshot(),
    );
    assert!(items.iter().any(|(label, action)| *label == "MCP servers…"
        && *action == super::super::super::global_menu::ClientGlobalMenuAction::LocalMcp));
}

fn screen(state: &mut ClientShellState) -> String {
    let frame = state.compose(120, 40).expect("frame");
    frame
        .cells
        .chunks(frame.width as usize)
        .map(|row| row.iter().map(|c| c.symbol.as_str()).collect::<String>())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn the_dialog_renders_status_and_masks_values() {
    let fake = Fake::new(LIST);
    let mut state = ClientShellState::new(ClientShellConfig::from_config(
        &crate::config::Config::default(),
    ));
    state.set_snapshot(Box::new(crate::client::shell::tests::snapshot()));
    state.set_pane_surface(crate::client::shell::tests::surface());
    state.overlay = Some(ClientShellOverlay::LocalMcp(Box::new(open(
        &fake,
        remote(),
    ))));
    let text = screen(&mut state);
    assert!(text.contains("MCP servers on this machine"), "{text}");
    assert!(text.contains("attached to proj on box (dev@box)"), "{text}");
    assert!(
        text.contains("forwarded") && text.contains("disabled"),
        "{text}"
    );
    assert!(text.contains("env: TOKEN=***"), "{text}");
    assert!(text.contains("Import from Claude Code…"), "{text}");

    let mut outcome = ClientShellInput::default();
    state.route_overlay_key(
        &TerminalKey::new(KeyCode::Char('a'), KeyModifiers::NONE),
        &mut outcome,
    );
    assert!(state.insert_overlay_text("gh"));
    for text in ["\t", "npx srv", "\t", "TOKEN=s3cret"] {
        if text == "\t" {
            state.route_overlay_key(
                &TerminalKey::new(KeyCode::Tab, KeyModifiers::NONE),
                &mut outcome,
            );
        } else {
            state.insert_overlay_text(text);
        }
    }
    let text = screen(&mut state);
    assert!(text.contains("Add MCP server"), "{text}");
    assert!(text.contains("TOKEN=••••••"), "{text}");
    assert!(!text.contains("s3cret"), "{text}");
    state.route_overlay_key(
        &TerminalKey::new(KeyCode::Esc, KeyModifiers::NONE),
        &mut outcome,
    );
    state.route_overlay_key(
        &TerminalKey::new(KeyCode::Esc, KeyModifiers::NONE),
        &mut outcome,
    );
    assert!(state.overlay.is_none(), "esc goes back, then closes");
}

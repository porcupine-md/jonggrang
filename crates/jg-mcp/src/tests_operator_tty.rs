//! Operator interactive terminal: pane_open_shell, pane_write, pane_resize
//! and the owned-pane confirm rule. candi is an in-memory fake (never the
//! user's `default` session); ownership rows go to a temp file.
use crate::operator::*;
use crate::operator_confirm::{Ask, Verdict};
use crate::ToolOut;
use serde_json::{json, Map, Value};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

const SESSION: &str = "scratch-op-tty";

fn cfg(mode: Mode, projects: Vec<PathBuf>, device: Option<&str>) -> OperatorConfig {
    OperatorConfig {
        mode,
        session: SESSION.into(),
        projects,
        sessions: vec![],
        candi_call: false,
        log_file: None,
        device: device.map(str::to_string),
        webhook: None,
        confirm_timeout: std::time::Duration::from_secs(120),
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn project(d: &Path) -> PathBuf {
    let root = d.join("alpha");
    std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let root = std::fs::canonicalize(root).unwrap();
    jg_core::SqliteLedger::open(&root).unwrap();
    std::fs::write(
        root.join(".jonggrang/runtime.json"),
        json!({"session": SESSION, "workspace": "w1", "board_pane": "w1:pB"}).to_string(),
    )
    .unwrap();
    root
}

/// One workspace: an agents tab (agent p1, board pB) and the user's shell
/// tab (p2). tab.create adds a shell pane p<N> with terminal t<N>.
struct Fake {
    panes: RefCell<Vec<Value>>,
    calls: RefCell<Vec<(String, Value)>>,
}

impl Fake {
    fn new() -> Fake {
        Fake {
            panes: RefCell::new(vec![
                json!({"pane_id": "w1:p1", "terminal_id": "t1", "workspace_id": "w1", "tab_id": "w1:t1", "agent": "claude", "agent_status": "idle"}),
                json!({"pane_id": "w1:pB", "terminal_id": "tB", "workspace_id": "w1", "tab_id": "w1:t1", "agent_status": "unknown"}),
                json!({"pane_id": "w1:p2", "terminal_id": "t2", "workspace_id": "w1", "tab_id": "w1:t2", "agent_status": "unknown"}),
            ]),
            calls: RefCell::new(vec![]),
        }
    }

    fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        match method {
            "workspace.list" => {
                Ok(json!({"workspaces": [{"workspace_id": "w1", "label": "alpha"}]}))
            }
            "tab.list" => Ok(json!({"tabs": [
                {"tab_id": "w1:t1", "workspace_id": "w1", "label": "agents"},
                {"tab_id": "w1:t2", "workspace_id": "w1", "label": "mine"}]})),
            "pane.list" => Ok(json!({"panes": self.panes.borrow().clone()})),
            "tab.create" | "pane.split" => {
                let n = self.panes.borrow().len() + 1;
                let tab = if method == "tab.create" {
                    format!("w1:t{n}")
                } else {
                    "w1:t2".into()
                };
                let pane = json!({"pane_id": format!("w1:p{n}"), "terminal_id": format!("t{n}"),
                                  "workspace_id": "w1", "tab_id": tab, "agent_status": "unknown"});
                self.panes.borrow_mut().push(pane.clone());
                self.calls.borrow_mut().push((method.into(), params));
                Ok(if method == "tab.create" {
                    json!({"type": "tab_created", "tab": {"tab_id": tab}, "root_pane": pane})
                } else {
                    json!({"type": "pane_info", "pane": pane})
                })
            }
            "pane.rename" => {
                let id = params["pane_id"].clone();
                for p in self.panes.borrow_mut().iter_mut() {
                    if p["pane_id"] == id {
                        p["label"] = params["label"].clone();
                    }
                }
                self.calls.borrow_mut().push((method.into(), params));
                Ok(json!({"type": "pane_info"}))
            }
            "pane.close" => {
                let id = params["pane_id"].clone();
                self.panes.borrow_mut().retain(|p| p["pane_id"] != id);
                self.calls.borrow_mut().push((method.into(), params));
                Ok(json!({"type": "ok"}))
            }
            _ => {
                self.calls.borrow_mut().push((method.into(), params));
                Ok(json!({"type": "ok"}))
            }
        }
    }

    fn last(&self, method: &str) -> Option<Value> {
        self.calls
            .borrow()
            .iter()
            .rev()
            .find(|(m, _)| m == method)
            .map(|(_, p)| p.clone())
    }
}

struct Cli(PathBuf);

impl Cli {
    fn run(&self, argv: &[String]) -> ToolOut {
        if argv == ["projects", "--json"] {
            return Ok(
                json!({"projects": [{"name": "alpha", "path": self.0.display().to_string(),
                                            "running": true, "session": SESSION}]})
                .to_string(),
            );
        }
        Ok("(ok)".into())
    }
}

/// Runs `f` with a control-mode operator whose confirms answer `Nobody`
/// (counted in `asks`).
fn with_op(device: Option<&str>, f: impl FnOnce(&Operator, &Fake, &RefCell<u32>, &Path)) {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    crate::operator_tty::set_owned_file(Some(d.path().join("owned.json")));
    let fake = Fake::new();
    let cli = Cli(root.clone());
    let asks = RefCell::new(0u32);
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let nobody = |_: &Ask| {
        *asks.borrow_mut() += 1;
        Verdict::Nobody
    };
    let op = Operator::new(cfg(Mode::Control, vec![root.clone()], device), &r)
        .with_candi(&c)
        .with_confirmer(&nobody);
    f(&op, &fake, &asks, &root);
    crate::operator_tty::set_owned_file(None);
}

fn open(op: &Operator) -> String {
    let out = op
        .call("pane_open_shell", &args(json!({"cwd": "sub"})))
        .unwrap();
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["owned"], true, "{out}");
    v["pane"].as_str().unwrap().to_string()
}

#[test]
fn operator_tty_open_shell_owns_the_pane_write_resize_close_need_no_confirm() {
    with_op(None, |op, fake, asks, root| {
        let pane = open(op);
        assert_eq!(pane, "w1:p4");
        let create = fake.last("tab.create").unwrap();
        assert_eq!(create["cwd"], root.join("sub").display().to_string());
        assert_eq!(create["focus"], false);

        // Raw bytes, exactly: `echo hi\r` plus a non-UTF-8 byte.
        let raw = b"echo hi\r\xff";
        let b64 = crate::operator_pane_stream::b64_encode(raw);
        op.call("pane_write", &args(json!({"pane": pane, "data": b64})))
            .unwrap();
        let w = fake.last("pane.write").unwrap();
        assert_eq!(
            crate::operator_pane_stream::b64_decode(w["data_b64"].as_str().unwrap()).unwrap(),
            raw
        );
        op.call(
            "pane_write",
            &args(json!({"pane": pane, "data": "ls\r", "encoding": "utf8"})),
        )
        .unwrap();
        op.call("pane_send", &args(json!({"pane": pane, "text": "pwd"})))
            .unwrap();
        op.call(
            "pane_keys",
            &args(json!({"pane": pane, "keys": ["ctrl+c"]})),
        )
        .unwrap();
        let out = op
            .call(
                "pane_resize",
                &args(json!({"pane": pane, "cols": 120, "rows": 40})),
            )
            .unwrap();
        assert!(out.contains("\"cols\": 120"), "{out}");
        assert_eq!(
            fake.last("pane.set_size").unwrap(),
            json!({"pane_id": "w1:p4", "cols": 120, "rows": 40})
        );
        op.call("pane_close", &args(json!({"pane": pane}))).unwrap();
        assert_eq!(*asks.borrow(), 0, "an owned pane needs no confirm");
    });
}

#[test]
fn operator_tty_pane_write_passes_whitespace_byte_exact() {
    with_op(None, |op, fake, asks, _| {
        let pane = open(op);
        let sent = |data: &str, enc: &str| -> Vec<u8> {
            op.call(
                "pane_write",
                &args(json!({"pane": pane, "data": data, "encoding": enc})),
            )
            .unwrap_or_else(|e| panic!("{data:?} ({enc}): {e}"));
            let w = fake.last("pane.write").unwrap();
            crate::operator_pane_stream::b64_decode(w["data_b64"].as_str().unwrap()).unwrap()
        };
        // A lone Enter, a space, a tab and ESC go through untouched.
        for raw in ["\r", " ", "\t", "\u{1b}", " \r\n "] {
            assert_eq!(sent(raw, "utf8"), raw.as_bytes(), "{raw:?}");
        }
        assert_eq!(sent("DQ==", "base64"), b"\r");
        assert_eq!(sent("IA==", "base64"), b" ");
        // Only a missing or empty `data` is refused.
        for a in [
            json!({"pane": pane, "data": "", "encoding": "utf8"}),
            json!({"pane": pane, "data": ""}),
            json!({"pane": pane, "encoding": "utf8"}),
        ] {
            let e = op.call("pane_write", &args(a.clone())).unwrap_err();
            assert!(e.contains("missing required argument `data`"), "{a}: {e}");
        }
        // pane_send types its text as given too: a lone space, no Enter.
        op.call(
            "pane_send",
            &args(json!({"pane": pane, "text": " ", "enter": false})),
        )
        .unwrap();
        assert_eq!(fake.last("pane.send_text").unwrap()["text"], " ");
        assert_eq!(*asks.borrow(), 0);
    });
}

#[test]
fn operator_tty_user_shell_pane_still_needs_confirm_and_refuses_resize() {
    with_op(None, |op, fake, asks, _| {
        let b64 = crate::operator_pane_stream::b64_encode(b"echo hi\r");
        let e = op
            .call("pane_write", &args(json!({"pane": "w1:p2", "data": b64})))
            .unwrap_err();
        assert!(e.contains("nobody attached to confirm"), "{e}");
        assert_eq!(error_code(&e), "confirm_nobody");
        assert_eq!(*asks.borrow(), 1);
        assert!(fake.last("pane.write").is_none());
        let e = op
            .call("pane_send", &args(json!({"pane": "w1:p2", "text": "x"})))
            .unwrap_err();
        assert_eq!(error_code(&e), "confirm_nobody");

        let e = op
            .call(
                "pane_resize",
                &args(json!({"pane": "w1:p2", "cols": 80, "rows": 24})),
            )
            .unwrap_err();
        assert!(
            e.starts_with("refused: pane shared with the local UI"),
            "{e}"
        );
        assert_eq!(error_code(&e), "refused");
        let e = op
            .call(
                "pane_resize",
                &args(json!({"pane": "w1:p1", "cols": 80, "rows": 24})),
            )
            .unwrap_err();
        assert!(e.starts_with("refused: pane shared"), "{e}");
        assert!(fake.last("pane.set_size").is_none());
    });
}

#[test]
fn operator_tty_agent_pane_write_needs_no_confirm() {
    with_op(None, |op, fake, asks, _| {
        op.call(
            "pane_write",
            &args(json!({"pane": "w1:p1", "data": "y", "encoding": "utf8"})),
        )
        .unwrap();
        assert!(fake.last("pane.write").is_some());
        assert_eq!(*asks.borrow(), 0);
        // The board is not an agent's pane: it needs the confirm.
        let e = op
            .call(
                "pane_write",
                &args(json!({"pane": "w1:pB", "data": "eQ=="})),
            )
            .unwrap_err();
        assert_eq!(error_code(&e), "confirm_nobody");
    });
}

#[test]
fn operator_tty_open_shell_with_a_name_titles_the_pane_in_pane_list() {
    with_op(None, |op, fake, _, _| {
        let out = op
            .call(
                "pane_open_shell",
                &args(json!({"name": "  dev server  ", "command": "npm run dev"})),
            )
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], "dev server", "{out}");
        let pane = v["pane"].as_str().unwrap();
        // The new tab is labelled with the name, and the pane renamed.
        assert_eq!(fake.last("tab.create").unwrap()["label"], "dev server");
        assert_eq!(
            fake.last("pane.rename").unwrap(),
            json!({"pane_id": pane, "label": "dev server"})
        );
        let list: Value =
            serde_json::from_str(&op.call("pane_list", &args(json!({}))).unwrap()).unwrap();
        let row = list["panes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == pane)
            .unwrap()
            .clone();
        assert_eq!(row["name"], "dev server", "{row}");
        assert_eq!(row["title"], "dev server", "{row}");
        // Without a name: no rename, the tab is labelled shell, name null.
        let out = op.call("pane_open_shell", &args(json!({}))).unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], Value::Null, "{out}");
        assert_eq!(fake.last("tab.create").unwrap()["label"], "shell");
        let renames = fake
            .calls
            .borrow()
            .iter()
            .filter(|(m, _)| m == "pane.rename")
            .count();
        assert_eq!(renames, 1);
        // Split into a tab, named.
        let out = op
            .call(
                "pane_open_shell",
                &args(json!({"tab": "mine", "name": "logs"})),
            )
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(
            fake.last("pane.rename").unwrap(),
            json!({"pane_id": v["pane"], "label": "logs"})
        );
        let e = op
            .call("pane_open_shell", &args(json!({"name": "a\nb"})))
            .unwrap_err();
        assert_eq!(error_code(&e), "bad_argument", "{e}");
    });
}

#[test]
fn operator_tty_open_shell_without_a_workspace_is_not_running() {
    with_op(None, |op, _, _, root| {
        // The project's session runs, but has no workspace for it.
        std::fs::write(
            root.join(".jonggrang/runtime.json"),
            json!({"session": SESSION}).to_string(),
        )
        .unwrap();
        let e = op.call("pane_open_shell", &args(json!({}))).unwrap_err();
        assert!(e.contains("has no workspace in its candi session"), "{e}");
        assert_eq!(error_code(&e), "not_running", "{e}");
        assert_eq!(host_code(&e), "not_running", "{e}");
    });
}

#[test]
fn operator_tty_refusals() {
    with_op(None, |op, _, _, _| {
        let bad = |a: Value, want: &str| {
            let e = op
                .call(a["tool"].as_str().unwrap(), &args(a["args"].clone()))
                .unwrap_err();
            assert!(e.contains(want), "{a}: {e}");
        };
        bad(
            json!({"tool": "pane_open_shell", "args": {"cwd": "/"}}),
            "refused: cwd / is outside",
        );
        bad(
            json!({"tool": "pane_open_shell", "args": {"cwd": "nope"}}),
            "does not exist",
        );
        bad(
            json!({"tool": "pane_write", "args": {"pane": "w1:p1", "data": "!!"}}),
            "not valid base64",
        );
        bad(
            json!({"tool": "pane_write", "args": {"pane": "w1:p1", "data": "x", "encoding": "hex"}}),
            "encoding must be",
        );
        let big = "a".repeat(crate::operator_tty::WRITE_MAX + 1);
        bad(
            json!({"tool": "pane_write", "args": {"pane": "w1:p1", "data": big, "encoding": "utf8"}}),
            "at most 65536",
        );
        bad(
            json!({"tool": "pane_write", "args": {"pane": "w1:p9", "data": "eA=="}}),
            "no pane w1:p9",
        );
        bad(
            json!({"tool": "pane_resize", "args": {"pane": "w1:p2", "cols": 1, "rows": 24}}),
            "cols must be",
        );
        bad(
            json!({"tool": "pane_resize", "args": {"pane": "w1:p2", "cols": 80}}),
            "missing required argument `rows`",
        );
    });
}

#[test]
fn operator_tty_ownership_is_per_connection_and_kept_by_the_device() {
    let d = tempfile::tempdir().unwrap();
    let root = project(d.path());
    crate::operator_tty::set_owned_file(Some(d.path().join("owned.json")));
    let fake = Fake::new();
    let cli = Cli(root.clone());
    let (c, r) = (
        |m: &str, p: Value| fake.call(m, p),
        |a: &[String]| cli.run(a),
    );
    let nobody = |_: &Ask| Verdict::Nobody;
    let mk = |dev: Option<&str>| {
        Operator::new(cfg(Mode::Control, vec![root.clone()], dev), &r)
            .with_candi(&c)
            .with_confirmer(&nobody)
    };
    let resize = |op: &Operator, pane: &str| {
        op.call(
            "pane_resize",
            &args(json!({"pane": pane, "cols": 90, "rows": 30})),
        )
    };
    // A device: a new connection of the same device keeps ownership.
    let pane = open(&mk(Some("phone (ab12)")));
    assert!(resize(&mk(Some("phone (ab12)")), &pane).is_ok());
    assert!(resize(&mk(Some("tablet (cd34)")), &pane).is_err());
    // A local connection: only that connection.
    let local = mk(None);
    let lp = open(&local);
    assert!(resize(&local, &lp).is_ok());
    assert!(resize(&mk(None), &lp).is_err());
    // A reused pane id with another terminal is not owned.
    fake.panes.borrow_mut().iter_mut().for_each(|p| {
        if p["pane_id"] == lp.as_str() {
            p["terminal_id"] = json!("t-new");
        }
    });
    assert!(resize(&local, &lp).is_err());
    crate::operator_tty::set_owned_file(None);
}

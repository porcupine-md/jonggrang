//! The operator's interactive terminal (docs/operator-mcp.md, "Interactive
//! terminal"): `pane_open_shell` opens a shell pane the operator connection
//! OWNS, `pane_write` passes raw bytes to a pane's pty and `pane_resize`
//! sizes an owned pane.
//!
//! Ownership is recorded per candi session in
//! `<session dir>/operator-confirm/owned-panes.json`: `{pane, terminal,
//! owner}` rows. The owner is the tunnel device (`device:<name (id)>`, so a
//! reconnect of the same paired device keeps it) or, for a local
//! connection, the connection (`conn:<tag>`, until it ends). The candi
//! terminal id guards against a reused pane id. On an owned pane, input
//! and resize need no confirm; panes the local user owns keep the confirm
//! rule of [`crate::operator_candi::candi_confirm`].
use crate::operator::Operator;
use crate::operator_candi::{pane_in_scope, project_session, PaneKind, Space};
use crate::operator_tools::{projects_in_scope, resolve};
use crate::{opt_str, pretty, tool, ToolOut};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

/// Most bytes one `pane_write` passes (decoded).
pub const WRITE_MAX: usize = 64 * 1024;

/// The refusal of a resize on a pane the operator does not own.
pub const RESIZE_SHARED: &str = "refused: pane shared with the local UI (pane_resize sizes only a pane this connection opened with pane_open_shell)";

thread_local! {
    static OWNED_OVERRIDE: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Tests: keep every session's ownership rows in `path`.
#[cfg(test)]
pub(crate) fn set_owned_file(path: Option<PathBuf>) {
    OWNED_OVERRIDE.with(|o| o.replace(path));
}

fn owned_file(session: &str) -> Option<PathBuf> {
    if let Some(p) = OWNED_OVERRIDE.with(|o| o.borrow().clone()) {
        return Some(p);
    }
    crate::operator_confirm::session_dir(session).map(|d| d.join("owned-panes.json"))
}

/// Who this connection is, as an owner.
pub(crate) fn owner(op: &Operator) -> String {
    match &op.cfg.device {
        Some(d) => format!("device:{d}"),
        None => format!("conn:{}", op.conn_tag()),
    }
}

fn load(path: &Path) -> Vec<Value> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

fn save(path: &Path, rows: &[Value]) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot record pane ownership: {e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(rows).unwrap_or_default())
        .and_then(|_| std::fs::rename(&tmp, path))
        .map_err(|e| format!("cannot record pane ownership: {e}"))
}

fn s<'v>(v: &'v Value, key: &str) -> &'v str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Is candi pane `pane` (in `session`) owned by this connection?
pub(crate) fn owns(op: &Operator, session: &str, pane: &Value) -> bool {
    let Some(path) = owned_file(session) else {
        return false;
    };
    let me = owner(op);
    let (id, term) = (s(pane, "pane_id"), s(pane, "terminal_id"));
    load(&path).iter().any(|r| {
        s(r, "session") == session
            && s(r, "pane") == id
            && s(r, "terminal") == term
            && s(r, "owner") == me
    })
}

fn record(op: &Operator, session: &str, pane: &Value) -> Result<(), String> {
    let path = owned_file(session).ok_or("cannot record pane ownership: no session dir")?;
    let mut rows = load(&path);
    let id = s(pane, "pane_id");
    rows.retain(|r| !(s(r, "session") == session && s(r, "pane") == id));
    rows.push(json!({"session": session, "pane": id,
                     "terminal": s(pane, "terminal_id"), "owner": owner(op)}));
    save(&path, &rows)
}

/// Forget pane `id` of `session` (closed).
pub(crate) fn forget(session: &str, id: &str) {
    if let Some(path) = owned_file(session) {
        let mut rows = load(&path);
        let n = rows.len();
        rows.retain(|r| !(s(r, "session") == session && s(r, "pane") == id));
        if rows.len() != n {
            let _ = save(&path, &rows);
        }
    }
}

fn prop(d: &str) -> Value {
    json!({"type": "string", "description": d})
}

pub(crate) fn defs() -> Vec<crate::operator::ToolSpec> {
    let pane = prop("Pane id (see pane_list): bare or qualified `<session>/<pane>`.");
    let session = prop("candi session of the pane. Default: the operator's own.");
    let project = prop("Project name or root path: the pane is in the candi session that runs it. Not with session.");
    let spec = |name, def| crate::operator::ToolSpec {
        name,
        read_only: false,
        def,
    };
    vec![
        spec("pane_open_shell", tool(
            "pane_open_shell",
            "Open a plain shell pane in a project's candi workspace (a new tab, or split into `tab`), for an interactive terminal: stream it with pane/subscribe, type with pane_write, size it with pane_resize. The pane is owned by this connection (by the tunnel device across reconnects): writes, keys, resize and close on it need no confirm.",
            json!({"project": prop("Project name or root path (in scope). Optional when only one project is in scope."),
                   "cwd": prop("Working directory: relative to the project root, or absolute inside a project in scope. Default: the project root."),
                   "command": prop("A command typed into the new shell, then Enter."),
                   "name": prop(crate::operator_candi::PANE_NAME),
                   "tab": prop("Split this tab's first pane (id or label) instead of opening a new tab.")}),
            &[])),
        spec("pane_write", tool(
            "pane_write",
            "Write raw bytes to a pane's pty, passed through exactly (keys as a terminal sends them: `\\r` is Enter, `\\u0003` is ctrl+c, escape sequences as is). At most 64 KiB per call. Same confirm rule as pane_send: none on an agent's pane or a pane this connection owns (pane_open_shell); a shell pane of the local user needs the user's confirm.",
            json!({"pane": pane, "session": session, "project": project,
                   "data": prop("The bytes: base64 (default) or UTF-8 text."),
                   "encoding": {"type": "string", "enum": ["base64", "utf8"], "description": "How data is encoded. Default base64."}}),
            &["pane", "data"])),
        spec("pane_resize", tool(
            "pane_resize",
            "Set the terminal size of a pane this connection owns (pane_open_shell): the pty and the screen become cols x rows, and candi's layout no longer sizes it. Refused on any other pane (it is shared with the local UI).",
            json!({"pane": pane, "session": session, "project": project,
                   "cols": {"type": "integer", "description": "Columns, 2 to 1000."},
                   "rows": {"type": "integer", "description": "Rows, 2 to 1000."}}),
            &["pane", "cols", "rows"])),
    ]
}

pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "pane_open_shell" => open_shell(op, args),
        "pane_write" => write(op, args),
        "pane_resize" => resize(op, args),
        _ => return None,
    })
}

/// The shell's working directory: inside a project in scope.
fn shell_cwd(op: &Operator, root: &Path, want: Option<String>) -> Result<PathBuf, String> {
    let Some(want) = want.filter(|w| !w.trim().is_empty()) else {
        return Ok(root.to_path_buf());
    };
    let p = root.join(want.trim());
    let c = std::fs::canonicalize(&p).map_err(|_| format!("cwd {} does not exist", p.display()))?;
    if !c.is_dir() {
        return Err(format!("cwd {} is not a directory", c.display()));
    }
    let mut roots: Vec<PathBuf> = vec![root.to_path_buf()];
    if op.cfg.projects.is_empty() {
        roots.extend(
            projects_in_scope(op)
                .unwrap_or_default()
                .iter()
                .filter_map(|p| p.get("path").and_then(Value::as_str))
                .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| PathBuf::from(p))),
        );
    } else {
        roots.extend(op.cfg.projects.iter().cloned());
    }
    if roots.iter().any(|r| c.starts_with(r)) {
        Ok(c)
    } else {
        Err(format!(
            "refused: cwd {} is outside the projects in scope",
            c.display()
        ))
    }
}

fn open_shell(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let session = project_session(op, &root.display().to_string())?;
    let cwd = shell_cwd(op, &root, opt_str(args, "cwd")?)?;
    let sp = Space::load_in(op, &session)?;
    let ws = sp
        .project_of
        .iter()
        .find(|(_, r)| **r == root)
        .map(|(w, _)| w.clone())
        .ok_or_else(|| {
            format!(
                "not running: project {} has no workspace in its candi session {session} (bring its team up with team_up or `jonggrang up`)",
                root.display()
            )
        })?;
    let name = crate::operator_candi::pane_name_arg(args)?;
    op.touched.replace(Some(root.clone()));
    let cwd_s = cwd.display().to_string();
    let created = match opt_str(args, "tab")?.filter(|t| !t.trim().is_empty()) {
        None => sp.call(
            op,
            "tab.create",
            json!({"workspace_id": ws, "cwd": cwd_s, "label": name.as_deref().unwrap_or("shell"), "focus": false}),
        )?,
        Some(t) => {
            let tab = sp.tab(op, t.trim())?;
            if s(&tab, "workspace_id") != ws {
                return Err(format!(
                    "tab {t} is not in project {}'s workspace",
                    root.display()
                ));
            }
            let first = sp
                .panes(op)?
                .into_iter()
                .find(|p| s(p, "tab_id") == s(&tab, "tab_id"))
                .ok_or_else(|| format!("tab {t} has no pane to split"))?;
            sp.call(
                op,
                "pane.split",
                json!({"target_pane_id": s(&first, "pane_id"), "workspace_id": ws,
                       "direction": "right", "focus": false, "cwd": cwd_s}),
            )?
        }
    };
    let mut created = created;
    let id = crate::operator_candi::new_pane_id(&created)
        .ok_or_else(|| format!("candi did not name the new pane: {created}"))?;
    if let Some(n) = &name {
        crate::operator_candi::name_new_pane(op, &sp, &mut created, n)?;
    }
    let pane = sp.pane(op, &id).unwrap_or_else(|_| {
        created
            .get("root_pane")
            .or_else(|| created.get("pane"))
            .cloned()
            .unwrap_or_else(|| json!({"pane_id": id}))
    });
    record(op, &session, &pane)?;
    if let Some(cmd) = opt_str(args, "command")?.filter(|c| !c.trim().is_empty()) {
        sp.call(
            op,
            "pane.send_input",
            json!({"pane_id": id, "text": cmd, "keys": ["Enter"]}),
        )?;
    }
    Ok(pretty(&json!({
        "pane": sp.client_id(&id),
        "qualified_id": format!("{session}/{id}"),
        "session": session,
        "workspace": ws,
        "tab": s(&pane, "tab_id"),
        "cwd": cwd_s,
        "name": name,
        "owned": true,
    })))
}

fn write(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let data = crate::req_raw_str(args, "data")?;
    let enc = opt_str(args, "encoding")?.unwrap_or_else(|| "base64".into());
    let bytes = match enc.as_str() {
        "base64" => crate::operator_pane_stream::b64_decode(data.trim())
            .ok_or("data is not valid base64 (or pass encoding: utf8)")?,
        "utf8" => data.into_bytes(),
        _ => return Err("encoding must be base64 or utf8".into()),
    };
    if bytes.len() > WRITE_MAX {
        return Err(format!(
            "data is {} bytes: pane_write takes at most {WRITE_MAX} per call",
            bytes.len()
        ));
    }
    let (sp, id, p) = pane_in_scope(op, args)?;
    sp.touch(op, s(&p, "workspace_id"));
    confirm_input(op, "pane_write", &sp, &p)?;
    crate::operator_candi::done_out(sp.call(
        op,
        "pane.write",
        json!({"pane_id": id, "data_b64": crate::operator_pane_stream::b64_encode(&bytes)}),
    )?)
}

/// The confirm rule of input (pane_send, pane_keys, pane_write) and close:
/// none on an agent's pane or an owned one, else the candi rule.
pub(crate) fn confirm_input(
    op: &Operator,
    tool: &str,
    sp: &Space,
    p: &Value,
) -> Result<(), String> {
    let kind = sp.kind(p);
    if kind == PaneKind::Shell && owns(op, &sp.session, p) {
        return Ok(());
    }
    op.confirm(
        tool,
        crate::operator_candi::candi_confirm(tool, crate::operator_candi::Target::Pane(kind)),
    )
}

fn resize(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let dim = |k: &str| -> Result<u64, String> {
        match args.get(k) {
            None | Some(Value::Null) => Err(format!("missing required argument `{k}`")),
            Some(v) => v
                .as_u64()
                .filter(|n| (2..=1000).contains(n))
                .ok_or_else(|| format!("{k} must be a whole number, 2 to 1000")),
        }
    };
    let (cols, rows) = (dim("cols")?, dim("rows")?);
    let (sp, id, p) = pane_in_scope(op, args)?;
    sp.touch(op, s(&p, "workspace_id"));
    if sp.kind(&p) != PaneKind::Shell || !owns(op, &sp.session, &p) {
        return Err(RESIZE_SHARED.into());
    }
    sp.call(
        op,
        "pane.set_size",
        json!({"pane_id": id, "cols": cols, "rows": rows}),
    )?;
    Ok(pretty(
        &json!({"pane": sp.client_id(&id), "cols": cols, "rows": rows}),
    ))
}

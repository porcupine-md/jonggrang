//! `jonggrang hook <event> --agent <kind>`: fast, never panics, fails open.
//!
//! A panic with the real ledger is retried with `NoLedger`/`NoInbox`, so the
//! security policies (sensitive files, secret commands, commit convention)
//! still decide; a panic there too allows the call with a note on stderr.
use jg_proto::HookEvent;
use std::io::{Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

pub fn run(event: &str, kind: &str) -> i32 {
    std::panic::set_hook(Box::new(|_| {}));
    let Some(ev) = HookEvent::parse(event) else {
        eprintln!(
            "jonggrang hook: unknown event {event:?} (pre_tool, post_tool, prompt_submit, stop, session_start)"
        );
        return 0;
    };
    if !jg_hook::harness::KINDS.contains(&kind) {
        eprintln!(
            "jonggrang hook: unknown agent kind {kind:?} ({})",
            jg_hook::harness::KINDS.join(", ")
        );
        return 0;
    }
    let mut raw = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut raw) {
        eprintln!("jonggrang hook: stdin: {e}");
    }

    let full = catch_unwind(AssertUnwindSafe(|| run_full(kind, ev, &raw)));
    let out = match full {
        Ok(o) => o,
        Err(p) => {
            let why = panic_text(&p);
            let fallback = catch_unwind(AssertUnwindSafe(|| run_security_only(kind, ev, &raw)));
            match fallback {
                Ok(mut o) => {
                    o.stderr.push_str(&format!(
                        "jonggrang hook: internal error ({why}); ran security policies only\n"
                    ));
                    o
                }
                Err(_) => jg_hook::HookOutput {
                    stdout: String::new(),
                    stderr: format!("jonggrang hook: internal error ({why}); allowed\n"),
                    exit_code: 0,
                },
            }
        }
    };
    let mut so = std::io::stdout();
    let _ = so.write_all(out.stdout.as_bytes());
    let _ = so.flush();
    if !out.stderr.is_empty() {
        let _ = std::io::stderr().write_all(out.stderr.as_bytes());
    }
    out.exit_code
}

fn panic_text(p: &Box<dyn std::any::Any + Send>) -> String {
    p.downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| p.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic".into())
}

/// Root holding `.jonggrang/state.db`: identity root, else the nearest
/// ancestor of the payload cwd that has one.
fn db_root(id_root: &std::path::Path, raw: &str) -> Option<PathBuf> {
    if crate::project::is_initialised(id_root) {
        return Some(id_root.to_path_buf());
    }
    let cwd = serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| v.get("cwd").and_then(|c| c.as_str()).map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())?;
    crate::project::find_marker(&cwd).filter(|r| crate::project::is_initialised(r))
}

fn run_full(kind: &str, ev: HookEvent, raw: &str) -> jg_hook::HookOutput {
    let mut id = jg_hook::identity_from_env_for_payload(raw);
    if let Some(root) = db_root(&id.root, raw) {
        id.root = root;
        let opened = jg_core::SqliteLedger::open(&id.root)
            .and_then(|l| jg_link::SqliteInbox::open(&id.root).map(|i| (l, i)));
        match opened {
            Ok((ledger, inbox)) => return jg_hook::run(kind, ev, raw, &id, &ledger, &inbox),
            Err(e) => {
                let mut o = run_with_none(kind, ev, raw, &id);
                o.stderr
                    .push_str(&format!("jonggrang hook: ledger unavailable: {e}\n"));
                return o;
            }
        }
    }
    run_with_none(kind, ev, raw, &id)
}

fn run_with_none(
    kind: &str,
    ev: HookEvent,
    raw: &str,
    id: &jg_proto::Identity,
) -> jg_hook::HookOutput {
    let ledger = jg_hook::NoLedger {
        root: id.root.clone(),
    };
    jg_hook::run(kind, ev, raw, id, &ledger, &jg_hook::NoInbox)
}

fn run_security_only(kind: &str, ev: HookEvent, raw: &str) -> jg_hook::HookOutput {
    let id = jg_hook::identity_from_env_for_payload(raw);
    run_with_none(kind, ev, raw, &id)
}

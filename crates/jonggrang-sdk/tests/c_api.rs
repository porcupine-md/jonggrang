//! The C SDK's generated wrappers (`sdk/c/src/jg_api.c`) against the real
//! lite listener of the host daemon, whose operator server follows the API
//! spec (tests/common): `jg-posix tour` makes one jg_op_* call per group in
//! each mode; the test checks the arguments the host saw and the refusals
//! (read-only refuses write tools; control gets the confirm denial when
//! nobody answers; candi_call exists in full mode only).
//!
//! `make -C sdk/c test` runs this with `JG_SDK_C_POSIX` set to the example
//! it built; without it the test builds the example with make itself.
#![cfg(unix)]

mod common;

use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use common::{repo, spec_host};
use jg_tunnel::daemon::Answer;
use jg_tunnel::mode::Mode;
use serde_json::json;

fn example() -> PathBuf {
    if let Some(p) = std::env::var_os("JG_SDK_C_POSIX") {
        return PathBuf::from(p);
    }
    let dir = repo().join("sdk/c");
    let st = Command::new("make")
        .arg("-C")
        .arg(&dir)
        .arg("build/jg-posix")
        .status()
        .expect("make");
    assert!(st.success(), "building the C SDK example failed");
    dir.join("build/jg-posix")
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Runs `jg-posix ARGS` and expects exit 0; returns stdout.
fn posix(bin: &PathBuf, addr: &str, host: &str, key: &PathBuf, args: &[&str]) -> String {
    let o = Command::new(bin)
        .args(["--addr", addr, "--host-id", host, "--key"])
        .arg(key)
        .args(args)
        .output()
        .expect("run jg-posix");
    let out = String::from_utf8_lossy(&o.stdout).into_owned();
    assert!(
        o.status.success(),
        "jg-posix {args:?}: {:?}\n{out}\n{}",
        o.status,
        String::from_utf8_lossy(&o.stderr)
    );
    out
}

/// tool -> "ok: text" or "<error>: text", from the tour's output.
fn lines(out: &str) -> HashMap<String, String> {
    out.lines()
        .filter_map(|l| l.split_once(": "))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn c_wrappers_one_call_per_group_in_every_mode() {
    let bin = example();
    let h = spec_host(true).await;
    let addr = h.d.lite_addrs()[0].to_string();
    let host = hex(h.d.id().as_bytes());

    let mut tours = HashMap::new();
    for (mode, name) in [
        (Mode::Control, "control"),
        (Mode::ReadOnly, "read-only"),
        (Mode::Full, "full"),
    ] {
        let key = h.t.path().join(format!("{name}.key"));
        let mut offer = h.d.offer_pair(mode, None, Duration::from_secs(60));
        let code = offer.code.clone();
        let approver = tokio::spawn(async move {
            let a = offer.requests.recv().await.unwrap();
            a.answer(Answer::Approve);
        });
        let (b, a, k) = (bin.clone(), addr.clone(), key.clone());
        let hs = host.clone();
        let out =
            tokio::task::spawn_blocking(move || posix(&b, &a, &hs, &k, &["pair", &code, "c tour"]))
                .await
                .unwrap();
        assert!(out.starts_with(&format!("paired mode={name}")), "{out}");
        approver.await.unwrap();
        let (b, a, k) = (bin.clone(), addr.clone(), key.clone());
        let hs = host.clone();
        let out = tokio::task::spawn_blocking(move || {
            posix(&b, &a, &hs, &k, &["--project", "demo", "tour"])
        })
        .await
        .unwrap();
        tours.insert(name, (lines(&out), out));
    }

    // control: the write tools run, confirm tools are denied (nobody attached)
    let (c, out) = &tours["control"];
    for ok in [
        "projects_list",
        "team_status",
        "task_add",
        "agent_prompt",
        "review_approve",
        "memory_search",
        "pane_keys",
        "layout",
        "events_wait",
        "files_read",
    ] {
        assert!(c[ok].starts_with("ok: "), "{ok}: {out}");
    }
    assert!(c["task_add"].contains("added task login-form"), "{out}");
    assert_eq!(c["pane_keys"], "ok: (ok)");
    for denied in ["session_move", "team_set"] {
        assert!(
            c[denied].contains("denied: nobody attached to confirm"),
            "{denied}: {out}"
        );
    }
    assert!(
        c["candi_call"].contains("unknown tool: candi_call"),
        "{out}"
    );

    // read-only: write tools refused, read tools run
    let (r, out) = &tours["read-only"];
    for ok in [
        "projects_list",
        "team_status",
        "memory_search",
        "events_wait",
        "files_read",
    ] {
        assert!(r[ok].starts_with("ok: "), "{ok}: {out}");
    }
    for refused in [
        "session_move",
        "task_add",
        "agent_prompt",
        "review_approve",
        "team_set",
        "pane_keys",
        "layout",
    ] {
        assert!(
            r[refused].contains("runs in read-only mode"),
            "{refused}: {out}"
        );
    }

    // full: everything runs, candi_call included
    let (f, out) = &tours["full"];
    for (tool, v) in f {
        assert!(v.starts_with("ok: "), "{tool}: {out}");
    }
    assert_eq!(f.len(), 13, "{out}");

    // What the host saw, with the arguments the spec names.
    let calls = h.calls();
    let by = |tool: &str, mode: &str| {
        calls
            .iter()
            .find(|c| c["tool"] == tool && c["mode"] == mode)
            .unwrap_or_else(|| panic!("no {tool} in {mode}: {calls:?}"))["arguments"]
            .clone()
    };
    assert_eq!(
        by("task_add", "control"),
        json!({"title": "Login form", "id": "login-form", "paths": ["src/login/**"], "project": "demo"})
    );
    assert_eq!(
        by("agent_prompt", "control"),
        json!({"agent": "worker-1", "text": "run the tests", "project": "demo", "wait": 5})
    );
    assert_eq!(
        by("team_set", "control"),
        json!({"project": "demo", "workers": 0})
    );
    assert_eq!(
        by("layout", "control"),
        json!({"preset": "grid", "tab": "w1:t1", "save": false})
    );
    assert_eq!(
        by("events_wait", "control"),
        json!({"kinds": ["task"], "project": "demo", "timeout": 1})
    );
    assert_eq!(
        by("candi_call", "full"),
        json!({"method": "pane.list", "params": {"workspace": "w1"}})
    );
    assert_eq!(by("projects_list", "read-only"), json!({}));

    h.d.shutdown().await;
}

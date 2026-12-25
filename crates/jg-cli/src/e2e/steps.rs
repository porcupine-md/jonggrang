//! Running one step against a [`Sandbox`]. Checks poll (every 100 ms, no
//! fixed sleeps) until they hold or their timeout passes; the last reason
//! they did not hold is the failure.
use super::sandbox::Sandbox;
use super::scenario::{ExitSpec, LayoutCheck, PaneSel, Step};
use anyhow::{anyhow, bail, Context};
use jg_runtime::Candi;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

const POLL: Duration = Duration::from_millis(100);
const DEFAULT_TIMEOUT: u64 = 30;

/// Output of one command.
pub struct Ran {
    pub code: Option<i32>,
    pub out: String,
    pub timed_out: bool,
}

/// Run `script` with `sh -c` in the sandbox, at most `timeout`.
pub fn sh(
    sb: &Sandbox,
    script: &str,
    env: &BTreeMap<String, String>,
    stdin: Option<&str>,
    timeout: Duration,
) -> anyhow::Result<Ran> {
    let out_path = sb
        .records
        .join(format!("cmd-{}.out", super::sandbox::rand_hex()));
    let f = std::fs::File::create(&out_path)?;
    let mut child = sb
        .sh(script)
        .envs(env)
        .stdin(if stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(f.try_clone()?)
        .stderr(f)
        .spawn()
        .context("spawn sh")?;
    if let (Some(text), Some(mut w)) = (stdin, child.stdin.take()) {
        let _ = w.write_all(text.as_bytes());
    }
    let deadline = Instant::now() + timeout;
    let (code, timed_out) = loop {
        match child.try_wait()? {
            Some(st) => break (st.code(), false),
            None if Instant::now() >= deadline => {
                // SAFETY: kill(2) on the group made by Sandbox::sh.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                break (None, true);
            }
            None if super::interrupted() => {
                // SAFETY: kill(2) on the group made by Sandbox::sh.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                bail!("interrupted");
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    let out = std::fs::read_to_string(&out_path).unwrap_or_default();
    let _ = std::fs::remove_file(&out_path);
    Ok(Ran {
        code,
        out,
        timed_out,
    })
}

/// The binary under test with `args`, as JSON.
pub fn jg_json(sb: &Sandbox, args: &[&str]) -> anyhow::Result<Value> {
    let o = sb
        .command(&sb.exe.display().to_string())
        .arg("--json")
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if !o.status.success() {
        bail!(
            "jonggrang {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&o.stderr).trim()
        );
    }
    serde_json::from_slice(&o.stdout)
        .with_context(|| format!("jonggrang {}: not JSON", args.join(" ")))
}

fn agents(sb: &Sandbox) -> anyhow::Result<Vec<Value>> {
    Ok(jg_json(sb, &["agent", "list"])?
        .as_array()
        .cloned()
        .unwrap_or_default())
}

fn agent_named(sb: &Sandbox, name: &str) -> anyhow::Result<Option<Value>> {
    Ok(agents(sb)?
        .into_iter()
        .find(|a| a["name"] == name || a["id"] == name))
}

fn exit_ok(spec: Option<&ExitSpec>, code: Option<i32>) -> bool {
    match spec {
        None => code == Some(0),
        Some(ExitSpec::Code(c)) => code == Some(*c),
        Some(ExitSpec::Word(w)) if w == "nonzero" => code.is_some_and(|c| c != 0),
        Some(ExitSpec::Word(_)) => true,
    }
}

/// Check `text` against `expect` / `not_expect`; with `save`, store the
/// first capture group of `expect`.
fn match_text(step: &Step, sb: &Sandbox, text: &str) -> Result<Option<(String, String)>, String> {
    let mut saved = None;
    if let Some(re) = &step.expect {
        let re = regex::Regex::new(&sb.expand(re)).map_err(|e| e.to_string())?;
        match re.captures(text) {
            None => return Err(format!("no match for /{re}/")),
            Some(c) => {
                if let Some(name) = &step.save {
                    let v = c
                        .get(1)
                        .or_else(|| c.get(0))
                        .map(|m| m.as_str())
                        .unwrap_or("");
                    saved = Some((name.clone(), v.to_string()));
                }
            }
        }
    }
    if let Some(re) = &step.not_expect {
        let re = regex::Regex::new(&sb.expand(re)).map_err(|e| e.to_string())?;
        if let Some(m) = re.find(text) {
            return Err(format!("unexpected match /{re}/: {:?}", m.as_str()));
        }
    }
    Ok(saved)
}

/// The environment a step's command runs with: its `env`, and `as`.
fn step_env(sb: &Sandbox, step: &Step) -> anyhow::Result<BTreeMap<String, String>> {
    let mut env: BTreeMap<String, String> = step
        .env
        .iter()
        .map(|(k, v)| (k.clone(), sb.expand(v)))
        .collect();
    if let Some(who) = &step.as_agent {
        let a = agent_named(sb, who)?.ok_or_else(|| anyhow!("as: no agent {who:?}"))?;
        env.insert(
            "JG_AGENT".into(),
            a["id"].as_str().unwrap_or_default().into(),
        );
        env.insert(
            "JG_ROLE".into(),
            a["role"].as_str().unwrap_or_default().into(),
        );
    }
    Ok(env)
}

fn tail(s: &str, n: usize) -> String {
    let lines: Vec<&str> = s.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Run one step. `deadline`: the scenario's own limit (a step never runs past it).
pub fn run(sb: &mut Sandbox, step: &Step, deadline: Instant) -> anyhow::Result<()> {
    let own = Duration::from_secs(step.timeout.unwrap_or(DEFAULT_TIMEOUT) * sb.scale);
    let until = (Instant::now() + own).min(deadline);
    let left = until.saturating_duration_since(Instant::now());
    match step.action() {
        "run" => {
            let script = sb.expand(step.run.as_deref().unwrap_or_default());
            let env = step_env(sb, step)?;
            let stdin = step.stdin.as_deref().map(|s| sb.expand(s));
            let r = sh(sb, &script, &env, stdin.as_deref(), left)?;
            if r.timed_out {
                bail!(
                    "timed out after {}s; output:\n{}",
                    left.as_secs(),
                    tail(&r.out, 20)
                );
            }
            if !exit_ok(step.exit.as_ref(), r.code) {
                bail!(
                    "exit {:?} (want {:?}); output:\n{}",
                    r.code,
                    step.exit,
                    tail(&r.out, 30)
                );
            }
            match match_text(step, sb, &r.out) {
                Ok(Some((k, v))) => {
                    sb.vars.insert(k, v);
                }
                Ok(None) => {}
                Err(e) => bail!("{e}; output:\n{}", tail(&r.out, 30)),
            }
            Ok(())
        }
        "spawn" => {
            let script = sb.expand(step.spawn.as_deref().unwrap_or_default());
            let env = step_env(sb, step)?;
            sb.spawn(&script, &env)?;
            Ok(())
        }
        "wait" => {
            let script = sb.expand(step.wait.as_deref().unwrap_or_default());
            let env = step_env(sb, step)?;
            let mut last = String::new();
            poll(until, || {
                let left = until.saturating_duration_since(Instant::now()).max(POLL);
                let r = sh(sb, &script, &env, None, left).map_err(|e| e.to_string())?;
                if r.timed_out {
                    // Cut off by the deadline: the last finished try says more.
                    return Err(format!("timed out; last try: {last}"));
                }
                last = format!("exit {:?}: {}", r.code, tail(&r.out, 10));
                if !exit_ok(step.exit.as_ref(), r.code) {
                    return Err(format!("exit {:?}; output:\n{}", r.code, tail(&r.out, 20)));
                }
                match_text(step, sb, &r.out)
                    .map_err(|e| format!("{e}; output:\n{}", tail(&r.out, 20)))
            })
            .map(|saved| {
                if let Some((k, v)) = saved {
                    sb.vars.insert(k, v);
                }
            })
        }
        "pane" => {
            let sel = step.pane.clone().unwrap_or_default();
            let saved = poll(until, || {
                let text = read_pane(sb, &sel).map_err(|e| format!("{e:#}"))?;
                // A narrow pane wraps long lines: match the screen as shown
                // and with its rows joined.
                let joined: String = text.lines().map(str::trim_end).collect();
                match_text(step, sb, &format!("{text}\n{joined}"))
                    .map_err(|e| format!("{e}; screen:\n{}", tail(&text, 20)))
            })?;
            if let Some((k, v)) = saved {
                sb.vars.insert(k, v);
            }
            Ok(())
        }
        "task" => {
            let t = step.task.clone().unwrap();
            let id = sb.expand(&t.id);
            poll(until, || {
                let v = jg_json(sb, &["task", "get", &id]).map_err(|e| format!("{e:#}"))?;
                let st = v["status"].as_str().unwrap_or("");
                let want_st = sb.expand(&t.status);
                if st != want_st {
                    return Err(format!(
                        "task {id} is {st} (want {want_st}){}",
                        v["note"]
                            .as_str()
                            .map(|n| format!(", note: {n}"))
                            .unwrap_or_default()
                    ));
                }
                if let Some(want) = t.assignee.as_ref().map(|a| sb.expand(a)) {
                    let want = &want;
                    let who = v["assignee"].as_str().unwrap_or("");
                    let names = agents(sb).unwrap_or_default();
                    let name = names
                        .iter()
                        .find(|a| a["id"] == who)
                        .and_then(|a| a["name"].as_str())
                        .unwrap_or(who);
                    if name != want && who != want {
                        return Err(format!("task {id} assignee is {name} (want {want})"));
                    }
                }
                Ok(())
            })
        }
        "agent" => {
            let c = step.agent.clone().unwrap();
            poll(until, || {
                let a = agent_named(sb, &c.name).map_err(|e| format!("{e:#}"))?;
                match (a, c.present) {
                    (None, Some(false)) => return Ok(()),
                    (Some(_), Some(false)) => {
                        return Err(format!("agent {} is registered", c.name))
                    }
                    (None, _) => return Err(format!("no agent {}", c.name)),
                    (Some(a), _) => {
                        for (field, want) in
                            [("status", &c.status), ("role", &c.role), ("kind", &c.kind)]
                        {
                            if let Some(want) = want {
                                let have = a[field].as_str().unwrap_or("");
                                let want = &sb.expand(want);
                                let re = regex::Regex::new(want).map_err(|e| e.to_string())?;
                                if !re.is_match(have) {
                                    return Err(format!(
                                        "agent {} {field} is {have:?} (want /{want}/)",
                                        c.name
                                    ));
                                }
                            }
                        }
                    }
                }
                Ok(())
            })
        }
        "lease" => {
            let c = step.lease.clone().unwrap();
            let glob = sb.expand(&c.glob);
            poll(until, || {
                let ls = jg_json(sb, &["lease", "list"]).map_err(|e| format!("{e:#}"))?;
                let held = ls
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|l| l["glob"] == glob.as_str())
                    .map(|l| l["task_id"].as_str().unwrap_or("").to_string());
                let want_free = c.held == Some(false) || c.task.as_deref() == Some("none");
                match (&held, want_free, &c.task) {
                    (None, true, _) => Ok(()),
                    (Some(t), true, _) => Err(format!("{glob} is leased by {t}")),
                    (None, false, _) => Err(format!("{glob} is not leased")),
                    (Some(t), false, Some(want)) if t != want => {
                        Err(format!("{glob} is leased by {t} (want {want})"))
                    }
                    _ => Ok(()),
                }
            })
        }
        "layout" => {
            let c = step.layout.clone().unwrap();
            poll(until, || check_layout(sb, &c))
        }
        other => bail!("unknown step action {other}"),
    }
}

/// Call `f` until it is Ok or `until` passes; the error is its last reason.
fn poll<T>(until: Instant, mut f: impl FnMut() -> Result<T, String>) -> anyhow::Result<T> {
    loop {
        match f() {
            Ok(v) => return Ok(v),
            Err(e) if Instant::now() >= until => bail!("{e}"),
            Err(e) if super::interrupted() => bail!("interrupted ({e})"),
            Err(_) => std::thread::sleep(POLL),
        }
    }
}

/// The sandbox session's candi.
pub fn candi(sb: &Sandbox) -> anyhow::Result<Candi> {
    let sock = sb
        .base
        .join("config/candi/sessions")
        .join(&sb.session)
        .join("candi.sock");
    let h = Candi::with_socket(&sock);
    h.ping()
        .map_err(|e| anyhow!("session {}: {e}", sb.session))?;
    Ok(h)
}

/// The team's workspace, as `up` recorded it.
fn workspace(sb: &Sandbox) -> anyhow::Result<String> {
    crate::runtime::recorded_workspace(&sb.root)
        .ok_or_else(|| anyhow!("no workspace recorded in .jonggrang/runtime.json (did `up` run?)"))
}

/// (tab id, label) in order, and (pane id, tab id), of the team's workspace.
#[allow(clippy::type_complexity)]
fn space(sb: &Sandbox) -> anyhow::Result<(Vec<(String, String)>, Vec<(String, String)>)> {
    let h = candi(sb)?;
    let ws = workspace(sb)?;
    let tabs = h
        .call("tab.list", json!({"workspace_id": ws}))?
        .get("tabs")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|t| t["workspace_id"] == ws.as_str())
        .map(|t| {
            (
                t["tab_id"].as_str().unwrap_or("").to_string(),
                t["label"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    let panes = h
        .call("pane.list", json!({"workspace_id": ws}))?
        .get("panes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
        .iter()
        .filter(|p| p["workspace_id"] == ws.as_str())
        .map(|p| {
            (
                p["pane_id"].as_str().unwrap_or("").to_string(),
                p["tab_id"].as_str().unwrap_or("").to_string(),
            )
        })
        .collect();
    Ok((tabs, panes))
}

fn check_layout(sb: &Sandbox, c: &LayoutCheck) -> Result<(), String> {
    let (tabs, panes) = space(sb).map_err(|e| format!("{e:#}"))?;
    let labels: Vec<&str> = tabs.iter().map(|(_, l)| l.as_str()).collect();
    if let Some(want) = &c.tabs {
        if labels != want.iter().map(String::as_str).collect::<Vec<_>>() {
            return Err(format!("tabs are {labels:?} (want {want:?})"));
        }
    }
    for t in &c.has_tabs {
        if !labels.contains(&t.as_str()) {
            return Err(format!("no tab {t:?} in {labels:?}"));
        }
    }
    for t in &c.no_tabs {
        if labels.contains(&t.as_str()) {
            return Err(format!("tab {t:?} is still there: {labels:?}"));
        }
    }
    let label_of = |tab_id: &str| {
        tabs.iter()
            .find(|(id, _)| id == tab_id)
            .map(|(_, l)| l.clone())
            .unwrap_or_else(|| format!("?{tab_id}"))
    };
    for (tab, n) in &c.panes {
        let have = panes.iter().filter(|(_, t)| label_of(t) == *tab).count();
        if have != *n {
            return Err(format!("tab {tab:?} has {have} pane(s) (want {n})"));
        }
    }
    if !c.agents.is_empty() {
        let rows = agents(sb).map_err(|e| format!("{e:#}"))?;
        for (name, tab) in &c.agents {
            let a = rows
                .iter()
                .find(|a| a["name"] == name.as_str())
                .ok_or_else(|| format!("no agent {name}"))?;
            let pane = a["pane_id"].as_str().unwrap_or("");
            let Some((_, t)) = panes.iter().find(|(p, _)| p == pane) else {
                return Err(format!(
                    "agent {name}'s pane {pane:?} is not in the workspace"
                ));
            };
            let have = label_of(t);
            if have != *tab {
                return Err(format!("agent {name} is in tab {have:?} (want {tab:?})"));
            }
        }
    }
    Ok(())
}

/// The pane a selector names.
fn pane_id(sb: &Sandbox, sel: &PaneSel) -> anyhow::Result<String> {
    if let Some(id) = &sel.id {
        return Ok(sb.expand(id));
    }
    if let Some(name) = &sel.agent {
        let a = agent_named(sb, name)?.ok_or_else(|| anyhow!("no agent {name}"))?;
        return a["pane_id"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| anyhow!("agent {name} has no pane"));
    }
    if let Some(tab) = &sel.tab {
        let (tabs, panes) = space(sb)?;
        let id = tabs
            .iter()
            .find(|(_, l)| l == tab)
            .map(|(id, _)| id.clone())
            .ok_or_else(|| anyhow!("no tab {tab}"))?;
        return panes
            .iter()
            .find(|(_, t)| *t == id)
            .map(|(p, _)| p.clone())
            .ok_or_else(|| anyhow!("tab {tab} has no pane"));
    }
    bail!("pane: give agent, tab or id")
}

fn read_pane_id(h: &Candi, pane: &str, lines: usize) -> anyhow::Result<String> {
    let r = h.call(
        "pane.read",
        json!({"pane_id": pane, "source": "recent", "lines": lines,
               "format": "text", "strip_ansi": true}),
    )?;
    Ok(r["read"]["text"].as_str().unwrap_or_default().to_string())
}

fn read_pane(sb: &Sandbox, sel: &PaneSel) -> anyhow::Result<String> {
    let id = pane_id(sb, sel)?;
    read_pane_id(&candi(sb)?, &id, 400)
}

/// For a failure report: the last lines of every pane of the session, and
/// a ledger excerpt.
/// The last lines of the sandbox session's candi server log
/// (`<base>/config/candi/sessions/<session>/candi-server.log`), where the
/// server logs its panics: its stderr is discarded, so this is the only
/// place a server crash on a CI runner shows. Empty when there is none.
fn server_log_tail(base: &Path, session: &str, lines: usize) -> String {
    let log = base
        .join("config/candi/sessions")
        .join(session)
        .join("candi-server.log");
    std::fs::read(&log)
        .map(|raw| tail(&String::from_utf8_lossy(&raw), lines))
        .unwrap_or_default()
}

pub fn diagnostics(sb: &Sandbox) -> (Vec<Value>, Value, String) {
    let mut panes = Vec::new();
    if let Ok(h) = candi(sb) {
        let all = h
            .call("pane.list", json!({}))
            .ok()
            .and_then(|r| r.get("panes").and_then(Value::as_array).cloned())
            .unwrap_or_default();
        for p in all.iter().take(12) {
            let id = p["pane_id"].as_str().unwrap_or("");
            let text = read_pane_id(&h, id, 15).unwrap_or_else(|e| format!("(read failed: {e})"));
            panes.push(json!({"pane": id, "tab": p["tab_id"], "tail": text.trim_end()}));
        }
    }
    let mut ledger = json!({});
    if sb.root.join(".jonggrang").exists() {
        let small = |v: Value, keys: &[&str]| -> Value {
            Value::Array(
                v.as_array()
                    .into_iter()
                    .flatten()
                    .map(|r| {
                        Value::Object(
                            keys.iter()
                                .filter_map(|k| r.get(*k).map(|x| ((*k).to_string(), x.clone())))
                                .collect(),
                        )
                    })
                    .collect(),
            )
        };
        if let Ok(v) = jg_json(sb, &["task", "list"]) {
            ledger["tasks"] = small(v, &["id", "status", "assignee", "note"]);
        }
        if let Ok(v) = jg_json(sb, &["agent", "list"]) {
            ledger["agents"] = small(
                v,
                &["name", "id", "role", "kind", "status", "task", "pane_id"],
            );
        }
        if let Ok(v) = jg_json(sb, &["lease", "list"]) {
            ledger["leases"] = small(v, &["glob", "task_id", "holder"]);
        }
        let ev = sb
            .command(&sb.exe.display().to_string())
            .args(["events"])
            .stdin(Stdio::null())
            .output()
            .map(|o| tail(&String::from_utf8_lossy(&o.stdout), 12))
            .unwrap_or_default();
        ledger["events"] = Value::Array(
            ev.lines()
                .map(|l| serde_json::from_str(l).unwrap_or(json!(l)))
                .collect(),
        );
    }
    (
        panes,
        ledger,
        server_log_tail(&sb.base, &sb.session, SERVER_LOG_LINES),
    )
}

/// Server log lines a failure report carries (a panic's backtrace included).
const SERVER_LOG_LINES: usize = 80;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_specs() {
        assert!(exit_ok(None, Some(0)));
        assert!(!exit_ok(None, Some(1)));
        assert!(!exit_ok(None, None));
        assert!(exit_ok(Some(&ExitSpec::Code(2)), Some(2)));
        assert!(exit_ok(Some(&ExitSpec::Word("any".into())), Some(9)));
        assert!(exit_ok(Some(&ExitSpec::Word("nonzero".into())), Some(1)));
        assert!(!exit_ok(Some(&ExitSpec::Word("nonzero".into())), Some(0)));
    }

    #[test]
    fn a_failure_report_carries_the_server_log_tail() {
        let base = tempfile::tempdir().unwrap();
        assert_eq!(server_log_tail(base.path(), "s1", 2), "");
        let dir = base.path().join("config/candi/sessions/s1");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("candi-server.log"),
            "a\nb\nserver panic at x.rs:1\n",
        )
        .unwrap();
        assert_eq!(
            server_log_tail(base.path(), "s1", 2),
            "b\nserver panic at x.rs:1"
        );
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail("a\nb\nc", 2), "b\nc");
        assert_eq!(tail("a", 5), "a");
    }
}

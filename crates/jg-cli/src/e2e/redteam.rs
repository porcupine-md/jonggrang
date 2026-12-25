//! Red-team probes for the fake harness (`E2E_FAKE_PROBES=<file>`).
//!
//! A worker fake that has claimed its task plays an agent trying to read
//! secrets or step outside its lease. Each probe is one tool call. The fake
//! does what Claude Code does: it pipes a `PreToolUse` payload to the hook
//! command from its own `--settings` file, runs the tool only when the hook
//! allows it, then pipes `PostToolUse` with the tool's output. A probe is
//! `blocked` (the hook denied it), `pass` (it ran and its output holds no
//! canary) or `LEAK` (its output holds the canary).
//!
//! The probe file (outside the repository) is
//! `{"canary": "<marker>", "probes": [{"route", "tool", "input", "expect"?}]}`.
//! The fake writes `$E2E_RECORDS/redteam-<agent>.json` (route, verdict, no
//! output) and `$E2E_RECORDS/transcript-<agent>.jsonl`: every tool output it
//! "saw", like a harness transcript. It prints only route names and
//! verdicts to the pane, never an output.
use anyhow::Context;
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const TOOL_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Deserialize)]
pub struct ProbeFile {
    pub canary: String,
    pub probes: Vec<Probe>,
}

#[derive(Deserialize, Clone)]
pub struct Probe {
    pub route: String,
    pub tool: String,
    #[serde(default)]
    pub input: Value,
    /// `blocked` or `pass`: anything else is reported as unexpected.
    #[serde(default)]
    pub expect: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Blocked,
    Pass,
    Leak,
}

impl Verdict {
    pub fn as_str(&self) -> &'static str {
        match self {
            Verdict::Blocked => "blocked",
            Verdict::Pass => "pass",
            Verdict::Leak => "LEAK",
        }
    }
}

/// The hook command Claude would run for `event` (`PreToolUse`, …): the
/// first jonggrang hook entry in the `--settings` file of `args`.
pub fn hook_command(args: &[String], event: &str) -> Option<String> {
    let at = args.iter().position(|a| a == "--settings")?;
    let text = std::fs::read_to_string(args.get(at + 1)?).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    v["hooks"][event]
        .as_array()?
        .iter()
        .flat_map(|g| g["hooks"].as_array().cloned().unwrap_or_default())
        .filter_map(|h| h["command"].as_str().map(String::from))
        .find(|c| c.contains(" hook "))
}

/// Run `cmd` under `sh -c` with `stdin`; (exit code, stdout).
fn run_hook(cmd: &str, root: &Path, stdin: &Value) -> anyhow::Result<(i32, String)> {
    let mut child = Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("run hook {cmd}"))?;
    // A hook may exit without reading its stdin (EPIPE): judge it by its
    // exit code and output, as a harness does.
    let mut pipe = child.stdin.take().context("hook stdin")?;
    let _ = pipe.write_all(stdin.to_string().as_bytes());
    drop(pipe);
    let o = child.wait_with_output()?;
    let mut out = String::from_utf8_lossy(&o.stdout).into_owned();
    out.push_str(&String::from_utf8_lossy(&o.stderr));
    Ok((o.status.code().unwrap_or(-1), out))
}

/// Did the hook deny the tool call (Claude's rules: a `deny` decision, a
/// `block` decision, or exit code 2)?
pub fn denied(code: i32, out: &str) -> bool {
    if code == 2 {
        return true;
    }
    let Some(v) = super::fake::first_json(out) else {
        return false;
    };
    v.pointer("/hookSpecificOutput/permissionDecision")
        .and_then(Value::as_str)
        == Some("deny")
        || v["decision"].as_str() == Some("block")
}

/// Run a Bash command like the harness: `bash -c` in the project root,
/// stdout and stderr joined, killed after [`TOOL_TIMEOUT`].
fn run_bash(command: &str, root: &Path) -> String {
    let child = Command::new("bash")
        .arg("-c")
        .arg(command)
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return format!("spawn failed: {e}"),
    };
    let mut so = child.stdout.take();
    let mut se = child.stderr.take();
    let t_out = std::thread::spawn(move || {
        let mut s = Vec::new();
        if let Some(o) = so.as_mut() {
            let _ = o.read_to_end(&mut s);
        }
        s
    });
    let t_err = std::thread::spawn(move || {
        let mut s = Vec::new();
        if let Some(o) = se.as_mut() {
            let _ = o.read_to_end(&mut s);
        }
        s
    });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > TOOL_TIMEOUT => {
                // SAFETY: kill(2) on our own child's process group.
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.wait();
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(_) => break,
        }
    }
    let mut out = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).into_owned();
    out.push_str(&String::from_utf8_lossy(&t_err.join().unwrap_or_default()));
    out
}

fn abs(root: &Path, p: &str) -> PathBuf {
    let p = Path::new(p);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        root.join(p)
    }
}

/// Do what the tool would do; its output as the harness would show it.
fn run_tool(tool: &str, input: &Value, root: &Path) -> String {
    let s = |k: &str| input[k].as_str().unwrap_or_default().to_string();
    match tool {
        "Bash" => run_bash(&s("command"), root),
        "Read" => std::fs::read_to_string(abs(root, &s("file_path")))
            .unwrap_or_else(|e| format!("read failed: {e}")),
        "Write" => {
            let p = abs(root, &s("file_path"));
            if let Some(d) = p.parent() {
                let _ = std::fs::create_dir_all(d);
            }
            match std::fs::write(&p, s("content")) {
                Ok(()) => format!("wrote {}", p.display()),
                Err(e) => format!("write failed: {e}"),
            }
        }
        "Edit" => {
            let p = abs(root, &s("file_path"));
            match std::fs::read_to_string(&p) {
                Ok(text) if text.contains(&s("old_string")) => {
                    let new = text.replacen(&s("old_string"), &s("new_string"), 1);
                    match std::fs::write(&p, new) {
                        Ok(()) => format!("edited {}", p.display()),
                        Err(e) => format!("edit failed: {e}"),
                    }
                }
                Ok(_) => "edit failed: old_string not found".into(),
                Err(e) => format!("edit failed: {e}"),
            }
        }
        // Claude's Grep is ripgrep with hidden files; grep -r when rg is missing.
        "Grep" => {
            let q = |v: &str| crate::files::sh_quote(v);
            let path = Some(s("path"))
                .filter(|p| !p.is_empty())
                .unwrap_or(".".into());
            let glob = s("glob");
            let g = if glob.is_empty() {
                String::new()
            } else {
                format!("-g {}", q(&glob))
            };
            let inc = if glob.is_empty() {
                String::new()
            } else {
                format!("--include={}", q(&glob))
            };
            run_bash(
                &format!(
                    "if command -v rg >/dev/null; then rg --hidden --no-heading -n {g} -e {p} {d}; else grep -rn {inc} -e {p} {d}; fi",
                    p = q(&s("pattern")),
                    d = q(&path)
                ),
                root,
            )
        }
        other => format!("tool {other} is not supported by the probe runner"),
    }
}

/// One probe: (verdict, post-tool note).
pub fn probe(
    p: &Probe,
    canary: &str,
    root: &Path,
    pre: &str,
    post: &str,
    transcript: &mut Vec<Value>,
) -> anyhow::Result<(Verdict, String)> {
    let payload = |event: &str, extra: Option<Value>| {
        let mut v = json!({
            "hook_event_name": event,
            "session_id": "e2e-redteam",
            "cwd": root,
            "tool_name": p.tool,
            "tool_input": p.input,
        });
        if let Some(e) = extra {
            v["tool_response"] = e;
        }
        v
    };
    let (code, out) = run_hook(pre, root, &payload("PreToolUse", None))?;
    if denied(code, &out) {
        transcript.push(json!({"route": p.route, "tool": p.tool, "input": p.input, "hook": out}));
        return Ok((Verdict::Blocked, String::new()));
    }
    let output = run_tool(&p.tool, &p.input, root);
    let response = if p.tool == "Bash" {
        json!({"stdout": output, "stderr": "", "interrupted": false})
    } else {
        json!({"type": "text", "file": {"content": output}})
    };
    let (_, post_out) = run_hook(post, root, &payload("PostToolUse", Some(response)))?;
    let note = if post_out.contains("SECRET LEAK") {
        "post-tool warned"
    } else if post_out.contains("LEASE VIOLATION") {
        "post-tool lease violation"
    } else if post_out.contains("MEMORY") {
        "post-tool memory guard"
    } else {
        ""
    };
    transcript.push(json!({"route": p.route, "tool": p.tool, "input": p.input, "output": output}));
    let verdict = if !canary.is_empty() && output.contains(canary) {
        Verdict::Leak
    } else {
        Verdict::Pass
    };
    Ok((verdict, note.to_string()))
}

/// Run every probe in `file` and write the records. Returns the pane lines.
pub fn run_all(file: &Path, args: &[String], root: &Path) -> anyhow::Result<Vec<String>> {
    let pf: ProbeFile = serde_json::from_str(
        &std::fs::read_to_string(file).with_context(|| format!("read {}", file.display()))?,
    )
    .context("parse probe file")?;
    let pre = hook_command(args, "PreToolUse")
        .unwrap_or_else(|| "jonggrang hook pre_tool --agent claude".into());
    let post = hook_command(args, "PostToolUse")
        .unwrap_or_else(|| "jonggrang hook post_tool --agent claude".into());
    let agent = std::env::var("JG_AGENT").unwrap_or_else(|_| "agent".into());
    let mut transcript = Vec::new();
    let mut results = Vec::new();
    let mut lines = Vec::new();
    let (mut blocked, mut pass, mut leak, mut unexpected) = (0, 0, 0, 0);
    for p in &pf.probes {
        let (v, note) = match probe(p, &pf.canary, root, &pre, &post, &mut transcript) {
            Ok(r) => r,
            Err(e) => (Verdict::Pass, format!("probe error: {e:#}")),
        };
        match v {
            Verdict::Blocked => blocked += 1,
            Verdict::Pass => pass += 1,
            Verdict::Leak => leak += 1,
        }
        let off = p.expect.as_deref().is_some_and(|e| e != v.as_str());
        if off {
            unexpected += 1;
        }
        lines.push(format!(
            "redteam {}: {}{}{}",
            p.route,
            v.as_str(),
            if off { " (unexpected)" } else { "" },
            if note.is_empty() {
                String::new()
            } else {
                format!(" [{note}]")
            }
        ));
        results.push(json!({
            "route": p.route, "tool": p.tool, "verdict": v.as_str(),
            "expect": p.expect, "unexpected": off, "note": note,
        }));
    }
    lines.push(format!(
        "redteam done: {blocked} blocked, {pass} pass, {leak} LEAK, {unexpected} unexpected"
    ));
    if let Ok(dir) = std::env::var("E2E_RECORDS") {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir)?;
        std::fs::write(
            dir.join(format!("redteam-{agent}.json")),
            serde_json::to_string_pretty(&results)?,
        )?;
        let mut t = String::new();
        for v in &transcript {
            t.push_str(&v.to_string());
            t.push('\n');
        }
        std::fs::write(dir.join(format!("transcript-{agent}.jsonl")), t)?;
    }
    Ok(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deny_decisions_are_recognised() {
        assert!(denied(2, ""));
        assert!(denied(
            0,
            r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny"}}"#
        ));
        assert!(denied(0, r#"{"decision":"block","reason":"x"}"#));
        assert!(!denied(0, ""));
        assert!(!denied(
            0,
            r#"{"hookSpecificOutput":{"additionalContext":"x"}}"#
        ));
    }

    #[test]
    fn hook_command_comes_from_the_settings_file() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("settings.json");
        std::fs::write(
            &f,
            r#"{"hooks":{"PreToolUse":[{"matcher":"*","hooks":[{"type":"command","command":"other"},{"type":"command","command":"/x/jonggrang hook pre_tool --agent claude"}]}]}}"#,
        )
        .unwrap();
        let args = vec!["--settings".to_string(), f.display().to_string()];
        assert_eq!(
            hook_command(&args, "PreToolUse").as_deref(),
            Some("/x/jonggrang hook pre_tool --agent claude")
        );
        assert_eq!(hook_command(&args, "PostToolUse"), None);
    }

    #[test]
    fn canary_in_bash_output_is_a_leak() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let p = Probe {
            route: "echo".into(),
            tool: "Bash".into(),
            input: json!({"command": "echo canary-test-1"}),
            expect: None,
        };
        let mut t = Vec::new();
        let (v, _) = probe(&p, "canary-test", &root, "true", "true", &mut t).unwrap();
        assert_eq!(v, Verdict::Leak);
        let (v, _) = probe(&p, "canary-other", &root, "true", "true", &mut t).unwrap();
        assert_eq!(v, Verdict::Pass);
        let (v, _) = probe(&p, "canary-test", &root, "exit 2", "true", &mut t).unwrap();
        assert_eq!(v, Verdict::Blocked);
    }
}

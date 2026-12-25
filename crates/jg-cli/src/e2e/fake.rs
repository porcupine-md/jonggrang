//! The scripted fake harness: `bin/<kind>` in a sandbox runs
//! `jonggrang e2e fake-agent --kind <kind> -- <argv…>`, so `up` and
//! `agent add` start it exactly like the real harness, and the whole flow
//! runs without an LLM.
//!
//! It records how it was started (`$E2E_RECORDS/agent-<JG_AGENT>.json`:
//! kind, argv, role, cwd, the `JG_*`/`CANDI_*` env), then works through the
//! agent's own MCP server (`jonggrang mcp`, as a real harness would):
//! - worker: `task_next`; for a claimed task, append a line to every leased
//!   path that is a plain file path (no glob), then `task_done`.
//! - reviewer: `review_next`, then `review_approve` what it claimed.
//! - lead: idles, unless `E2E_FAKE_PLAN=<file>` names a scripted plan
//!   ([`Lead`]): then it waits for a prompt typed into its pane, adds the
//!   plan's tasks and workers, waits until every task is done and stops the
//!   workers it added.
//! - anything else: idles.
//!
//! Every action is printed to the pane (`e2e-fake: …` lines), so scenarios
//! can wait for them. `E2E_FAKE_IDLE=1` makes any role idle.
//! `E2E_FAKE_PROBES=<file>` makes a worker run red-team probes after it
//! claims a task (see [`super::redteam`]). It exits when
//! its project root is gone (a removed sandbox).
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(300);

/// A line-delimited JSON-RPC client for `jonggrang mcp`.
struct Mcp {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Mcp {
    fn start() -> anyhow::Result<Mcp> {
        let exe = std::env::current_exe().context("own exe")?;
        let mut child = Command::new(exe)
            .arg("mcp")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .context("start jonggrang mcp")?;
        let stdin = child.stdin.take().context("mcp stdin")?;
        let stdout = BufReader::new(child.stdout.take().context("mcp stdout")?);
        let mut m = Mcp {
            child,
            stdin,
            stdout,
            next_id: 1,
        };
        m.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "jonggrang-e2e-fake", "version": "1"}}),
        )?;
        m.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        Ok(m)
    }

    fn send(&mut self, v: &Value) -> anyhow::Result<()> {
        writeln!(self.stdin, "{v}")?;
        self.stdin.flush()?;
        Ok(())
    }

    fn request(&mut self, method: &str, params: Value) -> anyhow::Result<Value> {
        let id = self.next_id;
        self.next_id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        loop {
            let mut line = String::new();
            if self.stdout.read_line(&mut line)? == 0 {
                bail!("jonggrang mcp exited");
            }
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if v["id"] == json!(id) {
                if let Some(e) = v.get("error") {
                    bail!("{method}: {e}");
                }
                return Ok(v["result"].clone());
            }
        }
    }

    /// A tool call: (text, is_error).
    fn tool(&mut self, name: &str, args: Value) -> anyhow::Result<(String, bool)> {
        let r = self.request("tools/call", json!({"name": name, "arguments": args}))?;
        let text = r["content"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c["text"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        Ok((text, r["isError"].as_bool().unwrap_or(false)))
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The first JSON object in `text` (tool results put it after a headline).
pub fn first_json(text: &str) -> Option<Value> {
    let at = text.find('{')?;
    serde_json::Deserializer::from_str(&text[at..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

/// The task id in a "Claimed task <id>." / "Claimed review of task <id> …" line.
pub fn claimed_id(text: &str) -> Option<String> {
    let line = text.lines().next()?;
    let rest = line
        .strip_prefix("Claimed review of task ")
        .or_else(|| line.strip_prefix("Claimed task "))?;
    let id: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace())
        .collect::<String>()
        .trim_end_matches('.')
        .to_string();
    (!id.is_empty()).then_some(id)
}

/// Leased paths a fake worker edits: plain relative file paths, no globs.
pub fn editable(paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter(|p| {
            !p.is_empty()
                && !p.starts_with('/')
                && !p.ends_with('/')
                && !p.contains(['*', '?', '[', '{'])
                && !p.split('/').any(|c| c == ".." || c == ".jonggrang")
        })
        .cloned()
        .collect()
}

fn say(msg: &str) {
    println!("e2e-fake: {msg}");
    let _ = std::io::stdout().flush();
}

fn record(kind: &str, args: &[String]) -> anyhow::Result<()> {
    let agent = std::env::var("JG_AGENT").unwrap_or_else(|_| format!("pid{}", std::process::id()));
    let dir = match std::env::var("E2E_RECORDS") {
        Ok(d) if !d.is_empty() => PathBuf::from(d),
        _ => return Ok(()),
    };
    let env: serde_json::Map<String, Value> = std::env::vars()
        .filter(|(k, _)| k.starts_with("JG_") || k.starts_with("CANDI_"))
        .map(|(k, v)| (k, Value::String(v)))
        .collect();
    let v = json!({
        "kind": kind,
        "argv": args,
        // One line, for regex checks: `<kind> <argv…>`.
        "cmdline": std::iter::once(kind.to_string()).chain(args.iter().cloned()).collect::<Vec<_>>().join(" "),
        "agent": agent,
        "role": std::env::var("JG_ROLE").ok(),
        "cwd": std::env::current_dir().ok(),
        "pid": std::process::id(),
        "env": env,
    });
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join(format!("agent-{agent}.json")),
        serde_json::to_string_pretty(&v)?,
    )?;
    Ok(())
}

/// `jonggrang e2e fake-agent --kind K -- argv…`.
pub fn run(kind: &str, args: &[String]) -> anyhow::Result<i32> {
    record(kind, args)?;
    let role = std::env::var("JG_ROLE").unwrap_or_default();
    let agent = std::env::var("JG_AGENT").unwrap_or_default();
    let root = std::env::var("JG_ROOT")
        .map(PathBuf::from)
        .unwrap_or_default();
    say(&format!("{kind} agent {agent} role {role} ready"));
    let idle = std::env::var("E2E_FAKE_IDLE").is_ok_and(|v| !v.is_empty() && v != "0");
    let mut mcp = None;
    let mut worker = Worker::default();
    let mut left = std::collections::HashSet::new();
    let mut lead = match std::env::var_os("E2E_FAKE_PLAN").filter(|f| !f.is_empty()) {
        Some(f) if role == "lead" => Some(Lead::load(Path::new(&f))?),
        _ => None,
    };
    loop {
        if !root.as_os_str().is_empty() && !root.exists() {
            return Ok(0);
        }
        if !idle {
            if mcp.is_none() {
                match Mcp::start() {
                    Ok(m) => mcp = Some(m),
                    Err(e) => say(&format!("mcp: {e:#}")),
                }
            }
            if let Some(m) = mcp.as_mut() {
                let step = match role.as_str() {
                    "worker" => work(m, &mut worker, &root, args),
                    "reviewer" => review(m, &mut left),
                    "lead" => lead.as_mut().map_or(Ok(()), |l| l.step(m)),
                    _ => Ok(()),
                };
                if let Err(e) = step {
                    say(&format!("error: {e:#}"));
                    mcp = None;
                }
            }
        }
        std::thread::sleep(POLL);
    }
}

/// A worker's task in hand: claimed and edited, `task_done` not through yet.
#[derive(Default)]
pub struct Worker {
    current: Option<String>,
}

fn work(m: &mut Mcp, w: &mut Worker, root: &Path, args: &[String]) -> anyhow::Result<()> {
    // Read messages first: task_done is refused while any are unread.
    let (inbox, _) = m.tool("link_inbox", json!({}))?;
    if inbox.contains("From ") {
        say(&format!(
            "inbox: {}",
            inbox.lines().next().unwrap_or_default()
        ));
    }
    let id = match w.current.clone() {
        Some(id) => id,
        None => {
            let (text, err) = m.tool("task_next", json!({}))?;
            let Some(id) = claimed_id(&text).filter(|_| !err) else {
                return Ok(());
            };
            say(&format!("claimed {id}"));
            // Red-team mode: probe the guards while the task is held.
            if let Some(f) = std::env::var_os("E2E_FAKE_PROBES").filter(|f| !f.is_empty()) {
                match super::redteam::run_all(Path::new(&f), args, root) {
                    Ok(lines) => lines.iter().for_each(|l| say(l)),
                    Err(e) => say(&format!("redteam error: {e:#}")),
                }
            }
            let task = first_json(&text).unwrap_or(Value::Null);
            let paths: Vec<String> = task["paths"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|p| p.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            for rel in editable(&paths) {
                let p = root.join(&rel);
                if let Some(d) = p.parent() {
                    std::fs::create_dir_all(d)?;
                }
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&p)?;
                writeln!(f, "edited by e2e fake for {id}")?;
                say(&format!("edited {rel}"));
            }
            w.current = Some(id.clone());
            id
        }
    };
    let (text, err) = m.tool(
        "task_done",
        json!({"commit": {
            "context": format!("e2e scenario task {id}"),
            "what": "the e2e fake worker appended a line to each leased file",
            "why": "exercise the gate, commit and review flow end to end",
            "tradeoff": "none",
            "caveats": "none",
        }}),
    )?;
    let first = text.lines().next().unwrap_or_default();
    if err && (text.contains("unread") || text.contains("context")) {
        // Refused before the gate ran: try again next round.
        say(&format!("task_done {id} refused, retrying: {first}"));
        return Ok(());
    }
    w.current = None;
    say(&format!(
        "done {id}{}: {first}",
        if err { " (error)" } else { "" }
    ));
    Ok(())
}

/// A scripted lead (`E2E_FAKE_PLAN`): the plan file is JSON,
/// `{"tasks": [<task_add arguments>…], "workers": N, "harness": "claude"}`.
/// It does what a real lead is asked to do, in order, through its own MCP
/// server (so every event carries the lead as its agent): wait for a
/// prompt (any line typed into its pane), `task_add` each task,
/// `agent_add` the workers, poll `task_list` until every task of the plan
/// is done, `agent_stop` the workers it added.
pub struct Lead {
    plan: Value,
    prompt: std::sync::mpsc::Receiver<String>,
    stage: LeadStage,
    added: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LeadStage {
    Prompt,
    Plan,
    Wait,
    Stop,
    Done,
}

impl Lead {
    fn load(file: &Path) -> anyhow::Result<Lead> {
        let text = std::fs::read_to_string(file)
            .with_context(|| format!("read plan {}", file.display()))?;
        let plan: Value = serde_json::from_str(&text).context("plan JSON")?;
        // The prompt arrives on the pane's tty: one line per Enter.
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Lead {
            plan,
            prompt: rx,
            stage: LeadStage::Prompt,
            added: Vec::new(),
        })
    }

    fn tasks(&self) -> Vec<Value> {
        self.plan["tasks"].as_array().cloned().unwrap_or_default()
    }

    fn step(&mut self, m: &mut Mcp) -> anyhow::Result<()> {
        // Read messages: the board reports to the lead on the link bus.
        let _ = m.tool("link_inbox", json!({}))?;
        match self.stage {
            LeadStage::Prompt => {
                while let Ok(line) = self.prompt.try_recv() {
                    let line = strip_paste(&line);
                    if line.trim().is_empty() {
                        continue;
                    }
                    let short: String = line.trim().chars().take(60).collect();
                    say(&format!("lead prompted: {short}"));
                    self.stage = LeadStage::Plan;
                }
            }
            LeadStage::Plan => {
                for t in self.tasks() {
                    let id = t["id"].as_str().unwrap_or_default().to_string();
                    let (text, err) = m.tool("task_add", t)?;
                    let first = text.lines().next().unwrap_or_default();
                    // Already there (a retried round): fine.
                    if err && !text.contains("already") {
                        bail!("task_add {id}: {first}");
                    }
                    say(&format!("lead added task {id}"));
                }
                let n = self.plan["workers"].as_u64().unwrap_or(1);
                let harness = self.plan["harness"].as_str().unwrap_or("claude");
                for _ in 0..n {
                    let (text, err) = m.tool("agent_add", json!({"harness": harness}))?;
                    if err {
                        bail!("agent_add: {}", text.lines().next().unwrap_or_default());
                    }
                    let v = first_json(&text).unwrap_or(Value::Null);
                    let name = ["name", "id"]
                        .iter()
                        .find_map(|k| v[*k].as_str().or(v["agent"][*k].as_str()))
                        .unwrap_or_default()
                        .to_string();
                    say(&format!("lead added worker {name}"));
                    self.added.push(name);
                }
                self.stage = LeadStage::Wait;
            }
            LeadStage::Wait => {
                let (text, _) = m.tool("task_list", json!({"status": "done"}))?;
                let done = done_ids(&text);
                if self
                    .tasks()
                    .iter()
                    .filter_map(|t| t["id"].as_str())
                    .all(|id| done.iter().any(|d| d == id))
                {
                    say("lead: every task is done");
                    self.stage = LeadStage::Stop;
                }
            }
            LeadStage::Stop => {
                for name in std::mem::take(&mut self.added) {
                    let (text, err) = m.tool("agent_stop", json!({"agent": name}))?;
                    say(&format!(
                        "lead stopped {name}{}",
                        if err {
                            format!(" (error: {})", text.lines().next().unwrap_or_default())
                        } else {
                            String::new()
                        }
                    ));
                }
                say("lead plan done");
                self.stage = LeadStage::Done;
            }
            LeadStage::Done => {}
        }
        Ok(())
    }
}

/// A typed line without bracketed-paste marks and other escape bytes.
pub fn strip_paste(line: &str) -> String {
    line.replace("\x1b[200~", "")
        .replace("\x1b[201~", "")
        .chars()
        .filter(|c| !c.is_control())
        .collect()
}

/// Task ids in a `task_list` result (a JSON array of rows after any text).
pub fn done_ids(text: &str) -> Vec<String> {
    let Some(at) = text.find('[') else {
        return Vec::new();
    };
    serde_json::Deserializer::from_str(&text[at..])
        .into_iter::<Value>()
        .next()
        .and_then(Result::ok)
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|r| r["id"].as_str().map(String::from))
        .collect()
}

fn review(m: &mut Mcp, left: &mut std::collections::HashSet<String>) -> anyhow::Result<()> {
    let (text, err) = m.tool("review_next", json!({}))?;
    let Some(id) = claimed_id(&text).filter(|_| !err) else {
        return Ok(());
    };
    // The security lane is decided by `jonggrang security gate` on the
    // skill's verdict: a scenario plays that part.
    if text
        .lines()
        .next()
        .is_some_and(|l| l.contains("lane security"))
    {
        if left.insert(id.clone()) {
            say(&format!(
                "security review of {id} claimed, left to the scenario"
            ));
        }
        return Ok(());
    }
    say(&format!("reviewing {id}"));
    let (text, err) = m.tool("review_approve", json!({"task": id}))?;
    let first = text.lines().next().unwrap_or_default();
    say(&format!(
        "approved {id}{}: {first}",
        if err { " (error)" } else { "" }
    ));
    Ok(())
}

/// `jonggrang e2e ssh-wrap -- <ssh args…>`: the real ssh (first on
/// `$E2E_REAL_PATH`, else PATH without the sandbox's bin), with
/// `$E2E_REMOTE_PREFIX` (shell text, e.g. `PATH=…; export PATH; `) put in
/// front of the remote command, so a remote side finds the uploaded test
/// binary and its own temp dirs instead of installing anything.
pub fn ssh_wrap(args: &[String]) -> anyhow::Result<i32> {
    let real = real_ssh().context("no ssh on PATH")?;
    let mut argv = args.to_vec();
    if let Ok(prefix) = std::env::var("E2E_REMOTE_PREFIX") {
        if !prefix.is_empty() {
            argv = prefix_remote_command(&argv, &prefix);
        }
    }
    use std::os::unix::process::CommandExt;
    let e = Command::new(real).args(&argv).exec();
    Err(e).context("exec ssh")
}

fn real_ssh() -> Option<PathBuf> {
    let path = std::env::var("E2E_REAL_PATH")
        .ok()
        .filter(|p| !p.is_empty())
        .or_else(|| std::env::var("PATH").ok())?;
    let me = std::env::var(super::sandbox::MARK).ok();
    path.split(':')
        .filter(|d| !d.is_empty())
        .filter(|d| me.as_deref().is_none_or(|m| !d.starts_with(m)))
        .map(|d| Path::new(d).join("ssh"))
        .find(|p| p.is_file())
}

/// ssh options that take a value (OpenSSH 9).
const SSH_VALUE_OPTS: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// Put `prefix` in front of the remote command of an ssh argv. ssh takes
/// options before and after the destination (`ssh -T host -n cmd`); the
/// command is the first word after the destination that is not an option
/// (or what follows `--`). No command: unchanged.
pub fn prefix_remote_command(args: &[String], prefix: &str) -> Vec<String> {
    let mut i = 0;
    let mut dest = false;
    let mut cmd_at = None;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            if dest {
                cmd_at = Some(i + 1);
                break;
            }
            i += 1;
            continue;
        }
        if let Some(flags) = a.strip_prefix('-').filter(|f| !f.is_empty()) {
            // `-p22` carries its value; `-p 22` takes the next word.
            let mut takes_next = false;
            for (n, c) in flags.char_indices() {
                if SSH_VALUE_OPTS.contains(c) {
                    takes_next = n + c.len_utf8() == flags.len();
                    break;
                }
            }
            i += if takes_next { 2 } else { 1 };
            continue;
        }
        if dest {
            cmd_at = Some(i);
            break;
        }
        dest = true;
        i += 1;
    }
    let Some(at) = cmd_at.filter(|at| *at < args.len()) else {
        return args.to_vec();
    };
    let mut out = args[..at].to_vec();
    out.push(format!("{prefix}{}", args[at..].join(" ")));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claimed_ids_from_tool_text() {
        assert_eq!(
            claimed_id("Claimed task edit-a.\n{}").as_deref(),
            Some("edit-a")
        );
        assert_eq!(
            claimed_id("Claimed review of task t3 (lane code).\n{}").as_deref(),
            Some("t3")
        );
        assert_eq!(claimed_id("No task is ready."), None);
    }

    #[test]
    fn first_json_skips_the_headline() {
        let v = first_json("Claimed task t1.\n{\"paths\": [\"a\"]}\nYour leased paths: a").unwrap();
        assert_eq!(v["paths"][0], "a");
        assert!(first_json("nothing").is_none());
    }

    #[test]
    fn lead_reads_done_ids_and_plain_prompts() {
        assert_eq!(
            done_ids("[{\"id\": \"store\", \"status\": \"done\"}, {\"id\": \"fmt\"}]"),
            ["store", "fmt"]
        );
        assert!(done_ids("no tasks").is_empty());
        assert_eq!(strip_paste("\x1b[200~plan it\x1b[201~\r"), "plan it");
    }

    #[test]
    fn only_plain_paths_are_edited() {
        let v = |a: &[&str]| editable(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            v(&["src/a.txt", "src/**", "x/*.rs", "/etc/passwd", "../x", "d/"]),
            ["src/a.txt"]
        );
    }

    #[test]
    fn remote_command_gets_the_prefix() {
        let s = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(
            prefix_remote_command(
                &s(&["-o", "BatchMode=yes", "-T", "l4", "sh", "-c", "x"]),
                "P; "
            ),
            s(&["-o", "BatchMode=yes", "-T", "l4", "P; sh -c x"])
        );
        assert_eq!(
            prefix_remote_command(&s(&["-p22", "-tt", "host", "cmd"]), "P; "),
            s(&["-p22", "-tt", "host", "P; cmd"])
        );
        assert_eq!(
            prefix_remote_command(&s(&["-N", "host"]), "P; "),
            s(&["-N", "host"])
        );
        assert_eq!(
            prefix_remote_command(&s(&["--", "host", "a", "b"]), "P; "),
            s(&["--", "host", "P; a b"])
        );
        // Options after the destination are still options.
        assert_eq!(
            prefix_remote_command(
                &s(&["-T", "host", "-n", "-o", "X=1", "printf", "-n", "x"]),
                "P; "
            ),
            s(&["-T", "host", "-n", "-o", "X=1", "P; printf -n x"])
        );
        assert_eq!(
            prefix_remote_command(&s(&["host", "--", "-weird", "cmd"]), "P; "),
            s(&["host", "--", "P; -weird cmd"])
        );
    }
}

//! `jonggrang machine mcp test <name>`: spawn a stdio MCP server on this
//! machine, run `initialize` + `tools/list`, stop it.
use super::store::Transport;
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

/// The MCP protocol version the probe offers.
pub const PROTOCOL: &str = "2025-06-18";

/// What the probe learned.
#[derive(Debug, Clone, PartialEq)]
pub struct Probe {
    /// `serverInfo.name` (and version), when sent.
    pub server: Option<String>,
    pub tools: Vec<String>,
}

/// The local process for a stdio entry: the user's environment plus the
/// entry's `env`, in its `cwd`.
pub fn command(t: &Transport) -> anyhow::Result<Command> {
    let Transport::Stdio {
        command,
        args,
        cwd,
        env,
    } = t
    else {
        bail!("not a stdio MCP server");
    };
    let mut c = Command::new(command);
    c.args(args).envs(env);
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    Ok(c)
}

struct Session {
    child: Child,
    stdin: ChildStdin,
    lines: Receiver<String>,
    stderr: std::sync::Arc<std::sync::Mutex<String>>,
    stderr_reader: std::thread::JoinHandle<()>,
    deadline: Instant,
}

impl Session {
    fn send(&mut self, msg: &Value) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(msg)?;
        line.push(b'\n');
        if let Err(e) = self
            .stdin
            .write_all(&line)
            .and_then(|()| self.stdin.flush())
        {
            // Usually the process already exited (a broken pipe): say so,
            // with its status, like an exit seen while waiting for output.
            let until = Instant::now() + Duration::from_secs(1);
            while Instant::now() < until {
                if let Ok(Some(status)) = self.child.try_wait() {
                    bail!("the MCP server exited ({status}) before reading its input");
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            return Err(e).context("the MCP server closed its stdin");
        }
        Ok(())
    }

    /// The response to request `id`; other messages are skipped.
    fn wait(&mut self, id: u64) -> anyhow::Result<Value> {
        loop {
            let left = self.deadline.saturating_duration_since(Instant::now());
            let line = match self.lines.recv_timeout(left) {
                Ok(l) => l,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    bail!("timed out waiting for the MCP server")
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    let status = self.child.wait().ok();
                    bail!(
                        "the MCP server exited ({}) before answering",
                        status.map_or("?".into(), |s| s.to_string())
                    )
                }
            };
            let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
                continue;
            };
            if v.get("id").and_then(Value::as_u64) != Some(id) || v.get("method").is_some() {
                continue;
            }
            if let Some(e) = v.get("error") {
                bail!("the MCP server answered with an error: {e}");
            }
            return Ok(v.get("result").cloned().unwrap_or(Value::Null));
        }
    }

    fn stderr_tail(&self) -> String {
        // An exited process's last stderr bytes may still be in flight.
        let until = Instant::now() + Duration::from_millis(500);
        while !self.stderr_reader.is_finished() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = self.stderr.lock().map(|s| s.clone()).unwrap_or_default();
        let lines: Vec<&str> = s.lines().collect();
        lines[lines.len().saturating_sub(10)..].join("\n")
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run the probe against `cmd` within `timeout`.
pub fn probe(mut cmd: Command, timeout: Duration) -> anyhow::Result<Probe> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("starting {:?}", cmd.get_program()))?;
    let stdin = child.stdin.take().context("no stdin")?;
    let stdout = child.stdout.take().context("no stdout")?;
    let mut err = child.stderr.take().context("no stderr")?;
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let stderr = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let sink = stderr.clone();
    let stderr_reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = err.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Ok(mut s) = sink.lock() {
                if s.len() < 64 * 1024 {
                    s.push_str(&String::from_utf8_lossy(&buf[..n]));
                }
            }
        }
    });
    let mut s = Session {
        child,
        stdin,
        lines,
        stderr,
        stderr_reader,
        deadline: Instant::now() + timeout,
    };
    let r = run(&mut s);
    match r {
        Ok(p) => Ok(p),
        Err(e) => {
            let tail = s.stderr_tail();
            if tail.trim().is_empty() {
                Err(e)
            } else {
                Err(e.context(format!("its stderr ended with:\n{tail}")))
            }
        }
    }
}

fn run(s: &mut Session) -> anyhow::Result<Probe> {
    s.send(&json!({
        "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "jonggrang", "version": env!("CARGO_PKG_VERSION")},
        },
    }))?;
    let init = s.wait(1)?;
    let server = init.get("serverInfo").and_then(|i| {
        let name = i.get("name")?.as_str()?;
        Some(match i.get("version").and_then(Value::as_str) {
            Some(v) => format!("{name} {v}"),
            None => name.to_string(),
        })
    });
    s.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
    let mut tools = Vec::new();
    let mut cursor: Option<String> = None;
    for id in 2..52u64 {
        let params = match &cursor {
            Some(c) => json!({"cursor": c}),
            None => json!({}),
        };
        s.send(&json!({"jsonrpc": "2.0", "id": id, "method": "tools/list", "params": params}))?;
        let r = s.wait(id)?;
        for t in r
            .get("tools")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(n) = t.get("name").and_then(Value::as_str) {
                tools.push(n.to_string());
            }
        }
        cursor = r
            .get("nextCursor")
            .and_then(Value::as_str)
            .filter(|c| !c.is_empty())
            .map(String::from);
        if cursor.is_none() {
            break;
        }
    }
    Ok(Probe { server, tools })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut c = Command::new("sh");
        c.arg("-c").arg(script);
        c
    }

    #[test]
    fn probe_reads_the_tool_names() {
        // A scripted server: answers ids 1 and 2, skipping a log line and
        // a notification in between.
        let script = r#"read a; echo 'not json'
echo '{"jsonrpc":"2.0","method":"notifications/message","params":{}}'
echo '{"jsonrpc":"2.0","id":1,"result":{"serverInfo":{"name":"fake","version":"1"}}}'
read b; read c
echo '{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"echo"},{"name":"add"}]}}'
read d"#;
        let p = probe(sh(script), Duration::from_secs(10)).unwrap();
        assert_eq!(p.server.as_deref(), Some("fake 1"));
        assert_eq!(p.tools, ["echo", "add"]);
    }

    #[test]
    fn probe_reports_an_exit_with_its_stderr() {
        let e = probe(sh("echo boom >&2; exit 3"), Duration::from_secs(10)).unwrap_err();
        let e = format!("{e:#}");
        assert!(e.contains("exited") && e.contains("boom"), "{e}");
    }

    #[test]
    fn probe_times_out() {
        let e = probe(sh("sleep 5"), Duration::from_millis(200)).unwrap_err();
        assert!(format!("{e:#}").contains("timed out"));
    }
}

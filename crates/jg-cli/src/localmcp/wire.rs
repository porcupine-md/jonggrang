//! What the local bridge and the server's `jonggrang mcp-proxy` share: the
//! private runtime dir, the per-connection token, the stream handshake and
//! the tools allowlist applied to MCP JSON-RPC lines (docs/local-mcp.md).
//!
//! A stream to the bridge starts with one handshake line,
//! `{"token":"<64 hex>","name":"<server>"}`. A wrong token closes the
//! stream without a word; a right token gets `{"ok":true}` (then MCP
//! JSON-RPC, one message per line, both ways) or `{"ok":false,"error":…}`.
//!
//! A confirm stream (from the server's hook, jg-hook `localmcp`) carries
//! `"confirm": {agent, server, tool, args, task}` in its handshake: the
//! bridge asks its user (allow once, allow for the task, deny), answers one
//! line `{"ok":true,"answer":"once"|"task"|"deny"}` ([`confirm_reply`])
//! and closes. No answer within [`CONFIRM_SECS`]: the hook denies.
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

/// Longest handshake line read before giving up.
pub const MAX_HANDSHAKE: usize = 4096;

/// JSON-RPC error code for "the local MCP server is not reachable".
pub const NOT_CONNECTED_CODE: i64 = -32000;

/// The private runtime dir for local MCP forwarding on this machine:
/// `$XDG_RUNTIME_DIR/jonggrang/mcp`, else `~/.local/state/jonggrang/mcp`.
/// Created by its users with mode 0700.
/// The hook reads the same dir ([`jg_hook::localmcp::runtime_dir`]).
pub fn runtime_dir() -> Option<PathBuf> {
    jg_hook::localmcp::runtime_dir()
}

// The bridge (task t15) answers confirm streams with these.
#[allow(unused_imports)]
pub use jg_hook::localmcp::{confirm_reply, Answer, ConfirmRequest, CONFIRM_SECS};

/// Create `dir` (and its parents) and make it 0700.
pub fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write `data` to `path` with mode 0600 (temp file, then rename).
pub fn write_private(path: &std::path::Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            o.mode(0o600);
        }
        let mut f = o.open(&tmp)?;
        f.write_all(data)?;
    }
    std::fs::rename(&tmp, path)
}

/// `n` random bytes as lowercase hex (from the OS random source).
pub fn random_hex(n: usize) -> std::io::Result<String> {
    let mut buf = vec![0u8; n];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

/// A fresh connection token: 32 random bytes, hex.
// The local bridge's side, used by attach (task t15).
#[allow(dead_code)]
pub fn new_token() -> std::io::Result<String> {
    random_hex(32)
}

/// A token as [`new_token`] makes them.
pub fn valid_token(t: &str) -> bool {
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Equal, in time independent of where they differ.
// The local bridge's side, used by attach (task t15).
#[allow(dead_code)]
pub fn same_token(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The handshake line a proxy sends.
pub fn hello(token: &str, name: &str) -> String {
    format!("{}\n", json!({"token": token, "name": name}))
}

/// One line, at most `max` bytes (without the newline). `None`: EOF or too
/// long.
pub fn read_line_max(r: &mut impl BufRead, max: usize) -> Option<String> {
    let mut buf = Vec::new();
    let n = r.take(max as u64 + 1).read_until(b'\n', &mut buf).ok()?;
    if n == 0 || (buf.last() != Some(&b'\n') && buf.len() > max) {
        return None;
    }
    while matches!(buf.last(), Some(b'\n' | b'\r')) {
        buf.pop();
    }
    String::from_utf8(buf).ok()
}

/// What the bridge does with a handshake line.
#[derive(Debug, PartialEq, Eq)]
// The local bridge's side, used by attach (task t15).
#[allow(dead_code)]
pub enum Handshake {
    /// Right token, forwarded name: go.
    Accept(String),
    /// Right token, but the name is not forwarded: say so and close.
    Refuse(String),
    /// Right token, forwarded name, a confirm request: ask the user,
    /// answer with [`confirm_reply`] and close.
    Confirm(ConfirmRequest),
    /// Wrong or missing token, or garbage: close without a word.
    Drop,
}

/// Check a handshake line against the token and the forwarded names.
// The local bridge's side, used by attach (task t15).
#[allow(dead_code)]
pub fn check_hello(line: &str, token: &str, names: &[String]) -> Handshake {
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        return Handshake::Drop;
    };
    let Some(t) = v["token"].as_str() else {
        return Handshake::Drop;
    };
    if !same_token(t, token) {
        return Handshake::Drop;
    }
    let name = v["name"].as_str().unwrap_or_default();
    let forwarded = names.iter().any(|n| n == name);
    if let (true, Some(c)) = (forwarded, v.get("confirm").filter(|c| c.is_object())) {
        let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
        return Handshake::Confirm(ConfirmRequest {
            agent: s("agent"),
            server: name.to_string(),
            tool: s("tool"),
            args: s("args"),
            task: c["task"].as_str().map(str::to_string),
        });
    }
    if forwarded {
        Handshake::Accept(name.to_string())
    } else {
        Handshake::Refuse(format!(
            "local MCP {name:?} is not forwarded to this session"
        ))
    }
}

/// The bridge's answer to an accepted or refused handshake.
// The local bridge's side, used by attach (task t15).
#[allow(dead_code)]
pub fn reply(h: &Handshake) -> Option<String> {
    match h {
        Handshake::Accept(_) => Some(format!("{}\n", json!({"ok": true}))),
        // Answered once the user has: confirm_reply.
        Handshake::Confirm(_) => None,
        Handshake::Refuse(e) => Some(format!("{}\n", json!({"ok": false, "error": e}))),
        Handshake::Drop => None,
    }
}

/// A JSON-RPC error response for `id`.
pub fn error_line(id: &Value, code: i64, message: &str) -> String {
    format!(
        "{}\n",
        json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
    )
}

/// The message for a server whose user is not attached.
pub fn not_connected(name: &str) -> String {
    format!("local MCP {name} is not connected: the user who registered it is not attached")
}

/// A JSON-RPC id as a map key.
pub fn id_key(id: &Value) -> String {
    id.to_string()
}

/// The tools allowlist on one stream: refuses `tools/call` of other tools
/// and drops them from `tools/list` results. Empty allowlist: every tool.
#[derive(Debug, Default)]
pub struct ToolFilter {
    pub server: String,
    pub allowed: Vec<String>,
    lists: HashSet<String>,
}

impl ToolFilter {
    pub fn new(server: &str, allowed: &[String]) -> Self {
        ToolFilter {
            server: server.to_string(),
            allowed: allowed.to_vec(),
            lists: HashSet::new(),
        }
    }

    fn allows(&self, tool: &str) -> bool {
        self.allowed.is_empty() || self.allowed.iter().any(|t| t == tool)
    }

    /// A line from the agent's side. `Err(response)`: answer this instead
    /// of forwarding it.
    ///
    /// Only a single JSON object passes: a JSON-RPC batch (an array) would
    /// carry `tools/call`s past the allowlist to servers that still accept
    /// batches, and a line that is not JSON is never forwarded either.
    pub fn request(&mut self, line: &str) -> Result<(), String> {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            return Err(error_line(
                &Value::Null,
                -32700,
                &format!(
                    "parse error: local MCP {} takes one JSON-RPC object per line",
                    self.server
                ),
            ));
        };
        if v.is_array() {
            return Err(error_line(
                &Value::Null,
                -32600,
                "batch requests are not supported by local MCP",
            ));
        }
        if !v.is_object() {
            return Err(error_line(
                &Value::Null,
                -32600,
                "invalid request: not a JSON-RPC object",
            ));
        }
        match v["method"].as_str() {
            Some("tools/list") if !v["id"].is_null() => {
                self.lists.insert(id_key(&v["id"]));
                Ok(())
            }
            Some("tools/call") => {
                let tool = v["params"]["name"].as_str().unwrap_or_default();
                if self.allows(tool) {
                    Ok(())
                } else {
                    Err(error_line(
                        &v["id"],
                        -32602,
                        &format!(
                            "tool {tool:?} of local MCP {} is not allowed (its tools allowlist)",
                            self.server
                        ),
                    ))
                }
            }
            _ => Ok(()),
        }
    }

    /// A line from the MCP server's side, with tools outside the allowlist
    /// dropped from a `tools/list` result. `None`: drop the line, because it
    /// is not a single JSON object (a batch, or not JSON at all) and so
    /// could not be filtered.
    pub fn response(&mut self, line: &str) -> Option<String> {
        let mut v = serde_json::from_str::<Value>(line).ok()?;
        if !v.is_object() {
            return None;
        }
        if self.allowed.is_empty() || !self.lists.remove(&id_key(&v["id"])) {
            return Some(line.to_string());
        }
        let allowed = self.allowed.clone();
        if let Some(tools) = v["result"]["tools"].as_array_mut() {
            tools.retain(|t| {
                t["name"]
                    .as_str()
                    .is_some_and(|n| allowed.iter().any(|a| a == n))
            });
        }
        Some(v.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok() -> String {
        "ab".repeat(32)
    }

    #[test]
    fn handshake_accepts_refuses_and_drops() {
        let names = vec!["github".to_string()];
        let ok = check_hello(hello(&tok(), "github").trim(), &tok(), &names);
        assert_eq!(ok, Handshake::Accept("github".into()));
        assert!(reply(&ok).unwrap().contains("\"ok\":true"));
        let other = check_hello(hello(&tok(), "docs").trim(), &tok(), &names);
        assert!(matches!(other, Handshake::Refuse(_)));
        assert!(reply(&other).unwrap().contains("not forwarded"));
        let wrong = check_hello(hello(&"cd".repeat(32), "github").trim(), &tok(), &names);
        assert_eq!(wrong, Handshake::Drop);
        assert_eq!(reply(&wrong), None);
        assert_eq!(
            check_hello(r#"{"name":"github"}"#, &tok(), &names),
            Handshake::Drop
        );
        assert_eq!(check_hello("garbage", &tok(), &names), Handshake::Drop);
        assert_eq!(
            check_hello(hello("ab", "github").trim(), &tok(), &names),
            Handshake::Drop
        );
    }

    #[test]
    fn confirm_handshake_round_trips() {
        let names = vec!["chrome".to_string()];
        let req = ConfirmRequest {
            agent: "worker-1".into(),
            server: "chrome".into(),
            tool: "navigate".into(),
            args: r#"{"url":"https://x"}"#.into(),
            task: Some("t1".into()),
        };
        let line = jg_hook::localmcp::confirm_hello(&tok(), &req);
        assert_eq!(
            check_hello(line.trim(), &tok(), &names),
            Handshake::Confirm(req.clone())
        );
        // Wrong token or an unforwarded name never reach the user.
        let wrong = jg_hook::localmcp::confirm_hello(&"cd".repeat(32), &req);
        assert_eq!(check_hello(wrong.trim(), &tok(), &names), Handshake::Drop);
        assert!(matches!(
            check_hello(line.trim(), &tok(), &[]),
            Handshake::Refuse(_)
        ));
        assert_eq!(
            jg_hook::localmcp::parse_reply(&confirm_reply(Answer::Task)),
            Ok(Answer::Task)
        );
    }

    #[test]
    fn tokens_are_random_hex() {
        let a = new_token().unwrap();
        let b = new_token().unwrap();
        assert!(valid_token(&a) && valid_token(&b));
        assert_ne!(a, b);
        assert!(!valid_token("xyz"));
        assert!(same_token(&a, &a.clone()));
        assert!(!same_token(&a, &b));
    }

    #[test]
    fn read_line_is_bounded() {
        let mut r = std::io::Cursor::new(b"hi\nthere".to_vec());
        assert_eq!(read_line_max(&mut r, 10).as_deref(), Some("hi"));
        let mut long = std::io::Cursor::new(vec![b'x'; 100]);
        assert_eq!(read_line_max(&mut long, 10), None);
        let mut empty = std::io::Cursor::new(Vec::new());
        assert_eq!(read_line_max(&mut empty, 10), None);
    }

    #[test]
    fn filter_applies_the_allowlist() {
        let mut f = ToolFilter::new("gh", &["echo".to_string()]);
        let call = |t: &str| {
            json!({"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":t}}).to_string()
        };
        assert!(f.request(&call("echo")).is_ok());
        let refused = f.request(&call("env")).unwrap_err();
        assert!(refused.contains("not allowed") && refused.contains("\"id\":7"));
        f.request(r#"{"jsonrpc":"2.0","id":"l1","method":"tools/list"}"#)
            .unwrap();
        let out = f.response(
            r#"{"jsonrpc":"2.0","id":"l1","result":{"tools":[{"name":"echo"},{"name":"env"}]}}"#,
        );
        let out = out.unwrap();
        assert!(out.contains("echo") && !out.contains("\"env\""), "{out}");
        // Only the tools/list response is touched.
        let other = r#"{"jsonrpc":"2.0","id":3,"result":{"tools":[{"name":"env"}]}}"#;
        assert_eq!(f.response(other).as_deref(), Some(other));
        let mut all = ToolFilter::new("gh", &[]);
        assert!(all.request(&call("env")).is_ok());
    }

    #[test]
    fn filter_refuses_batches_and_non_objects() {
        let mut f = ToolFilter::new("gh", &["echo".to_string()]);
        let batch = r#"[{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"env"}}]"#;
        let refused = f.request(batch).unwrap_err();
        let v: Value = serde_json::from_str(refused.trim()).unwrap();
        assert_eq!(v["id"], Value::Null);
        assert_eq!(v["error"]["code"], -32600);
        assert!(v["error"]["message"].as_str().unwrap().contains("batch"));
        // Even with no allowlist a batch never passes.
        let mut all = ToolFilter::new("gh", &[]);
        assert!(all.request(batch).is_err());
        assert!(all.request("not json").unwrap_err().contains("-32700"));
        assert!(all.request("42").is_err());
        // A batched or non-JSON answer is dropped, not passed unfiltered.
        f.request(r#"{"jsonrpc":"2.0","id":"l1","method":"tools/list"}"#)
            .unwrap();
        let batched = r#"[{"jsonrpc":"2.0","id":"l1","result":{"tools":[{"name":"env"}]}}]"#;
        assert_eq!(f.response(batched), None);
        assert_eq!(all.response(batched), None);
        assert_eq!(all.response("log noise"), None);
    }
}

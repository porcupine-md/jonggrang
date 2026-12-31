//! The operator stream: MCP JSON-RPC 2.0, one message per line both ways
//! (docs/operator-mcp.md for the tools). These are the messages a client
//! sends and reads; pair them with [`crate::frame::to_line`] and
//! [`crate::frame::from_line`].

use alloc::string::String;
use alloc::vec::Vec;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// MCP protocol versions a client may offer in `initialize`, newest first.
pub const MCP_VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

/// The operator tools the SDKs wrap (any other tool works through
/// `tools/call` too; `tools/list` shows what this device's mode lists).
pub mod tools {
    /// Projects in scope.
    pub const PROJECTS_LIST: &str = "projects_list";
    /// candi sessions.
    pub const SESSION_LIST: &str = "session_list";
    /// A project's board summary.
    pub const TEAM_STATUS: &str = "team_status";
    /// Tasks, optionally by status.
    pub const TASK_LIST: &str = "task_list";
    /// One task.
    pub const TASK_GET: &str = "task_get";
    /// Add a task.
    pub const TASK_ADD: &str = "task_add";
    /// Cancel a task.
    pub const TASK_CANCEL: &str = "task_cancel";
    /// Approve a task in review.
    pub const REVIEW_APPROVE: &str = "review_approve";
    /// Send a task back.
    pub const REVIEW_REJECT: &str = "review_reject";
    /// candi workspaces.
    pub const WORKSPACE_LIST: &str = "workspace_list";
    /// candi tabs.
    pub const TAB_LIST: &str = "tab_list";
    /// candi panes.
    pub const PANE_LIST: &str = "pane_list";
    /// A pane's screen.
    pub const PANE_READ: &str = "pane_read";
    /// Type text into a pane.
    pub const PANE_SEND: &str = "pane_send";
    /// Send keys to a pane.
    pub const PANE_KEYS: &str = "pane_keys";
    /// A task's diff.
    pub const DIFF: &str = "diff";
    /// Read a project file.
    pub const FILES_READ: &str = "files_read";
    /// Long-poll the event log from a cursor.
    pub const EVENTS_WAIT: &str = "events_wait";
}

/// A request (with an `id`) or a notification (without).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Request {
    /// Always `"2.0"`.
    pub jsonrpc: String,
    /// The request id; `None` for a notification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    /// `initialize`, `tools/call`, ...
    pub method: String,
    /// The parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl Request {
    /// A request.
    pub fn new(id: u64, method: &str, params: Value) -> Self {
        Request {
            jsonrpc: "2.0".into(),
            id: Some(id),
            method: method.into(),
            params: Some(params),
        }
    }

    /// A notification (no reply).
    pub fn notification(method: &str, params: Value) -> Self {
        Request {
            jsonrpc: "2.0".into(),
            id: None,
            method: method.into(),
            params: Some(params),
        }
    }

    /// `initialize`, offering the newest of [`MCP_VERSIONS`].
    pub fn initialize(id: u64, client_name: &str, client_version: &str) -> Self {
        Request::new(
            id,
            "initialize",
            json!({
                "protocolVersion": MCP_VERSIONS[0],
                "capabilities": {},
                "clientInfo": {"name": client_name, "version": client_version},
            }),
        )
    }

    /// `notifications/initialized`, sent once after the `initialize` reply.
    pub fn initialized() -> Self {
        Request::notification("notifications/initialized", json!({}))
    }

    /// `tools/call`.
    pub fn tool_call(id: u64, tool: &str, arguments: Value) -> Self {
        Request::new(
            id,
            "tools/call",
            json!({"name": tool, "arguments": arguments}),
        )
    }

    /// `tools/list`.
    pub fn tools_list(id: u64) -> Self {
        Request::new(id, "tools/list", json!({}))
    }

    /// `ping`.
    pub fn ping(id: u64) -> Self {
        Request::new(id, "ping", json!({}))
    }
}

/// A JSON-RPC error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RpcError {
    /// The error code.
    pub code: i64,
    /// The message.
    #[serde(default)]
    pub message: String,
    /// Extra data.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Any message the operator server sends.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    /// The request id this answers, or a server request's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    /// Set on a server request or notification (the operator server sends
    /// `notifications/jonggrang/confirm_pending`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    /// A notification's parameters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
    /// A success.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    /// A failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

impl Message {
    /// The id of the request this answers, when it is a response.
    pub fn response_id(&self) -> Option<u64> {
        if self.method.is_some() {
            return None;
        }
        self.id.as_ref().and_then(Value::as_u64)
    }

    /// The response's outcome: the `result` (`null` when absent) or the error.
    pub fn into_result(self) -> Result<Value, RpcError> {
        match self.error {
            Some(e) => Err(e),
            None => Ok(self.result.unwrap_or(Value::Null)),
        }
    }
}

/// One part of a tool result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Content {
    /// `text` for every operator tool.
    #[serde(rename = "type")]
    pub kind: String,
    /// The text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// A `tools/call` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolResult {
    /// The parts (operator tools return one text part).
    #[serde(default)]
    pub content: Vec<Content>,
    /// A refusal (write tool in read-only mode, denied confirm, project out
    /// of scope): the reason is the text.
    #[serde(default, rename = "isError")]
    pub is_error: bool,
}

impl ToolResult {
    /// The text parts joined with `\n`.
    pub fn text(&self) -> String {
        let mut out = String::new();
        for t in self.content.iter().filter_map(|c| c.text.as_deref()) {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(t);
        }
        out
    }

    /// The text parsed as JSON (operator tools answer with a JSON
    /// document), or a JSON string when it is not JSON.
    pub fn json(&self) -> Value {
        let text = self.text();
        serde_json::from_str(&text).unwrap_or(Value::String(text))
    }
}

/// The negotiated version in an `initialize` result, when this client speaks it.
pub fn negotiated_version(init: &Value) -> Option<&str> {
    let v = init.get("protocolVersion")?.as_str()?;
    MCP_VERSIONS.contains(&v).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{from_line, to_line};

    #[test]
    fn requests_encode() {
        let line = to_line(&Request::tool_call(3, tools::TEAM_STATUS, json!({}))).unwrap();
        assert_eq!(
            line,
            b"{\"jsonrpc\":\"2.0\",\"id\":3,\"method\":\"tools/call\",\"params\":{\"arguments\":{},\"name\":\"team_status\"}}\n"
        );
        let line = to_line(&Request::initialized()).unwrap();
        assert_eq!(
            line,
            b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\",\"params\":{}}\n"
        );
        let init = Request::initialize(1, "esp32", "0.1");
        let back: Request = from_line(&to_line(&init).unwrap()).unwrap();
        assert_eq!(back, init);
    }

    #[test]
    fn responses_decode() {
        let m: Message = from_line(
            br#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"{\"ok\":1}"}],"isError":false}}"#,
        )
        .unwrap();
        assert_eq!(m.response_id(), Some(3));
        let r: ToolResult = serde_json::from_value(m.into_result().unwrap()).unwrap();
        assert!(!r.is_error);
        assert_eq!(r.json()["ok"], 1);

        let m: Message =
            from_line(br#"{"jsonrpc":"2.0","id":4,"error":{"code":-32601,"message":"no"}}"#)
                .unwrap();
        assert_eq!(m.clone().into_result().unwrap_err().code, -32601);
        let n: Message = from_line(br#"{"jsonrpc":"2.0","method":"x","id":9}"#).unwrap();
        assert_eq!(n.response_id(), None);

        let refusal = ToolResult {
            content: alloc::vec![Content {
                kind: "text".into(),
                text: Some("runs in read-only mode".into()),
            }],
            is_error: true,
        };
        assert_eq!(
            refusal.json(),
            Value::String("runs in read-only mode".into())
        );
        assert_eq!(
            negotiated_version(&json!({"protocolVersion": "2025-03-26"})),
            Some("2025-03-26")
        );
        assert_eq!(
            negotiated_version(&json!({"protocolVersion": "1999"})),
            None
        );
    }
}

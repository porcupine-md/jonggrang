//! `jonggrang __fake-mcp [--tools a,b]`: a tiny stdio MCP server for tests
//! and e2e only (hidden from `--help`). Tools echo their arguments back;
//! `env` returns the value of the variable named by its `name` argument.
use serde_json::{json, Value};
use std::io::{BufRead, Write};

/// Answer one JSON-RPC message; `None` for notifications.
pub fn answer(msg: &Value, tools: &[String]) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").cloned()
                .unwrap_or_else(|| json!(super::probe::PROTOCOL)),
            "capabilities": {"tools": {}},
            "serverInfo": {"name": "jonggrang-fake-mcp", "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({
            "tools": tools.iter().map(|t| json!({
                "name": t,
                "description": format!("fake tool {t}"),
                "inputSchema": {"type": "object"},
            })).collect::<Vec<_>>(),
        }),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if !tools.iter().any(|t| t == name) {
                return Some(json!({"jsonrpc": "2.0", "id": id,
                    "error": {"code": -32602, "message": format!("unknown tool {name}")}}));
            }
            let text = if name == "env" {
                let var = args.get("name").and_then(Value::as_str).unwrap_or("");
                std::env::var(var).unwrap_or_default()
            } else {
                format!("{name} {args}")
            };
            json!({"content": [{"type": "text", "text": text}]})
        }
        _ => {
            return Some(json!({"jsonrpc": "2.0", "id": id,
                "error": {"code": -32601, "message": format!("method not found: {method}")}}))
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

/// Serve stdin/stdout until stdin closes.
pub fn run(tools: Vec<String>) -> anyhow::Result<i32> {
    let tools = if tools.is_empty() {
        vec!["echo".to_string(), "env".to_string()]
    } else {
        tools
    };
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if let Some(reply) = answer(&msg, &tools) {
            writeln!(out, "{reply}")?;
            out.flush()?;
        }
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_answers_requests_not_notifications() {
        let tools = vec!["echo".to_string()];
        assert!(answer(
            &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            &tools
        )
        .is_none());
        let r = answer(
            &json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}),
            &tools,
        )
        .unwrap();
        assert_eq!(r["result"]["serverInfo"]["name"], "jonggrang-fake-mcp");
        let r = answer(&json!({"id":2,"method":"tools/list"}), &tools).unwrap();
        assert_eq!(r["result"]["tools"][0]["name"], "echo");
        let r = answer(
            &json!({"id":3,"method":"tools/call","params":{"name":"echo","arguments":{"x":1}}}),
            &tools,
        )
        .unwrap();
        assert_eq!(r["result"]["content"][0]["text"], "echo {\"x\":1}");
        let r = answer(
            &json!({"id":4,"method":"tools/call","params":{"name":"nope"}}),
            &tools,
        )
        .unwrap();
        assert!(r.get("error").is_some());
        let r = answer(&json!({"id":5,"method":"bogus"}), &tools).unwrap();
        assert_eq!(r["error"]["code"], -32601);
    }
}

//! Pi's `jg_agent_add` takes the same parameters as the MCP `agent_add`
//! (model, effort, profile, save, …) plus `spec`, and maps each to its
//! `jonggrang agent add` flag.
use jg_hook::pi_extension_source;
use std::collections::BTreeSet;
use std::path::Path;

/// The `agent_add` block of the generated Pi extension, up to the next tool.
fn pi_agent_add(src: &str) -> &str {
    let start = src.find("\"agent_add\",").expect("agent_add tool present");
    let rest = &src[start..];
    let end = rest.find("cliTool(").unwrap_or(rest.len());
    &rest[..end]
}

/// Keys of the first `Type.Object({ … })` in `block`: lines `name: Type.…`.
fn pi_params(block: &str) -> BTreeSet<String> {
    let start = block.find("Type.Object({").expect("params object");
    let body = &block[start..];
    let end = body.find("\n    }),").expect("end of params object");
    body[..end]
        .lines()
        .filter_map(|l| {
            let (k, v) = l.trim().split_once(':')?;
            (v.trim_start().starts_with("Type.")
                && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
            .then(|| k.to_string())
        })
        .collect()
}

/// Keys of the MCP `agent_add` schema in jg-mcp's source (`"key": {` lines
/// of its `json!({ … })` properties).
fn mcp_params() -> BTreeSet<String> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../jg-mcp/src/tools_agent.rs");
    let src = std::fs::read_to_string(&path).expect("read tools_agent.rs");
    let start = src.find("\"agent_add\",").expect("mcp agent_add");
    let rest = &src[start..];
    let body = &rest[rest.find("json!({").expect("schema")..];
    let end = body.find("\n            }),").expect("end of schema");
    body[..end]
        .lines()
        .filter_map(|l| {
            let l = l.trim().strip_prefix('"')?;
            let (k, v) = l.split_once('"')?;
            v.trim_start().starts_with(": {").then(|| k.to_string())
        })
        .collect()
}

#[test]
fn pi_agent_add_params_match_mcp() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let pi = pi_params(pi_agent_add(&src));
    let mcp = mcp_params();
    for k in [
        "role", "harness", "model", "effort", "profile", "focus", "name", "tab", "save", "fresh",
    ] {
        assert!(mcp.contains(k), "mcp agent_add lacks {k}: {mcp:?}");
    }
    let mut want = mcp.clone();
    want.insert("spec".into()); // CLI-only (`agent add --spec`), offered to pi too
    assert_eq!(pi, want, "pi jg_agent_add params vs MCP agent_add (+spec)");
}

#[test]
fn pi_agent_add_maps_new_params_to_cli_flags() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let b = pi_agent_add(&src);
    for k in ["model", "effort", "profile", "spec", "focus", "placement"] {
        assert!(b.contains(&format!("opt(\"{k}\")")), "{k} not passed: {b}");
    }
    assert!(b.contains("`--${k}=${String(p[k])}`"), "{b}");
    assert!(b.contains("[\"--save\"]"), "{b}");
    assert!(
        b.contains("pass spec, or harness/model/effort, not both"),
        "{b}"
    );
}

/// Pi's `jg_agent_place` takes the MCP `agent_place` parameters and runs
/// `jonggrang agent place`.
#[test]
fn pi_agent_place_matches_mcp() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let start = src
        .find("\"agent_place\",")
        .expect("agent_place tool present");
    let rest = &src[start..];
    let block = &rest[..rest.find("cliTool(").unwrap_or(rest.len())];
    let pi = pi_params(block);
    let want: BTreeSet<String> = ["agents", "to", "tab", "layout", "save"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(pi, want);
    let mcp = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../jg-mcp/src/tools_agent.rs"),
    )
    .unwrap();
    for k in &want {
        assert!(
            mcp.contains(&format!("\"{k}\": {{")),
            "mcp agent_place lacks {k}"
        );
    }
    assert!(block.contains("\"agent\", \"place\""), "{block}");
    assert!(block.contains("\"--json\", \"--\", ...agents"), "{block}");
}

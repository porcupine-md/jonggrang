use jg_hook::pi_extension_source;
use std::path::Path;

/// The `agent_add` block of the generated Pi extension, up to the next tool.
fn agent_add_block(src: &str) -> &str {
    let start = src.find("\"agent_add\",").expect("agent_add tool present");
    let rest = &src[start..];
    let end = rest.find("cliTool(").unwrap_or(rest.len());
    &rest[..end]
}

#[test]
fn pi_agent_add_has_no_claude_default_harness() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let b = agent_add_block(&src);
    assert!(!b.contains("p.harness ?? \"claude\""), "{b}");
    assert!(b.contains("...(p.harness ? [`--harness="), "{b}");
}

#[test]
fn pi_agent_add_offers_fresh_and_describes_reuse() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let b = agent_add_block(&src);
    assert!(b.contains("fresh: Type.Optional(Type.Boolean("), "{b}");
    assert!(b.contains("[\"--fresh\"]"), "{b}");
    assert!(b.contains("reuses a gone agent"), "{b}");
}

/// Names of the tools the extension registers (`cliTool("x"` / `mcpTool("x"`),
/// without the `jg_` prefix Pi adds.
fn registered(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for marker in ["cliTool(", "mcpTool("] {
        for (i, _) in src.match_indices(marker) {
            let rest = src[i + marker.len()..].trim_start();
            if let Some(r) = rest.strip_prefix('"') {
                if let Some(end) = r.find('"') {
                    out.push(r[..end].to_string());
                }
            }
        }
    }
    out
}

/// Every tool the reviewer flow names (kickoff, review prompt, review_next's
/// answer: `jonggrang diff`) and the lease tools the hooks suggest exist in
/// the Pi extension, so a pi agent can be a reviewer.
#[test]
fn pi_extension_has_the_reviewer_and_lease_tools() {
    let src = pi_extension_source(Path::new("jonggrang"));
    let have = registered(&src);
    let tools = jg_hook::harness::tools_of("pi");
    for name in [
        "review_next",
        "review_approve",
        "review_reject",
        "diff",
        "lease_request",
        "lease_release",
        "lease_requests",
        "lease_list",
        "lease_extend",
        "task_next",
        "task_done",
        "task_wait",
        "link_send",
        "link_inbox",
    ] {
        assert!(have.iter().any(|h| h == name), "{name} missing: {have:?}");
        assert_eq!(tools.hint_name(name), format!("jg_{name}"));
    }
    assert!(tools.has_lease_request());
    // Review and lease tools go through `jonggrang mcp`, as Claude's do.
    assert!(src.contains("runBin([\"mcp\"]"), "mcp transport");
    for n in [
        "review_next",
        "review_approve",
        "review_reject",
        "lease_request",
    ] {
        assert!(src.contains(&format!("mcpTool(\"{n}\"")), "{n} via mcp");
    }
    // No tool is registered twice (Pi refuses to load duplicate names).
    let mut sorted = have.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), have.len(), "{have:?}");
}

/// Pi's review tools take the review lane like the MCP ones do.
#[test]
fn pi_review_tools_take_the_lane() {
    let src = pi_extension_source(Path::new("jonggrang"));
    for n in ["review_approve", "review_reject"] {
        let start = src.find(&format!("mcpTool(\"{n}\"")).expect(n);
        let block = &src[start..];
        let block = &block[..block.find("}));").expect("end of params")];
        assert!(block.contains("\n    lane,"), "{n}: {block}");
    }
    assert!(src.contains("const lane = Type.Optional("), "lane param");
    let mcp = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../jg-mcp/src/tools_review.rs"),
    )
    .unwrap();
    assert_eq!(mcp.matches("\"lane\": {\"type\": \"string\"").count(), 2);
}

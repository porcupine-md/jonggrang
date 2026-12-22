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

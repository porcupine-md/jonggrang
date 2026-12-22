//! `jonggrang skill [topic] [--list]`: the agents' playbook, embedded in the
//! binary (never installed into projects). Agents are told to read it first:
//! by the system prompt `up` appends, the session-start hook, the kickoff and
//! the MCP server instructions.
use anyhow::bail;
use serde_json::{json, Value};

/// The main playbook.
pub const SKILL: &str = include_str!("../assets/skill/SKILL.md");

/// (topic, one-line summary, text). `tools` is generated (see [`tools_md`]).
const TOPICS: &[(&str, &str, &str)] = &[
    (
        "tools",
        "every tool with its parameters, Claude (MCP) and Pi names",
        "",
    ),
    (
        "hooks",
        "every hook policy and the exact block messages",
        include_str!("../assets/skill/hooks.md"),
    ),
    (
        "cli",
        "jonggrang CLI commands useful to agents",
        include_str!("../assets/skill/cli.md"),
    ),
    (
        "lead",
        "the lead role: planning tasks, handling board updates",
        include_str!("../assets/skill/lead.md"),
    ),
    (
        "memory",
        "project memory: reading, writing, good learnings",
        include_str!("../assets/skill/memory.md"),
    ),
];

/// Pi tool names (without `jg_`) as the Pi extension registers them.
pub fn pi_tools() -> Vec<String> {
    let src = jg_hook::PI_EXTENSION_TS;
    let mut out = Vec::new();
    let mut rest = src;
    while let Some(i) = rest.find("cliTool(") {
        rest = &rest[i + "cliTool(".len()..];
        let r = rest.trim_start();
        if let Some(r) = r.strip_prefix('"') {
            if let Some(end) = r.find('"') {
                out.push(r[..end].to_string());
            }
        }
    }
    out
}

/// What a Pi agent uses for an MCP tool the extension does not register.
fn pi_fallback(tool: &str) -> &'static str {
    match tool {
        "task_get" => "`jonggrang task get <id>`",
        "task_list" => "`jonggrang task list [--status S]`",
        "task_add" => "`jonggrang task add --title … --paths a,b --deps t1 --accept \"…\"` (lead)",
        "lease_list" => "`jonggrang lease list`",
        "lease_extend" => "none: editing a free file extends your lease automatically",
        "heartbeat" => "none: the Pi extension reports context use itself",
        "agent_restart" => "`jonggrang agent restart <agent>` (lead)",
        "agent_forget" => "`jonggrang agent forget <agent>` / `jonggrang agent prune` (lead)",
        "agent_hide" => "`jonggrang agent hide <agent>` (lead)",
        "agent_show" => "`jonggrang agent show <agent>` (lead)",
        "lease_request" | "lease_release" | "lease_requests" => {
            "none yet: ask the holder with `jg_link_send`"
        }
        "task_split" | "task_handoff" => "none yet: tell the lead with `jg_link_send`",
        "review_next" | "review_approve" | "review_reject" => {
            "none yet: reviewers run as Claude agents"
        }
        _ => "`jonggrang --help`",
    }
}

fn param_line(name: &str, schema: &Value, required: bool) -> String {
    let ty = match schema.get("type").and_then(Value::as_str) {
        Some("array") => {
            let inner = schema
                .pointer("/items/type")
                .and_then(Value::as_str)
                .unwrap_or("any");
            format!("{inner}[]")
        }
        Some(t) => t.to_string(),
        None => "any".into(),
    };
    let en = schema
        .get("enum")
        .and_then(Value::as_array)
        .map(|e| {
            let v: Vec<&str> = e.iter().filter_map(Value::as_str).collect();
            format!(" ({})", v.join(" | "))
        })
        .unwrap_or_default();
    let desc = schema
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let req = if required { ", required" } else { "" };
    format!("- `{name}` ({ty}{req}){en}: {desc}")
}

/// The `tools` topic, rendered from the MCP tool definitions and the Pi
/// extension, so it cannot drift from the code.
/// How each available harness calls MCP tool `name`, harnesses with the
/// same answer grouped: "claude, codex: `mcp__jonggrang__x` · pi: `jg_x`".
/// Extension harnesses lack some tools ([`pi_tools`] lists the extension's);
/// for those the CLI alternative is given.
fn tool_names(name: &str, ext_tools: &[String]) -> String {
    let mut groups: Vec<(String, Vec<&str>)> = Vec::new();
    for spec in jg_hook::harness::ALL.iter().filter(|s| s.available) {
        let prefix = spec.tools.prefix();
        let shown = if spec.tools.via_mcp() || ext_tools.iter().any(|p| p == name) {
            format!("`{prefix}{name}`")
        } else {
            pi_fallback(name).to_string()
        };
        match groups.iter_mut().find(|(s, _)| *s == shown) {
            Some((_, kinds)) => kinds.push(spec.name),
            None => groups.push((shown, vec![spec.name])),
        }
    }
    groups
        .iter()
        .map(|(shown, kinds)| format!("{}: {shown}", kinds.join(", ")))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub fn tools_md() -> String {
    let ext_tools = pi_tools();
    let mut s = String::from("# jonggrang tools\n\n");
    for spec in jg_hook::harness::ALL.iter().filter(|s| s.available) {
        let p = spec.tools.prefix();
        s.push_str(&if spec.tools.via_mcp() {
            format!("- {}: MCP tools, called `{p}<name>`.\n", spec.name)
        } else {
            format!(
                "- {}: `{p}<name>` tools (same parameters; they run the jonggrang CLI). \
                 Where it has no tool, the alternative is given.\n",
                spec.name
            )
        });
    }
    for t in jg_mcp::tool_defs() {
        let name = t["name"].as_str().unwrap_or("?");
        s.push_str(&format!(
            "\n## `{name}`\n\n{}\n\n{}\n",
            tool_names(name, &ext_tools),
            t["description"].as_str().unwrap_or("")
        ));
        let required: Vec<&str> = t
            .pointer("/inputSchema/required")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let props = t
            .pointer("/inputSchema/properties")
            .and_then(Value::as_object);
        match props {
            Some(p) if !p.is_empty() => {
                s.push('\n');
                for (k, v) in p {
                    s.push_str(&param_line(k, v, required.contains(&k.as_str())));
                    s.push('\n');
                    if k == "learnings" {
                        if let Some(items) =
                            v.pointer("/items/properties").and_then(Value::as_object)
                        {
                            let req: Vec<&str> = v
                                .pointer("/items/required")
                                .and_then(Value::as_array)
                                .map(|a| a.iter().filter_map(Value::as_str).collect())
                                .unwrap_or_default();
                            for (ik, iv) in items {
                                s.push_str("  ");
                                s.push_str(&param_line(ik, iv, req.contains(&ik.as_str())));
                                s.push('\n');
                            }
                        }
                    }
                }
            }
            _ => s.push_str("\nNo parameters.\n"),
        }
    }
    // An extension tool with no MCP counterpart would be listed here.
    let mcp: Vec<String> = jg_mcp::tool_defs()
        .iter()
        .filter_map(|t| t["name"].as_str().map(str::to_string))
        .collect();
    for spec in jg_hook::harness::ALL
        .iter()
        .filter(|s| s.available && !s.tools.via_mcp())
    {
        for p in ext_tools.iter().filter(|p| !mcp.contains(p)) {
            s.push_str(&format!(
                "\n## `{}{p}` ({} only)\n",
                spec.tools.prefix(),
                spec.name
            ));
        }
    }
    s
}

/// The text for `topic` (None = the main playbook).
pub fn text(topic: Option<&str>) -> anyhow::Result<String> {
    let Some(t) = topic else {
        return Ok(SKILL.to_string());
    };
    let t = t.trim().trim_end_matches(".md").to_lowercase();
    if t == "skill" || t == "main" {
        return Ok(SKILL.to_string());
    }
    if t == "tools" {
        return Ok(tools_md());
    }
    match TOPICS.iter().find(|(n, _, _)| *n == t) {
        Some((_, _, body)) => Ok(body.to_string()),
        None => bail!(
            "unknown skill topic {t:?}; topics: {}",
            TOPICS.iter().map(|t| t.0).collect::<Vec<_>>().join(", ")
        ),
    }
}

/// A short "who you are" header when run by a managed agent.
fn header() -> Option<String> {
    let agent = std::env::var("JG_AGENT").ok().filter(|s| !s.is_empty())?;
    let role = std::env::var("JG_ROLE").unwrap_or_else(|_| "worker".into());
    let kind = std::env::var("JG_KIND").unwrap_or_default();
    let names = jg_hook::harness::get(&kind)
        .filter(|s| s.available)
        .map(|s| s.skill_note)
        .unwrap_or("");
    let lead = if role == "lead" {
        " Read the Lead section, then `jonggrang skill lead`."
    } else {
        ""
    };
    Some(format!(
        "> You are `{agent}` (role `{role}`).{names}{lead}\n\n"
    ))
}

pub fn run(topic: Option<&str>, list: bool, json: bool) -> anyhow::Result<i32> {
    if list {
        if json {
            let v: Vec<Value> = TOPICS
                .iter()
                .map(|(n, d, _)| json!({"topic": n, "about": d}))
                .collect();
            crate::task::print_json(&v);
        } else {
            println!("jonggrang skill            the playbook (read this first)");
            for (n, d, _) in TOPICS {
                println!("jonggrang skill {n:<10} {d}");
            }
        }
        return Ok(0);
    }
    let body = text(topic)?;
    if json {
        crate::task::print_json(&json!({"topic": topic.unwrap_or("skill"), "text": body}));
        return Ok(0);
    }
    let mut out = String::new();
    if topic.is_none() {
        if let Some(h) = header() {
            out.push_str(&h);
        }
    }
    out.push_str(&body);
    let bin = jg_hook::hook_bin().ok();
    if let Some(b) = bin.filter(|b| b.components().count() > 1) {
        // Not on PATH: the text says `jonggrang`; say what to run instead.
        out.push_str(&format!(
            "\n(Here `jonggrang` is not on PATH: run `{}` wherever this text says `jonggrang`.)\n",
            b.display()
        ));
    }
    print!("{out}");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn all_texts() -> Vec<(String, String)> {
        let mut v = vec![("skill".to_string(), SKILL.to_string())];
        for (n, _, _) in TOPICS {
            v.push((n.to_string(), text(Some(n)).unwrap()));
        }
        v
    }

    /// The tools topic is built from the harness registry: every available
    /// harness is introduced and named on each tool with its own prefix.
    #[test]
    fn tools_topic_names_every_harness() {
        let tools = tools_md();
        for spec in jg_hook::harness::ALL.iter().filter(|s| s.available) {
            assert!(tools.contains(&format!("- {}: ", spec.name)), "{}", spec.name);
            if spec.tools.via_mcp() {
                assert!(
                    tools.contains(&format!("`{}task_next`", spec.tools.prefix())),
                    "{}",
                    spec.name
                );
            }
        }
        assert!(!tools.contains("Claude Code:"), "no hard-coded harness intro");
    }

    /// Every MCP tool and every Pi `jg_` tool is in the main playbook (its
    /// tool table) and in the tools topic, so neither can rot silently.
    #[test]
    fn every_tool_is_documented() {
        let tools = tools_md();
        let pi = pi_tools();
        assert!(pi.len() >= 11, "parsed Pi tools: {pi:?}");
        for t in jg_mcp::tool_defs() {
            let n = t["name"].as_str().unwrap();
            assert!(
                SKILL.contains(&format!("`{n}`")),
                "SKILL.md misses MCP tool {n}"
            );
            assert!(
                tools.contains(&format!("## `{n}`")),
                "tools topic misses {n}"
            );
            for p in t["inputSchema"]["properties"].as_object().unwrap().keys() {
                assert!(
                    tools.contains(&format!("`{p}`")),
                    "tools topic misses {n}.{p}"
                );
            }
        }
        for p in &pi {
            assert!(
                SKILL.contains(&format!("`jg_{p}`")),
                "SKILL.md misses Pi tool jg_{p}"
            );
            assert!(
                tools.contains(&format!("`jg_{p}`")),
                "tools topic misses jg_{p}"
            );
        }
    }

    /// Every `jonggrang …` command quoted in the playbook parses with the
    /// real CLI (placeholders like `tN` or `…` are plain values to clap).
    #[test]
    fn quoted_commands_exist() {
        let mut n = 0;
        for (topic, body) in all_texts() {
            for span in body.split('`').skip(1).step_by(2) {
                let Some(rest) = span.strip_prefix("jonggrang ") else {
                    continue;
                };
                let rest = rest
                    .replace(" [topic]", "")
                    .replace(" [tN]", " t1")
                    .replace("--since N", "--since 0");
                let words = match shell_words(&rest) {
                    Some(w) => w,
                    None => continue,
                };
                // A usage pattern, or a command with its tail elided.
                if words.last().is_some_and(|w| w == "…")
                    || words
                        .iter()
                        .any(|w| w.contains('[') || w.contains('|') || w.starts_with('<'))
                {
                    continue;
                }
                let mut argv = vec!["jonggrang".to_string()];
                argv.extend(words);
                let r = crate::Cli::try_parse_from(&argv);
                assert!(
                    r.is_ok(),
                    "{topic}: `jonggrang {rest}` does not parse: {:?}",
                    r.err().map(|e| e.to_string())
                );
                n += 1;
            }
        }
        assert!(n > 20, "only {n} commands checked");
    }

    /// Minimal shell word split (double/single quotes).
    fn shell_words(s: &str) -> Option<Vec<String>> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut q: Option<char> = None;
        let mut any = false;
        for c in s.chars() {
            match (q, c) {
                (Some(x), c) if c == x => q = None,
                (Some(_), c) => cur.push(c),
                (None, '"' | '\'') => {
                    q = Some(c);
                    any = true
                }
                (None, c) if c.is_whitespace() => {
                    if !cur.is_empty() || any {
                        out.push(std::mem::take(&mut cur));
                    }
                    any = false;
                }
                (None, c) => cur.push(c),
            }
        }
        if q.is_some() {
            return None;
        }
        if !cur.is_empty() || any {
            out.push(cur);
        }
        Some(out)
    }

    /// The block messages hooks.md quotes really exist in the hook code.
    #[test]
    fn hook_messages_are_real() {
        let src = [
            include_str!("../../jg-hook/src/decide.rs"),
            include_str!("../../jg-hook/src/security.rs"),
            include_str!("../../jg-mcp/src/lib.rs"),
            include_str!("../../jg-core/src/lib.rs"),
            include_str!("../../jg-proto/src/lib.rs"),
        ]
        .concat();
        let hooks = text(Some("hooks")).unwrap();
        for m in [
            "LEASE GUARD: you have no current task, so you may not edit",
            "is leased by task",
            "LEASE GUARD: could not extend task",
            "LEASE VIOLATION: your Bash command modified file(s) leased by other tasks:",
            "MEMORY GUARD:",
            "AGENT-FIRST: the lead may not edit",
            "COMMIT CONVENTION: agent commit is missing required structured field(s)",
            "BLOCKED: `git worktree add` is not used here",
            "is blocked — env files hold secrets",
            "is blocked — sensitive file",
            "STOP GATE: task",
            "OUTPUT GATE: new untracked .md file(s) outside approved locations:",
            "You have unread messages. Read them and act on them before stopping.",
            "SECRET LEAK DETECTED in tool output",
            "task_done refused: you had unread messages (now marked read)",
            "gate passed but the commit failed",
            "task_add refused: only the lead may add tasks",
            "Link: ",
            "without a current task",
        ] {
            assert!(hooks.contains(m), "hooks.md does not quote {m:?}");
            assert!(src.contains(m), "hook code no longer says {m:?}");
        }
        for f in ["Context:", "What:", "Why:", "Tradeoff:", "Caveats:"] {
            assert!(hooks.contains(f));
        }
    }

    /// Printing the skill must not trip sanitize-output (agents read it via
    /// Bash) nor contain anything memory would refuse as a secret.
    #[test]
    fn skill_text_is_clean_for_hooks() {
        for (topic, body) in all_texts() {
            assert!(
                jg_hook::security::sanitize_output(&body).is_none(),
                "{topic} looks like a secret leak to sanitize-output"
            );
        }
        assert!(jg_hook::security::check_secret_command("jonggrang skill").is_none());
        assert!(jg_hook::security::check_secret_command("jonggrang skill hooks").is_none());
    }

    #[test]
    fn main_playbook_stays_short_and_topics_resolve() {
        let lines = SKILL.lines().count();
        assert!(lines <= 160, "SKILL.md has {lines} lines");
        assert!(text(Some("nope")).is_err());
        assert_eq!(
            text(Some("Hooks.md")).unwrap(),
            text(Some("hooks")).unwrap()
        );
        for (n, _, _) in TOPICS {
            assert!(
                SKILL.contains(&format!("jonggrang skill {n}")),
                "SKILL.md never points at {n}"
            );
        }
    }

    /// Workers learn to pass the commit convention fields to task_done
    /// (MCP object and CLI flags), named as the tool schema names them.
    #[test]
    fn playbook_teaches_commit_fields() {
        let cli = text(Some("cli")).unwrap();
        for (key, _) in jg_proto::CommitFields::LABELS {
            assert!(SKILL.contains(key), "SKILL.md misses commit field {key}");
            assert!(cli.contains(&format!("--{key}")), "cli.md misses --{key}");
        }
        assert!(
            SKILL.contains("`commit` object"),
            "SKILL.md misses the commit object"
        );
    }
}

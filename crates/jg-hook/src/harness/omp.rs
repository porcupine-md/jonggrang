//! omp ("oh-my-pi", can1357/oh-my-pi, npm `@oh-my-pi/pi-coding-agent`):
//! a Pi fork. Same route as the Pi adapter: the jonggrang Pi extension,
//! adapted to omp's API at launch ([`omp_extension_source`]), loaded with
//! `--extension <global>/jonggrang.ts`; tools are the extension's `jg_*`.
//!
//! Differences from Pi (source read 2026-12, v19.8.11):
//! - omp aliases `@earendil-works/*` / `@mariozechner/*` imports to itself
//!   and shims `typebox`, so the Pi extension loads unchanged
//!   (`packages/coding-agent/src/extensibility/plugins/legacy-pi-compat.ts`):
//!   <https://github.com/can1357/oh-my-pi/blob/main/docs/extensions.md>.
//! - `before_agent_start` has `reason: "prompt" | "revive"`, not
//!   `messageType`; there is no `agent_before_settle`: the end of a turn is
//!   `session_stop`, answered `{decision: "block", reason}` (its event
//!   carries `stop_hook_active`; it does not fire in subagents)
//!   (`packages/coding-agent/src/extensibility/extensions/types.ts`).
//! - CLI: no `--approve` (unknown flags fail the launch); `--yolo` /
//!   `--approval-mode always-ask|always-ask-cached|write|yolo`;
//!   `--append-system-prompt`; `--model provider/id`; `--thinking` takes
//!   every jonggrang level:
//!   <https://github.com/can1357/oh-my-pi/blob/main/docs/cli-reference.md>.
//! - Built-in tools (`packages/coding-agent/src/tools/builtin-names.ts`,
//!   `docs/tools/*.md`): `read {path[:sel]}`, `write {path}` (`[path#TAG]`
//!   accepted), `edit {input}` (paths in `@@:open p`, `[p#TAG]` or
//!   `*** Update File: p` lines; omp also fills `path`/`paths` for hashline
//!   input), `apply_patch {input}`, `bash {command}`, `grep {pattern, path}`,
//!   `glob {path}` (the glob), `find {query, path}` (semantic search),
//!   `ast_edit {paths}`, `task`.
//! - omp has an MCP client, but its servers come from files only
//!   (`~/.omp/agent/mcp.json`, `.omp/mcp.json`): no launch flag
//!   (<https://github.com/can1357/oh-my-pi/blob/main/docs/mcp-config.md>).
//! - Extensions auto-load from `<cwd>/.omp/extensions` and
//!   `~/.omp/agent/extensions`, never `.pi/extensions`: a Pi
//!   `jonggrang init` file does not double-load.
//! - Auth: Pi's provider keys, plus `ANTHROPIC_OAUTH_TOKEN`.
//!
//! UNVERIFIED: omp is not installed where this was written.
use super::{
    field, flatten_text, render_json, Color, Launch, LaunchCtx, ModelCtx, Spec, Strategy, Tools,
};
use crate::install::write;
use jg_proto::{Error, HookInput, Result, Tool};
use serde_json::Value;
use std::path::{Path, PathBuf};

const NAME: &str = "omp";

fn launch_args(yolo: bool) -> &'static [&'static str] {
    if yolo {
        &["--yolo"]
    } else {
        &["--approval-mode", "always-ask-cached"]
    }
}

pub const SPEC: Spec = Spec {
    name: NAME,
    available: true,
    commands: &["omp"],
    tools: Tools::Extension { prefix: "jg_" },
    color: Color::Yellow,
    skill_note: " You are an omp agent: use the `jg_` tool names.",
    launch_args,
    skill_prompt_flag: Some("--append-system-prompt"),
    trust_args: None,
    normalize,
    render: |_, d| render_json(d),
    install,
    installed: |_| false,
    strategies: &[Strategy::Flags(launch_flags)],
    env_allow: OMP_KEYS,
    uninstall: |_| Ok(Vec::new()),
    model_args,
};

const OMP_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
    "DEEPSEEK_API_KEY",
    "CEREBRAS_API_KEY",
    "TOGETHER_API_KEY",
    "FIREWORKS_API_KEY",
    "ZAI_API_KEY",
    "MOONSHOT_API_KEY",
    "MINIMAX_API_KEY",
];

// ───────────────────────────── extension ─────────────────────────────

/// One textual change of the Pi extension: (what, from, to).
const PATCHES: &[(&str, &str, &str)] = &[
    (
        "header",
        "// jonggrang — Pi extension.",
        "// jonggrang — omp extension (the Pi extension adapted to omp at launch).",
    ),
    (
        "agent kind",
        "[\"hook\", event, \"--agent\", \"pi\"]",
        "[\"hook\", event, \"--agent\", \"omp\"]",
    ),
    (
        "prompt event",
        "if (event?.messageType === \"user\") {",
        "if (event?.messageType === \"user\" || event?.reason === \"prompt\") {",
    ),
];

/// omp's end-of-turn handler, replacing Pi's `agent_before_settle` one.
const OMP_STOP: &str = r#"  pi.on("session_stop", async (event: any, ctx: any) => {
    const active = event?.stop_hook_active === true || stopContinued;
    const d = await hook("stop", ctx, { event: "session_stop", stop_hook_active: active });
    if (d.decision !== "block") {
      stopContinued = false;
      return undefined;
    }
    stopContinued = true;
    return { decision: "block", reason: d.reason };
  });

"#;
const STOP_START: &str = "  pi.on(\"agent_before_settle\"";
const TOOLS_START: &str = "  // ── tools:";

/// The Pi extension adapted to omp, the binary path filled in. Errors when
/// the Pi source no longer has a spot a patch expects (caught by tests).
pub fn omp_extension_source(bin: &Path) -> Result<String> {
    let mut s = super::pi::pi_extension_source(bin);
    for (what, from, to) in PATCHES {
        if !s.contains(from) {
            return Err(Error::Invalid(format!(
                "omp extension: Pi source lacks the {what} spot"
            )));
        }
        s = s.replacen(from, to, 1);
    }
    let (Some(a), Some(b)) = (s.find(STOP_START), s.find(TOOLS_START)) else {
        return Err(Error::Invalid(
            "omp extension: Pi source lacks the stop handler".into(),
        ));
    };
    if a >= b {
        return Err(Error::Invalid(
            "omp extension: Pi stop handler not before the tools".into(),
        ));
    }
    s.replace_range(a..b, OMP_STOP);
    Ok(s)
}

/// `--extension <global>/jonggrang.ts` (the extension embeds only the
/// binary path: every project shares one copy).
fn launch_flags(c: &LaunchCtx) -> Result<Launch> {
    let p = c.global.join("jonggrang.ts");
    write(&p, &omp_extension_source(c.bin)?)?;
    Ok(Launch {
        args: vec!["--extension".into(), p.display().to_string()],
        env: vec![],
        files: vec![p],
    })
}

fn install(_root: &Path, _bin: &Path) -> Result<Vec<PathBuf>> {
    Err(Error::Invalid(format!(
        "{NAME} takes jonggrang's extension at launch; there is nothing to install"
    )))
}

/// Same flags as Pi: `--model provider/id --thinking E` (every level).
fn model_args(m: &ModelCtx) -> Result<Launch> {
    let mut args = Vec::new();
    if let Some(model) = m.model {
        args.extend(["--model".to_string(), model.to_string()]);
    }
    if let Some(e) = m.effort {
        args.extend(["--thinking".to_string(), e.to_string()]);
    }
    Ok(Launch {
        args,
        ..Launch::default()
    })
}

// ───────────────────────────── normalize ─────────────────────────────

pub fn omp_tool(name: &str) -> Tool {
    match name {
        "read" => Tool::Read,
        "edit" | "apply_patch" | "ast_edit" => Tool::Edit,
        "write" => Tool::Write,
        "bash" => Tool::Bash,
        // `find` is a semantic search over file contents.
        "grep" | "find" => Tool::Grep,
        "glob" => Tool::Glob,
        "task" => Tool::Spawn,
        other => Tool::Other(other.to_string()),
    }
}

/// A path as the model wrote it: `@` prefix, a copied `[path#TAG]` wrapper,
/// a hashline `#TAG` suffix and a `read` selector (`:50-100`, `:raw`, …)
/// removed.
pub fn clean_path(p: &str, read: bool) -> String {
    let mut s = p.trim();
    s = s.strip_prefix('@').unwrap_or(s);
    if let Some(inner) = s.strip_prefix('[').and_then(|x| x.strip_suffix(']')) {
        s = inner;
    }
    if let Some((head, tag)) = s.rsplit_once('#') {
        if tag.len() == 4 && tag.chars().all(|c| c.is_ascii_hexdigit()) {
            s = head;
        }
    }
    if read {
        // Peel trailing selectors: `:raw`, `:conflicts`, `:img`, `:12-40`, `:-5`, `:1-3,7`.
        while let Some((head, sel)) = s.rsplit_once(':') {
            let is_sel = matches!(sel, "raw" | "conflicts" | "img")
                || (!sel.is_empty()
                    && sel
                        .chars()
                        .all(|c| c.is_ascii_digit() || "-+.,L".contains(c))
                    && sel.chars().any(|c| c.is_ascii_digit()));
            if !is_sel || head.is_empty() {
                break;
            }
            s = head;
        }
    }
    s.to_string()
}

/// Files an `edit` / `apply_patch` input names: `@@:open p`, hashline
/// `[p#TAG]` headers and Codex `*** … File:` headers, in order, no repeats.
pub fn edit_input_paths(input: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push = |p: String| {
        if !p.is_empty() && !out.contains(&p) {
            out.push(p);
        }
    };
    for line in input.lines() {
        let t = line.trim_end_matches('\r').trim();
        if let Some(p) = t.strip_prefix("@@:open ") {
            push(clean_path(p, false));
        } else if t.starts_with('[') && t.ends_with(']') && t.contains('#') {
            push(clean_path(t, false));
        }
    }
    for (_, p) in super::codex::patch_paths(input) {
        push(p);
    }
    out
}

fn strs(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// The payload the extension writes: `{event, tool, input, output, prompt,
/// cwd, context_used, stop_hook_active}` (as for Pi).
fn normalize(v: &Value, inp: &mut HookInput) -> Result<()> {
    let empty = Value::Null;
    let ti = v.get("input").unwrap_or(&empty);
    if let Some(name) = field(v, "tool") {
        let tool = omp_tool(&name);
        match name.as_str() {
            "edit" | "apply_patch" | "ast_edit" => {
                let mut paths: Vec<String> = Vec::new();
                for p in field(ti, "path")
                    .into_iter()
                    .chain(strs(ti.get("paths")))
                    .chain(
                        field(ti, "input")
                            .map(|i| edit_input_paths(&i))
                            .unwrap_or_default(),
                    )
                {
                    let p = clean_path(&p, false);
                    if !paths.contains(&p) {
                        paths.push(p);
                    }
                }
                inp.file_path = paths.first().cloned();
                inp.file_paths = paths;
            }
            "glob" => {
                // The glob is `path` (`;`-separated list allowed).
                inp.pattern = field(ti, "path");
            }
            _ => {
                inp.file_path = field(ti, "path")
                    .or_else(|| field(ti, "file_path"))
                    .map(|p| clean_path(&p, name == "read"));
            }
        }
        if tool == Tool::Bash {
            inp.command = field(ti, "command");
        }
        inp.tool = Some(tool);
    }
    inp.output = v
        .get("output")
        .filter(|r| !r.is_null())
        .map(flatten_text)
        .filter(|s| !s.is_empty());
    inp.prompt = field(v, "prompt");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn omp_paths_lose_selectors_and_tags() {
        assert_eq!(clean_path("src/a.rs:50-100", true), "src/a.rs");
        assert_eq!(clean_path("src/a.rs:17:raw", true), "src/a.rs");
        assert_eq!(clean_path("@src/a.rs:-5", true), "src/a.rs");
        assert_eq!(clean_path("[src/a.rs#1A2B]", false), "src/a.rs");
        assert_eq!(clean_path("src/a.rs#1A2B", false), "src/a.rs");
        // Not a selector / not a tag: kept.
        assert_eq!(clean_path("C:dir", true), "C:dir");
        assert_eq!(clean_path("notes#todo.md", false), "notes#todo.md");
        assert_eq!(clean_path("x:12", false), "x:12");
    }

    #[test]
    fn omp_edit_input_paths_cover_every_format() {
        let sloppy = "@@:open src/jobs.ts\n@@:find\nold\n@@:rep\nnew\n@@:open src/b.ts\n";
        assert_eq!(edit_input_paths(sloppy), ["src/jobs.ts", "src/b.ts"]);
        let hashline = "[src/example.ts#1A2B]\nPUT 4.=4:\n+x\n[src/other.ts#00FF]\nCUT 1.=2\n";
        assert_eq!(
            edit_input_paths(hashline),
            ["src/example.ts", "src/other.ts"]
        );
        let patch = "*** Begin Patch\n*** Update File: a.rs\n@@\n-a\n+b\n*** Add File: c.rs\n+c\n*** End Patch\n";
        assert_eq!(edit_input_paths(patch), ["a.rs", "c.rs"]);
    }
}

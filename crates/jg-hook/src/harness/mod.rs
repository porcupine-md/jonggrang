//! Agent harness registry.
//!
//! A harness is one module here (`claude`, `pi`, `codex`, `opencode`).
//! Callers list kinds from [`KINDS`] (the specs with `available: true`), so
//! turning a stub on is `available: true` in that module plus its assets and
//! tests — not a new match arm in the CLI, MCP schema or hook dispatcher.
//!
//! [`KINDS`] is a const slice (built from each spec's `available` flag) so
//! existing `.contains` call sites keep compiling.

mod claude;
mod codex;
mod opencode;
mod pi;

use jg_proto::{Error, HookDecision, HookEvent, HookInput, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub use claude::{claude_command, skill_permission};
pub use pi::{pi_extension_source, PI_EXTENSION_TS};

/// Where the agent's jonggrang tools come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tools {
    /// MCP server. Tool names are `{prefix}{name}` (Claude: `mcp__jonggrang__`).
    Mcp { prefix: &'static str },
    /// In-process extension. Tool names are `{prefix}{name}` (Pi: `jg_`).
    Extension { prefix: &'static str },
}

impl Tools {
    /// Name prefix the skill note and kickoff use (`mcp__jonggrang__`, `jg_`).
    pub fn prefix(self) -> &'static str {
        match self {
            Tools::Mcp { prefix } | Tools::Extension { prefix } => prefix,
        }
    }

    pub fn via_mcp(self) -> bool {
        matches!(self, Tools::Mcp { .. })
    }

    /// How hook messages name jonggrang tool `name`: an extension's tools
    /// carry their prefix (`jg_task_wait`); MCP tools are named bare
    /// (`task_wait`), as the skill and kickoff do.
    pub fn hint_name(self, name: &str) -> String {
        match self {
            Tools::Mcp { .. } => name.to_string(),
            Tools::Extension { prefix } => format!("{prefix}{name}"),
        }
    }

    /// Whether the agent has `lease_request` (and the other lease_* tools):
    /// an MCP harness gets every tool of `jonggrang mcp`; an extension
    /// registers only the task_/link_/mem_ subset.
    pub fn has_lease_request(self) -> bool {
        self.via_mcp()
    }
}

/// Tools of harness `kind`. An unknown kind gets the MCP tools, as the
/// historical non-Pi default.
pub fn tools_of(kind: &str) -> Tools {
    get(kind).map_or(
        Tools::Mcp {
            prefix: "mcp__jonggrang__",
        },
        |s| s.tools,
    )
}

/// Board / TUI colour token. Mapped by the CLI; a new harness picks one of these.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    Blue,
    Magenta,
    Cyan,
    Green,
    Yellow,
}

/// One agent harness. Function pointers so the registry is a const table.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub name: &'static str,
    /// False until the adapter is real. Omitted from [`KINDS`]; [`normalize`]
    /// and [`install`] return "not supported yet".
    pub available: bool,
    pub tools: Tools,
    pub color: Color,
    /// Managed-agent skill header sentence, including the leading space.
    /// Empty if this kind has no note.
    pub skill_note: &'static str,
    /// Permission / trust flags. `yolo` is the skip-prompts variant (`up` without `--ask`).
    pub launch_args: fn(yolo: bool) -> &'static [&'static str],
    /// Flag that precedes the skill system-prompt text (`--append-system-prompt`).
    /// `None` = the prompt is not passed on the CLI.
    pub skill_prompt_flag: Option<&'static str>,
    /// Args that make the agent trust the project at `root` for this run
    /// (no first-run trust dialog). Appended only when the human allowed
    /// trust (`up` without `--ask`, `agent add`). `None` = nothing to pass.
    pub trust_args: Option<fn(root: &Path) -> Vec<String>>,
    /// Fill the tool-specific fields of a [`HookInput`] (kind, event, cwd already set).
    pub normalize: fn(&Value, &mut HookInput) -> Result<()>,
    pub render: fn(HookEvent, &HookDecision) -> crate::HookOutput,
    pub install: fn(&Path, &Path) -> Result<Vec<PathBuf>>,
}

/// Every harness, available or not, registry order.
pub const ALL: &[Spec] = &[claude::SPEC, pi::SPEC, codex::SPEC, opencode::SPEC];

const fn count_available() -> usize {
    let mut n = 0;
    let mut i = 0;
    while i < ALL.len() {
        if ALL[i].available {
            n += 1;
        }
        i += 1;
    }
    n
}

const fn nth_available(n: usize) -> &'static str {
    let mut seen = 0;
    let mut i = 0;
    while i < ALL.len() {
        if ALL[i].available {
            if seen == n {
                return ALL[i].name;
            }
            seen += 1;
        }
        i += 1;
    }
    ""
}

const N0: &str = nth_available(0);
const N1: &str = nth_available(1);
const N2: &str = nth_available(2);
const N3: &str = nth_available(3);
const N4: &str = nth_available(4);
const N5: &str = nth_available(5);
const N6: &str = nth_available(6);
const N7: &str = nth_available(7);
const AVAILABLE_LEN: usize = count_available();

const fn kinds() -> &'static [&'static str] {
    match AVAILABLE_LEN {
        0 => &[],
        1 => &[N0],
        2 => &[N0, N1],
        3 => &[N0, N1, N2],
        4 => &[N0, N1, N2, N3],
        5 => &[N0, N1, N2, N3, N4],
        6 => &[N0, N1, N2, N3, N4, N5],
        7 => &[N0, N1, N2, N3, N4, N5, N6],
        8 => &[N0, N1, N2, N3, N4, N5, N6, N7],
        _ => panic!("more than 8 harnesses available; extend harness::kinds()"),
    }
}

/// Available harness names, registry order. Derived from each spec's `available`.
pub const KINDS: &[&str] = kinds();

pub fn get(name: &str) -> Option<&'static Spec> {
    ALL.iter().find(|s| s.name == name)
}

/// Available spec, or an error: unknown kind, or a known stub ("not supported yet").
pub fn require(name: &str) -> Result<&'static Spec> {
    match get(name) {
        Some(s) if s.available => Ok(s),
        Some(s) => Err(Error::Invalid(format!(
            "{s} is not supported yet",
            s = s.name
        ))),
        None => Err(Error::Invalid(format!("unknown agent kind: {name}"))),
    }
}

/// "claude or pi" / "claude, pi or codex".
pub fn or_list() -> String {
    match KINDS {
        [] => String::new(),
        [a] => (*a).to_string(),
        [head @ .., last] => format!("{} or {last}", head.join(", ")),
    }
}

/// "claude and/or pi" (the `init` wording).
pub fn and_or_list() -> String {
    match KINDS {
        [] => String::new(),
        [a] => (*a).to_string(),
        [a, b] => format!("{a} and/or {b}"),
        [head @ .., last] => format!("{} and/or {last}", head.join(", ")),
    }
}

/// Serialize a decision the way non-Claude harnesses read it.
pub fn render_json(d: &HookDecision) -> crate::HookOutput {
    crate::HookOutput {
        stdout: serde_json::to_string(d).unwrap_or_default(),
        stderr: String::new(),
        exit_code: 0,
    }
}

pub fn render(kind: &str, event: HookEvent, d: &HookDecision) -> crate::HookOutput {
    match get(kind) {
        Some(s) => (s.render)(event, d),
        // Unknown kind: historical non-claude path (serialized decision).
        None => render_json(d),
    }
}

pub fn install(kind: &str, root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let spec = require(kind)?;
    (spec.install)(root, bin)
}

/// Flatten a tool response (string, content blocks, or arbitrary JSON) into
/// text: every string leaf, newline separated.
pub fn flatten_text(v: &Value) -> String {
    fn walk(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| walk(x, out)),
            Value::Object(o) => o.values().for_each(|x| walk(x, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(v, &mut out);
    out.join("\n")
}

pub(crate) fn field(v: &Value, key: &str) -> Option<String> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_the_available_specs() {
        let from_specs: Vec<_> = ALL.iter().filter(|s| s.available).map(|s| s.name).collect();
        assert_eq!(from_specs, KINDS);
        assert!(KINDS.contains(&"claude") && KINDS.contains(&"pi"));
        for s in ALL {
            assert_eq!(require(s.name).is_ok(), s.available, "{}", s.name);
        }
    }

    /// Every spec still marked `available: false` is a stub.
    #[test]
    fn stubs_say_not_supported_yet() {
        for s in ALL.iter().filter(|s| !s.available) {
            let name = s.name;
            let err = require(name).unwrap_err().to_string();
            assert!(err.contains("not supported yet"), "{err}");
            let err = (s.normalize)(&Value::Null, &mut empty_input()).unwrap_err();
            assert!(err.to_string().contains("not supported yet"), "{err}");
            let err = (s.install)(Path::new("/tmp"), Path::new("jonggrang")).unwrap_err();
            assert!(err.to_string().contains("not supported yet"), "{err}");
        }
    }

    fn empty_input() -> HookInput {
        HookInput {
            event: HookEvent::PreTool,
            kind: String::new(),
            tool: None,
            file_path: None,
            file_paths: Vec::new(),
            pattern: None,
            command: None,
            output: None,
            prompt: None,
            cwd: None,
            session_id: None,
            raw: Value::Null,
        }
    }
}

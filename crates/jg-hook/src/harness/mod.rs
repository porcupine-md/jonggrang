//! Agent harness registry.
//!
//! A harness is one module here (`claude`, `pi`, `codex`, `opencode`).
//! Callers list kinds from [`KINDS`] (the specs with `available: true`), so
//! turning a stub on is `available: true` in that module plus its assets and
//! tests — not a new match arm in the CLI, MCP schema or hook dispatcher.
//!
//! [`KINDS`] is a const slice (built from each spec's `available` flag) so
//! existing `.contains` call sites keep compiling.
//!
//! Hooks and the jonggrang tools reach an agent at launch ([`launch`]): each
//! spec lists its [`Strategy`]s in order of preference: launch flags, then
//! env pointing at an extra config, then project files (a last resort for a
//! harness that takes neither). Project-agnostic generated files (hook
//! settings, the Pi extension, the opencode plugin: they only embed the
//! binary path) live in jonggrang's own config dir,
//! `~/.config/jonggrang/harness/<kind>/<bin-hash>/` ([`global_dir`]),
//! shared by every project; project-specific ones under
//! `<root>/.jonggrang/launch/<kind>/` (git-ignored). Nothing is written into
//! the project tree or into a harness's own home config. [`migrate`] removes
//! the project files older versions of `jonggrang init` wrote.

mod amp;
mod antigravity;
mod claude;
mod codex;
mod copilot;
mod crush;
mod cursor;
mod devin;
mod droid;
mod gemini;
mod goose;
mod grok;
mod hermes;
mod kilo;
mod kimi;
mod letta;
pub mod login;
mod mastracode;
mod omp;
mod opencode;
mod pi;
mod qodercli;
mod qwen;
pub mod state;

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
    /// an MCP harness gets every tool of `jonggrang mcp`; the Pi extension
    /// registers them too (`jg_lease_request`, run through `jonggrang mcp`).
    /// An extension harness that lacks them must say so here.
    pub fn has_lease_request(self) -> bool {
        true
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

/// Paths a launch strategy works with.
#[derive(Clone, Copy, Debug)]
pub struct LaunchCtx<'a> {
    /// Project root.
    pub root: &'a Path,
    /// The `jonggrang` binary hooks and MCP servers call.
    pub bin: &'a Path,
    /// This kind's launch directory, `<root>/.jonggrang/launch/<kind>/`:
    /// files that depend on the project.
    pub dir: &'a Path,
    /// This kind's shared directory in jonggrang's config dir
    /// ([`global_dir`]): files that depend only on the binary. Written
    /// atomically and only when changed, as several projects use them.
    pub global: &'a Path,
}

/// What a harness needs at launch to get jonggrang's hooks and tools.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    /// Extra CLI args, after the permission and trust args.
    pub args: Vec<String>,
    /// Extra environment for the agent's pane.
    pub env: Vec<(String, String)>,
    /// Files written (under the launch dir, or the project for [`Strategy::ProjectFiles`]).
    pub files: Vec<PathBuf>,
}

/// Thinking effort of an agent's model, harness-neutral. Each harness maps
/// it to its own flag or config ([`Spec::model_args`]) and refuses the
/// levels it cannot express.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Effort {
    Off,
    Minimal,
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const ALL: &'static [Effort] = &[
        Effort::Off,
        Effort::Minimal,
        Effort::Low,
        Effort::Medium,
        Effort::High,
        Effort::Xhigh,
        Effort::Max,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Effort::Off => "off",
            Effort::Minimal => "minimal",
            Effort::Low => "low",
            Effort::Medium => "medium",
            Effort::High => "high",
            Effort::Xhigh => "xhigh",
            Effort::Max => "max",
        }
    }

    /// Parse a level (case-insensitive); the error lists the valid ones.
    pub fn parse(s: &str) -> Result<Effort> {
        let t = s.trim().to_ascii_lowercase();
        Effort::ALL
            .iter()
            .copied()
            .find(|e| e.as_str() == t)
            .ok_or_else(|| {
                Error::Invalid(format!(
                    "unknown effort {s:?}: use {}",
                    Effort::ALL
                        .iter()
                        .map(|e| e.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            })
    }
}

impl std::fmt::Display for Effort {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What [`Spec::model_args`] gets: the model and effort of one agent.
#[derive(Clone, Copy, Debug)]
pub struct ModelCtx<'a> {
    pub model: Option<&'a str>,
    pub effort: Option<Effort>,
    /// Where a generated config file goes (`.jonggrang/launch/<kind>/`).
    /// `None` = check only ([`check_model`]): validate, write nothing.
    pub dir: Option<&'a Path>,
}

/// The error a harness returns for an effort level it cannot express.
pub(crate) fn effort_refused(kind: &str, e: Effort, ok: &[Effort]) -> Error {
    let ok: Vec<&str> = ok.iter().map(|e| e.as_str()).collect();
    Error::Invalid(format!(
        "{kind} cannot set effort {e}: use {}",
        ok.join(", ")
    ))
}

/// Model args of a harness that cannot take a model or effort yet.
pub(crate) fn model_not_supported(kind: &str, m: &ModelCtx) -> Result<Launch> {
    if m.model.is_none() && m.effort.is_none() {
        return Ok(Launch::default());
    }
    Err(Error::Invalid(format!(
        "{kind}: model/effort selection is not supported yet"
    )))
}

/// Model and effort for one launch of harness `kind` in project `root`
/// (args, env, files under `.jonggrang/launch/<kind>/`). Nothing when both
/// are `None`.
pub fn model_launch(
    kind: &str,
    root: &Path,
    model: Option<&str>,
    effort: Option<Effort>,
) -> Result<Launch> {
    let spec = require(kind)?;
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    if model.is_none() && effort.is_none() {
        return Ok(Launch::default());
    }
    let dir = launch_dir(root, kind);
    (spec.model_args)(&ModelCtx {
        model,
        effort,
        dir: Some(&dir),
    })
}

/// Check that harness `kind` can run `model` at `effort` (config load,
/// `agent add`), writing nothing.
pub fn check_model(kind: &str, model: Option<&str>, effort: Option<Effort>) -> Result<()> {
    let spec = require(kind)?;
    let model = model.map(str::trim).filter(|m| !m.is_empty());
    if model.is_none() && effort.is_none() {
        return Ok(());
    }
    (spec.model_args)(&ModelCtx {
        model,
        effort,
        dir: None,
    })
    .map(|_| ())
}

/// One way to hand a harness the hooks and tools. A spec lists them in
/// order of preference; [`launch`] uses the first that succeeds.
#[derive(Clone, Copy, Debug)]
pub enum Strategy {
    /// Launch flags pointing at files in [`LaunchCtx::dir`] (or inline values).
    Flags(fn(&LaunchCtx) -> Result<Launch>),
    /// Environment variables pointing at an extra config in [`LaunchCtx::dir`].
    Env(fn(&LaunchCtx) -> Result<Launch>),
    /// The project files [`Spec::install`] writes (`jonggrang init`). Fallback
    /// for a harness that takes neither.
    ProjectFiles,
    /// Project files written at every launch of the harness (never at
    /// `jonggrang init`, and left alone by [`migrate`]): for a harness that
    /// loads hooks and MCP only from its workspace (antigravity's
    /// `.agents/`). Only jonggrang's entries are rewritten.
    ProjectLaunch(fn(&LaunchCtx) -> Result<Launch>),
}

/// One agent harness. Function pointers so the registry is a const table.
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub name: &'static str,
    /// False until the adapter is real. Omitted from [`KINDS`]; [`normalize`]
    /// and [`install`] return "not supported yet".
    pub available: bool,
    /// Executable names, in order; the first found on PATH runs
    /// (`jonggrang harness list`).
    pub commands: &'static [&'static str],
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
    /// Write the project files (`jonggrang init`, [`Strategy::ProjectFiles`]).
    pub install: fn(&Path, &Path) -> Result<Vec<PathBuf>>,
    /// Whether the project already carries our hooks from `install` (a
    /// committed `jonggrang init`). Then [`launch`] passes nothing more:
    /// the harness would load both and run every hook twice.
    pub installed: fn(&Path) -> bool,
    /// How hooks and tools reach the agent, in order of preference.
    pub strategies: &'static [Strategy],
    /// Secret-looking environment variables this harness itself needs to
    /// authenticate (provider API keys). Agent panes start with every other
    /// secret-looking variable blanked; these pass through.
    pub env_allow: &'static [&'static str],
    /// Remove what an older `jonggrang init` ([`Spec::install`]) put in the
    /// project: whole files only when they carry our header, and only our
    /// entries from shared config files (deleted when nothing else is
    /// left). Returns the paths removed or changed. See [`migrate`].
    pub uninstall: fn(&Path) -> Result<Vec<PathBuf>>,
    /// Model and thinking effort for one agent ([`ModelCtx`]): launch args,
    /// pane env and/or a generated config file. Refuses an effort level
    /// (or model form) the harness cannot express, with a clear error.
    pub model_args: fn(&ModelCtx) -> Result<Launch>,
}

/// Provider keys a multi-provider harness (Pi, opencode) may authenticate with.
const PROVIDER_KEYS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "OPENAI_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "GOOGLE_GENERATIVE_AI_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
    "DEEPSEEK_API_KEY",
    "CEREBRAS_API_KEY",
    "TOGETHER_API_KEY",
    "FIREWORKS_API_KEY",
    "ZAI_API_KEY",
];

/// Secret-looking variables harness `kind` keeps ([`Spec::env_allow`]);
/// none for an unknown kind.
pub fn env_allow(kind: &str) -> &'static [&'static str] {
    get(kind).map_or(&[], |s| s.env_allow)
}

/// Launch args for harness `kind` in ask mode (`up --ask`), per run only,
/// never written to the user's settings. Claude: `allow_jonggrang`
/// (`ask.allow_jonggrang_tools`) pre-allows jonggrang's own MCP tools, so
/// the agent is not asked once per jonggrang tool (those calls are already
/// policed by jonggrang: leases, gate, reviewer), and file edits under
/// `root` stay silent ([`claude::ask_allow_args`]). Empty for a harness
/// with no such switch (or that never asks about MCP tools).
pub fn ask_allow_args(kind: &str, root: &Path, allow_jonggrang: bool) -> Vec<String> {
    match kind {
        "claude" => claude::ask_allow_args(root, allow_jonggrang),
        _ => vec![],
    }
}

/// Every harness, available or not, registry order.
pub const ALL: &[Spec] = &[
    claude::SPEC,
    pi::SPEC,
    codex::SPEC,
    opencode::SPEC,
    gemini::SPEC,
    qwen::SPEC,
    copilot::SPEC,
    droid::SPEC,
    cursor::SPEC,
    amp::SPEC,
    kimi::SPEC,
    crush::SPEC,
    goose::SPEC,
    omp::SPEC,
    kilo::SPEC,
    devin::SPEC,
    hermes::SPEC,
    mastracode::SPEC,
    antigravity::SPEC,
    grok::SPEC,
    letta::SPEC,
    qodercli::SPEC,
];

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

/// The available names first, in registry order, then `""` padding.
const fn available_names() -> [&'static str; ALL.len()] {
    let mut out = [""; ALL.len()];
    let mut n = 0;
    let mut i = 0;
    while i < ALL.len() {
        if ALL[i].available {
            out[n] = ALL[i].name;
            n += 1;
        }
        i += 1;
    }
    out
}

const AVAILABLE_NAMES: [&str; ALL.len()] = available_names();
const AVAILABLE_LEN: usize = count_available();

/// Available harness names, registry order. Derived from each spec's `available`.
pub const KINDS: &[&str] = AVAILABLE_NAMES.split_at(AVAILABLE_LEN).0;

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

/// Harness-specific touch-up of a rendered output that depends on the raw
/// payload (Claude: the `PostToolUseFailure` event name).
pub fn retarget(kind: &str, out: &mut crate::HookOutput, raw: &serde_json::Value) {
    match kind {
        "claude" => claude::retarget(out, raw),
        "antigravity" => antigravity::retarget(out, raw),
        _ => {}
    }
}

pub fn install(kind: &str, root: &Path, bin: &Path) -> Result<Vec<PathBuf>> {
    let spec = require(kind)?;
    (spec.install)(root, bin)
}

/// `<root>/.jonggrang/launch/<kind>/`: where launch strategies write.
pub fn launch_dir(root: &Path, kind: &str) -> PathBuf {
    root.join(".jonggrang").join("launch").join(kind)
}

/// Hooks + tools for one launch of harness `kind` in project `root`: the
/// first of the spec's [`Strategy`]s that succeeds (an error falls through
/// to the next; the last error is returned). Nothing is added when the
/// project already has our files from `jonggrang init` ([`Spec::installed`]).
pub fn launch(kind: &str, root: &Path, bin: &Path) -> Result<Launch> {
    launch_in(kind, root, bin, &config_dir(root))
}

/// jonggrang's config dir ([`crate::config_home`]); without `$HOME` and
/// `$XDG_CONFIG_HOME`, `<root>/.jonggrang/config`.
pub fn config_dir(root: &Path) -> PathBuf {
    crate::config_home().unwrap_or_else(|| root.join(".jonggrang").join("config"))
}

/// Where harness `kind`'s shared files for binary `bin` live under config
/// dir `home`: `<home>/harness/<kind>/<hash of bin>/`. Keyed by binary so
/// projects run by different jonggrang builds never rewrite each other's.
pub fn global_dir(home: &Path, kind: &str, bin: &Path) -> PathBuf {
    // FNV-1a: stable across builds and platforms, no dependency.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bin.display().to_string().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    home.join("harness").join(kind).join(format!("{h:016x}"))
}

/// [`launch`] with jonggrang's config dir `home` given (tests use a temp dir).
pub fn launch_in(kind: &str, root: &Path, bin: &Path, home: &Path) -> Result<Launch> {
    let spec = require(kind)?;
    if (spec.installed)(root) {
        return Ok(Launch::default());
    }
    let dir = launch_dir(root, kind);
    let global = global_dir(home, kind, bin);
    let ctx = LaunchCtx {
        root,
        bin,
        dir: &dir,
        global: &global,
    };
    let mut last = None;
    for s in spec.strategies {
        let r = match s {
            Strategy::Flags(f) | Strategy::Env(f) | Strategy::ProjectLaunch(f) => f(&ctx),
            Strategy::ProjectFiles => (spec.install)(root, bin).map(|files| Launch {
                files,
                ..Launch::default()
            }),
        };
        match r {
            Ok(l) => return Ok(l),
            Err(e) => last = Some(e),
        }
    }
    match last {
        Some(e) => Err(e),
        None => Ok(Launch::default()),
    }
}

/// The local MCP servers an attached user forwards to a session
/// (docs/local-mcp.md), for one agent launch. Each becomes an MCP server
/// `local-<name>` running `<bin> mcp-proxy <name> --session <session>`.
pub struct LocalMcp<'a> {
    pub names: &'a [String],
    pub session: &'a str,
    pub bin: &'a Path,
}

impl LocalMcp<'_> {
    /// The proxy's args for server `name`.
    pub fn args(&self, name: &str) -> [String; 4] {
        ["mcp-proxy", name, "--session", self.session].map(String::from)
    }

    /// The proxy's command (the jonggrang binary).
    pub fn command(&self) -> String {
        self.bin.display().to_string()
    }
}

/// Hand `m`'s servers to an agent of harness `kind` through its launch
/// `args` and pane `env`. The one place a harness plugs in: claude takes one
/// more `--mcp-config` value, codex `-c mcp_servers.local-<name>=…`,
/// opencode an `OPENCODE_CONFIG_CONTENT` overlay, pi a `JG_PI_LOCAL_MCP`
/// pane variable its jonggrang extension registers. Nothing is written to
/// disk, so a restart with a new set never sees stale entries. Returns
/// false for a kind that gets none this way (or nothing to add);
/// antigravity takes them in its project files
/// ([`sync_project_local_mcp`]).
pub fn add_local_mcp(
    kind: &str,
    args: &mut Vec<String>,
    env: &mut Vec<(String, String)>,
    m: &LocalMcp,
) -> bool {
    if m.names.is_empty() {
        return false;
    }
    match kind {
        "claude" => {
            let servers: serde_json::Map<String, Value> = m
                .names
                .iter()
                .map(|n| {
                    let entry = serde_json::json!({
                        "type": "stdio", "command": m.command(), "args": m.args(n)
                    });
                    (format!("local-{n}"), entry)
                })
                .collect();
            let cfg = serde_json::json!({ "mcpServers": servers }).to_string();
            match args.iter().position(|a| a == "--mcp-config") {
                Some(i) if i + 1 < args.len() => args.insert(i + 2, cfg),
                _ => args
                    .splice(0..0, ["--mcp-config".to_string(), cfg])
                    .for_each(drop),
            }
        }
        "codex" => {
            let q = |s: &str| Value::String(s.to_string()).to_string();
            let mut extra = Vec::new();
            for n in m.names {
                let a: Vec<String> = m.args(n).iter().map(|s| q(s)).collect();
                extra.push("-c".to_string());
                extra.push(format!(
                    "mcp_servers.local-{n}={{command={},args=[{}]}}",
                    q(&m.command()),
                    a.join(",")
                ));
            }
            args.splice(0..0, extra).for_each(drop);
        }
        "opencode" => opencode::add_local_mcp(env, m),
        "pi" => pi::add_local_mcp(env, m),
        _ => return false,
    }
    true
}

/// Make the `local-<name>` servers in the project files of a harness that
/// reads MCP servers only from its workspace (antigravity's
/// `.agents/mcp_config.json`) exactly `m`'s; `None` removes them all. The
/// user's own servers stay. Nothing for the other kinds, which take them
/// at launch ([`add_local_mcp`]). Returns the files changed.
pub fn sync_project_local_mcp(
    kind: &str,
    root: &Path,
    m: Option<&LocalMcp>,
) -> Result<Vec<PathBuf>> {
    match kind {
        "antigravity" => antigravity::sync_local_mcp(root, m),
        _ => Ok(Vec::new()),
    }
}

/// Where harness `kind`'s jonggrang integration (hooks + tools) lives for
/// project `root`: the project files from `jonggrang init` when present,
/// else the first launch strategy (`jonggrang harness list`).
pub fn integration(kind: &str, root: &Path) -> String {
    let Some(s) = get(kind) else {
        return "unknown".into();
    };
    if !s.available {
        return "none (not supported yet)".into();
    }
    if (s.installed)(root) {
        return "project files from an older `jonggrang init` (removed by the next init/up)".into();
    }
    let shared = config_dir(root).join("harness").join(kind);
    match s.strategies.first() {
        Some(Strategy::Flags(_)) => format!("launch flags (shared files: {})", shared.display()),
        Some(Strategy::Env(_)) => format!("launch env (shared files: {})", shared.display()),
        Some(Strategy::ProjectFiles) => "project files (no launch injection)".into(),
        Some(Strategy::ProjectLaunch(_)) => {
            "project files, written at each launch (no launch flags or env)".into()
        }
        None => "none".into(),
    }
}

/// Remove, from project `root`, the harness files older `jonggrang init`
/// runs wrote, for every harness that now gets them at launch. Only our
/// files (header check) and our entries are touched. Returns what was
/// removed or changed.
pub fn migrate(root: &Path) -> Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for s in ALL.iter().filter(|s| {
        s.available
            && s.strategies
                .iter()
                .any(|x| matches!(x, Strategy::Flags(_) | Strategy::Env(_)))
    }) {
        out.extend((s.uninstall)(root)?);
    }
    Ok(out)
}

/// Whether `kind` needs project files from `jonggrang init` (its only
/// strategy is [`Strategy::ProjectFiles`]; a [`Strategy::ProjectLaunch`]
/// harness writes its own at launch); false for an unknown kind.
pub fn needs_project_files(kind: &str) -> bool {
    get(kind).is_some_and(|s| {
        !s.strategies.iter().any(|x| {
            matches!(
                x,
                Strategy::Flags(_) | Strategy::Env(_) | Strategy::ProjectLaunch(_)
            )
        })
    })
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

    /// `up --ask` relies on the harness's own prompt: a PreToolUse allow
    /// from our hook must never answer "allowed" (which would skip that
    /// prompt), only deny or say nothing. [`render_json`] (Pi, opencode,
    /// omp, kilo) is jonggrang's own plugin protocol, not the harness's:
    /// those plugins act only on `block`, so its `"allow"` grants nothing.
    /// `up --ask` Claude: `default` mode (never `acceptEdits`, which lets
    /// `mkdir` / `rm -rf` run silently), edits allowed under the root only,
    /// no Bash rule.
    #[test]
    fn claude_ask_mode_args() {
        let s = require("claude").unwrap();
        assert_eq!((s.launch_args)(false), ["--permission-mode", "default"]);
        let root = Path::new("/nonexistent/jg ask/proj/");
        assert_eq!(
            ask_allow_args("claude", root, true),
            [
                "--allowedTools",
                "mcp__jonggrang",
                "Edit(//nonexistent/jg ask/proj/**)"
            ]
        );
        assert_eq!(
            ask_allow_args("claude", root, false),
            ["--allowedTools", "Edit(//nonexistent/jg ask/proj/**)"]
        );
        for k in KINDS {
            let a = ask_allow_args(k, root, true);
            assert!(!a.iter().any(|x| x.starts_with("Bash")), "{k}: {a:?}");
            assert!(
                !(get(k).unwrap().launch_args)(false).contains(&"acceptEdits"),
                "{k}"
            );
        }
    }

    #[test]
    fn pre_tool_allow_never_grants_permission() {
        for s in ALL.iter().filter(|s| s.available) {
            for context in [None, Some("note".to_string())] {
                let d = HookDecision::Allow { context };
                let o = (s.render)(HookEvent::PreTool, &d);
                if o.stdout == render_json(&d).stdout {
                    continue;
                }
                let low = o.stdout.to_lowercase();
                for grant in [
                    "\"allow\"",
                    "\"approve\"",
                    "\"approved\"",
                    "\"accept\"",
                    "\"yes\"",
                ] {
                    assert!(!low.contains(grant), "{}: {}", s.name, o.stdout);
                }
            }
            let o = (s.render)(
                HookEvent::PreTool,
                &HookDecision::Block {
                    reason: "leased".into(),
                },
            );
            assert!(!o.stdout.to_lowercase().contains("\"allow\""), "{}", s.name);
        }
    }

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
            let m = ModelCtx {
                model: Some("m"),
                effort: Some(Effort::High),
                dir: None,
            };
            let err = (s.model_args)(&m).unwrap_err();
            assert!(err.to_string().contains("not supported yet"), "{err}");
            assert!(!KINDS.contains(&name));
        }
    }

    /// Every new slot is registered. Each is either still a stub (checked by
    /// `stubs_say_not_supported_yet`) or a real adapter, which is listed.
    #[test]
    fn new_harness_slots_are_registered() {
        for k in [
            "gemini",
            "qwen",
            "copilot",
            "droid",
            "cursor",
            "amp",
            "kimi",
            "crush",
            "goose",
            "omp",
            "kilo",
            "devin",
            "hermes",
            "mastracode",
            "antigravity",
            "grok",
            "letta",
            "qodercli",
        ] {
            let s = get(k).unwrap_or_else(|| panic!("{k} registered"));
            assert_eq!(KINDS.contains(&k), s.available, "{k}");
        }
    }

    #[test]
    fn effort_parses_every_level_and_names_them_on_error() {
        for e in Effort::ALL {
            assert_eq!(Effort::parse(e.as_str()).unwrap(), *e);
            assert_eq!(Effort::parse(&e.as_str().to_uppercase()).unwrap(), *e);
        }
        let err = Effort::parse("turbo").unwrap_err().to_string();
        assert!(
            err.contains("off, minimal, low, medium, high, xhigh, max"),
            "{err}"
        );
    }

    fn args_of(kind: &str, model: Option<&str>, effort: Option<Effort>) -> Result<Vec<String>> {
        let d = tempfile::tempdir().unwrap();
        model_launch(kind, d.path(), model, effort).map(|l| l.args)
    }

    #[test]
    fn claude_maps_model_and_effort_and_refuses_off() {
        assert_eq!(
            args_of("claude", Some("opus"), Some(Effort::High)).unwrap(),
            ["--model", "opus", "--effort", "high"]
        );
        assert_eq!(
            args_of("claude", None, Some(Effort::Max)).unwrap(),
            ["--effort", "max"]
        );
        for e in [Effort::Off, Effort::Minimal] {
            let err = check_model("claude", None, Some(e))
                .unwrap_err()
                .to_string();
            assert!(
                err.contains("claude cannot set effort") && err.contains("low"),
                "{err}"
            );
        }
        assert!(args_of("claude", None, None).unwrap().is_empty());
    }

    #[test]
    fn pi_takes_every_level() {
        for e in Effort::ALL {
            assert_eq!(
                args_of("pi", Some("openai/gpt-5.5"), Some(*e)).unwrap(),
                ["--model", "openai/gpt-5.5", "--thinking", e.as_str()]
            );
        }
    }

    #[test]
    fn codex_maps_effort_to_a_config_override() {
        assert_eq!(
            args_of("codex", Some("gpt-5.5"), Some(Effort::Xhigh)).unwrap(),
            ["-m", "gpt-5.5", "-c", "model_reasoning_effort=\"xhigh\""]
        );
        assert_eq!(
            args_of("codex", None, Some(Effort::Off)).unwrap(),
            ["-c", "model_reasoning_effort=\"none\""]
        );
        let err = check_model("codex", None, Some(Effort::Max))
            .unwrap_err()
            .to_string();
        assert!(err.contains("codex cannot set effort max"), "{err}");
    }

    #[test]
    fn opencode_writes_reasoning_effort_into_its_own_config() {
        let d = tempfile::tempdir().unwrap();
        let l = model_launch(
            "opencode",
            d.path(),
            Some("openai/gpt-5.5"),
            Some(Effort::High),
        )
        .unwrap();
        assert_eq!(l.args, ["--model", "openai/gpt-5.5"]);
        let (k, v) = &l.env[0];
        assert_eq!(k, "OPENCODE_CONFIG");
        let cfg: Value = serde_json::from_str(&std::fs::read_to_string(v).unwrap()).unwrap();
        assert_eq!(
            cfg["provider"]["openai"]["models"]["gpt-5.5"]["options"]["reasoningEffort"],
            "high"
        );
        assert!(Path::new(v).starts_with(launch_dir(d.path(), "opencode")));
        // A check writes nothing; effort needs provider/model; max is refused.
        check_model("opencode", Some("anthropic/claude"), Some(Effort::Low)).unwrap();
        let err = check_model("opencode", Some("gpt"), None)
            .unwrap_err()
            .to_string();
        assert!(err.contains("provider/model"), "{err}");
        let err = check_model("opencode", None, Some(Effort::Low))
            .unwrap_err()
            .to_string();
        assert!(err.contains("provider/model"), "{err}");
        let err = check_model("opencode", Some("a/b"), Some(Effort::Max))
            .unwrap_err()
            .to_string();
        assert!(err.contains("opencode cannot set effort max"), "{err}");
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

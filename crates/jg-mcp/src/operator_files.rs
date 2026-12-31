//! The operator's `diff` and `files_read`: size-limited, inside a project in
//! scope, and never a file the hook's secret rules refuse (env files,
//! credentials, the bot store, local-mcp.toml). The files and git tab
//! tools (`files_list`, `grep`, `git_*`) live in the submodules; this file
//! holds their shared guards and the git runner.
use crate::operator::Operator;
use crate::operator_tools::resolve;
use crate::{opt_str, req_str, ToolOut};
use serde_json::{Map, Value};
use std::io::Read;
use std::path::{Path, PathBuf};

mod defs;
mod git;
mod list;
pub use defs::{confirm_reason, defs, docs};

#[cfg(test)]
#[path = "tests_operator_files.rs"]
mod tests;

/// Run a tool of the files/git tab if this module owns it (already gated).
pub(crate) fn call(op: &Operator, name: &str, args: &Map<String, Value>) -> Option<ToolOut> {
    Some(match name {
        "files_list" => list::files_list(op, args),
        "grep" => list::grep(op, args),
        "git_status" => git::status_tool(op, args),
        "git_log" => git::log(op, args),
        "git_branches" => git::branches(op, args),
        "git_diff" => git::diff_tool(op, args),
        "git_stage" => git::stage(op, args, true),
        "git_unstage" => git::stage(op, args, false),
        "git_commit" => git::commit(op, args),
        "git_branch_switch" => git::switch(op, args),
        _ => return None,
    })
}

/// Pathspecs that keep env files and the local MCP registry out of git's
/// output (the same as `diff`).
pub(crate) const SECRET_EXCLUDES: &[&str] = &[
    ":(exclude,glob)**/.env",
    ":(exclude,glob)**/.env.*",
    ":(exclude,glob)**/local-mcp.toml",
];

/// Is `rel` (relative to `root`) a file the operator never shows: env
/// files, credentials and keys, protected stores, local-mcp.toml?
pub(crate) fn is_secret(root: &Path, rel: &str) -> bool {
    rel.split('/').any(|c| c == "local-mcp.toml")
        || jg_hook::security::check_sensitive_file_for(Some(rel), None, root, true).is_some()
        || jg_hook::protected::check_path(Some(rel), None, root, false).is_some()
}

/// A path argument made safe: relative, no `..`, not a secret, and (when
/// it exists) resolving inside the project. "" and "." mean the root.
pub(crate) fn inside(root: &Path, rel: &str) -> Result<String, String> {
    let rel = rel.trim().trim_start_matches("./").trim_end_matches('/');
    if rel.is_empty() || rel == "." {
        return Ok(String::new());
    }
    if Path::new(rel).is_absolute() {
        return Err("path must be relative to the project root".into());
    }
    // `:/`, `:(top)`, `:(glob)…`: git pathspec magic escapes the root.
    if rel.starts_with(':') {
        return Err(format!("refused: {rel} is not a plain path"));
    }
    if rel.split('/').any(|c| c == "..") {
        return Err(format!("refused: {rel} is outside the project"));
    }
    if is_secret(root, rel) {
        return Err(format!("refused: {rel} is a protected file"));
    }
    if let Ok(real) = std::fs::canonicalize(root.join(rel)) {
        let base = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
        if !real.starts_with(&base) {
            return Err(format!("refused: {rel} is outside the project"));
        }
        if let Ok(r) = real.strip_prefix(&base) {
            let r = r.to_string_lossy();
            if !r.is_empty() && is_secret(&base, &r) {
                return Err(format!("refused: {rel} is a protected file"));
            }
        }
    }
    Ok(rel.to_string())
}

/// A path checked by [`inside`] as a git pathspec: `.` for the root, else
/// `:(literal)<rel>` so no glob or magic in the name is interpreted.
pub(crate) fn spec(rel: &str) -> String {
    if rel.is_empty() || rel == "." {
        ".".into()
    } else {
        format!(":(literal){rel}")
    }
}

/// A whole-number argument: `def` when absent, at most `cap`.
pub(crate) fn num(args: &Map<String, Value>, key: &str, def: u64, cap: u64) -> Result<u64, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(def),
        Some(v) => v
            .as_u64()
            .map(|n| n.min(cap))
            .ok_or_else(|| format!("{key} must be a whole number")),
    }
}

/// A boolean argument, false when absent.
pub(crate) fn flag(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("{key} must be true or false")),
    }
}

/// A non-empty list of path arguments, each checked by [`inside`].
pub(crate) fn paths(root: &Path, args: &Map<String, Value>) -> Result<Vec<String>, String> {
    let list: Vec<String> = match args.get("paths") {
        Some(Value::Array(a)) => a
            .iter()
            .map(|p| {
                p.as_str()
                    .map(str::to_string)
                    .ok_or("argument `paths` must be a list of strings".to_string())
            })
            .collect::<Result<_, _>>()?,
        Some(Value::String(s)) => vec![s.clone()],
        _ => return Err("missing required argument `paths`".into()),
    };
    let mut out = Vec::new();
    for p in &list {
        let rel = inside(root, p)?;
        out.push(if rel.is_empty() { ".".into() } else { rel });
    }
    if out.is_empty() {
        return Err("paths is empty".into());
    }
    Ok(out)
}

/// git in a project: `-C root`, no prompts, C locale. Calls take no
/// optional locks, so reads never fight the team's own git use.
pub(crate) struct Git {
    pub root: PathBuf,
}

impl Git {
    /// The project's git repository; Err when it is none.
    pub fn open(root: &Path) -> Result<Git, String> {
        let g = Git {
            root: root.to_path_buf(),
        };
        match g.run(&["rev-parse", "--is-inside-work-tree"]) {
            Ok(o) if o.trim() == "true" => Ok(g),
            _ => Err(format!("{} is not a git repository", root.display())),
        }
    }

    pub fn cmd(&self) -> std::process::Command {
        let mut c = std::process::Command::new("git");
        c.arg("-C")
            .arg(&self.root)
            .args(["-c", "core.quotepath=off", "-c", "color.ui=false"])
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null());
        c
    }

    /// Run git; stdout on success, git's message on failure.
    pub fn run(&self, args: &[&str]) -> Result<String, String> {
        let out = self
            .cmd()
            .args(args)
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if !out.status.success() {
            let what = args.first().copied().unwrap_or("");
            return Err(format!(
                "git {what} failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Does HEAD name a commit (false on an unborn branch)?
    pub fn has_head(&self) -> bool {
        self.run(&["rev-parse", "--verify", "-q", "HEAD"]).is_ok()
    }

    /// The project root's path inside the repository (`sub/dir/` or "").
    pub fn prefix(&self) -> String {
        self.run(&["rev-parse", "--show-prefix"])
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    }
}

/// Default and largest `max_bytes`.
pub const MAX_BYTES: u64 = 64 * 1024;
pub const MAX_BYTES_CAP: u64 = 512 * 1024;

fn max_bytes(args: &Map<String, Value>) -> Result<usize, String> {
    Ok(match args.get("max_bytes") {
        None | Some(Value::Null) => MAX_BYTES,
        Some(v) => v
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("max_bytes must be a positive whole number")?
            .min(MAX_BYTES_CAP),
    } as usize)
}

/// `text` cut to `max` bytes (on a char boundary), with a note when cut.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n… (cut at {max} of {} bytes; raise max_bytes)",
        &text[..end],
        text.len()
    )
}

/// Why `files_read` refuses `rel` in `root`, if it does.
pub fn read_refusal(root: &Path, rel: &str) -> Option<String> {
    let secret = jg_hook::security::check_sensitive_file_for(Some(rel), None, root, true)
        .or_else(|| jg_hook::protected::check_path(Some(rel), None, root, false));
    if let Some(why) = secret {
        return Some(format!("refused: {why}"));
    }
    if rel.split('/').any(|c| c == "local-mcp.toml") {
        return Some("refused: the local MCP registry is never read by the operator".into());
    }
    let Ok(real) = std::fs::canonicalize(root.join(rel)) else {
        return Some(format!("no file {rel} in {}", root.display()));
    };
    let root = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    if !real.starts_with(&root) {
        return Some(format!("refused: {rel} is outside the project"));
    }
    let name = real.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if name == "local-mcp.toml" {
        return Some("refused: the local MCP registry is never read by the operator".into());
    }
    // The resolved target too (a symlink into a secret).
    let shown = real.to_string_lossy();
    if let Some(why) = jg_hook::security::check_sensitive_file_for(Some(&shown), None, &root, true)
    {
        return Some(format!("refused: {why}"));
    }
    None
}

pub(crate) fn read(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let rel = req_str(args, "path")?;
    let rel = rel.trim_start_matches("./").to_string();
    if Path::new(&rel).is_absolute() {
        return Err("path must be relative to the project root".into());
    }
    if let Some(why) = read_refusal(&root, &rel) {
        return Err(why);
    }
    let path = root.join(&rel);
    if path.is_dir() {
        return Err(format!("{rel} is a directory"));
    }
    let max = max_bytes(args)?;
    let f = std::fs::File::open(&path).map_err(|e| format!("cannot read {rel}: {e}"))?;
    let size = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut buf = Vec::new();
    f.take(max as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("cannot read {rel}: {e}"))?;
    if buf.contains(&0) {
        return Err(format!("{rel} is not a text file"));
    }
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if size > max as u64 {
        text.push_str(&format!(
            "\n… (first {max} of {size} bytes; raise max_bytes)"
        ));
    }
    Ok(text)
}

pub(crate) fn diff(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let max = max_bytes(args)?;
    if let Some(task) = opt_str(args, "task")?.filter(|t| !t.trim().is_empty()) {
        let argv: Vec<String> = vec![
            "--root".into(),
            root.display().to_string(),
            "diff".into(),
            "--json".into(),
            "--".into(),
            task,
        ];
        return Ok(cut(&(op.cli)(&argv)?, max));
    }
    // Env files never leave the machine, even when tracked.
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(&root)
        .args([
            "diff",
            "--no-color",
            "--no-ext-diff",
            "HEAD",
            "--",
            ".",
            ":(exclude,glob)**/.env",
            ":(exclude,glob)**/.env.*",
            ":(exclude,glob)**/local-mcp.toml",
        ])
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git diff failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(if text.trim().is_empty() {
        "(no changes against HEAD)".into()
    } else {
        cut(&text, max)
    })
}

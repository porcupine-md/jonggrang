//! The operator's `diff` and `files_read`: size-limited, inside a project in
//! scope, and never a file the hook's secret rules refuse (env files,
//! credentials, the bot store, local-mcp.toml).
use crate::operator::Operator;
use crate::operator_tools::resolve;
use crate::{opt_str, req_str, ToolOut};
use serde_json::{Map, Value};
use std::io::Read;
use std::path::Path;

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

//! `files_list` (a paged tree walk with git flags) and `grep` (git grep,
//! capped). Secrets are left out of both, never just masked.
use super::{flag, inside, is_secret, num, Git, SECRET_EXCLUDES};
use crate::operator::Operator;
use crate::operator_tools::resolve;
use crate::{opt_str, pretty, req_str, ToolOut};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Entries walked at most, whatever the paging: a deep `target/` stops here.
pub const WALK_CAP: usize = 20_000;
pub const DEPTH_CAP: u64 = 8;
pub const LIMIT_CAP: u64 = 2_000;
pub const GREP_CAP: u64 = 1_000;
/// A matched line longer than this is shortened.
pub const GREP_LINE_CHARS: usize = 400;

/// git's two-letter status of each changed file under the project root
/// (paths relative to the root), untracked as `??`. Empty outside git.
fn git_flags(root: &Path) -> HashMap<String, String> {
    let mut m = HashMap::new();
    let Ok(g) = Git::open(root) else {
        return m;
    };
    let prefix = g.prefix();
    let Ok(out) = g.run(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--",
        ".",
    ]) else {
        return m;
    };
    let mut recs = out.split('\0');
    while let Some(r) = recs.next() {
        if r.len() < 4 {
            continue;
        }
        let (xy, path) = (&r[..2], &r[3..]);
        if xy.starts_with('R') || xy.starts_with('C') {
            recs.next(); // the original path
        }
        let rel = path.strip_prefix(prefix.as_str()).unwrap_or(path);
        m.insert(rel.to_string(), xy.to_string());
    }
    m
}

struct Walk<'a> {
    root: &'a Path,
    hidden: bool,
    depth: u64,
    flags: &'a HashMap<String, String>,
    out: Vec<Value>,
    capped: bool,
}

impl Walk<'_> {
    fn dir(&mut self, rel: &str, level: u64) {
        let Ok(rd) = std::fs::read_dir(self.root.join(rel)) else {
            return;
        };
        let mut items: Vec<(bool, String, std::fs::Metadata)> = rd
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let md = e.path().symlink_metadata().ok()?;
                Some((md.is_dir(), name, md))
            })
            .collect();
        // Folders first, then by name.
        items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        for (is_dir, name, md) in items {
            if name == ".git" || (!self.hidden && name.starts_with('.')) {
                continue;
            }
            let path = if rel.is_empty() {
                name.clone()
            } else {
                format!("{rel}/{name}")
            };
            if is_secret(self.root, &path) {
                continue;
            }
            if self.out.len() >= WALK_CAP {
                self.capped = true;
                return;
            }
            let kind = if md.file_type().is_symlink() {
                "symlink"
            } else if is_dir {
                "dir"
            } else {
                "file"
            };
            let mtime = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            let mut e = json!({"path": path, "name": name, "type": kind, "mtime": mtime});
            if kind == "file" {
                e["size"] = json!(md.len());
            }
            if let Some(xy) = self.flags.get(&path) {
                e["git"] = json!(xy);
            } else if is_dir {
                let pre = format!("{path}/");
                if self.flags.keys().any(|k| k.starts_with(&pre)) {
                    e["git_changed"] = json!(true);
                }
            }
            self.out.push(e);
            if is_dir && level + 1 < self.depth {
                self.dir(&path, level + 1);
            }
        }
    }
}

pub(crate) fn files_list(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let rel = inside(&root, &opt_str(args, "path")?.unwrap_or_default())?;
    let dir = root.join(&rel);
    if !dir.is_dir() {
        return Err(if dir.exists() {
            format!("{rel} is not a directory")
        } else {
            format!("no directory {rel} in {}", root.display())
        });
    }
    let depth = num(args, "depth", 1, DEPTH_CAP)?.max(1);
    let offset = num(args, "offset", 0, u64::MAX)? as usize;
    let limit = num(args, "limit", 500, LIMIT_CAP)?.max(1) as usize;
    let flags = git_flags(&root);
    let mut w = Walk {
        root: &root,
        hidden: flag(args, "include_hidden")?,
        depth,
        flags: &flags,
        out: Vec::new(),
        capped: false,
    };
    w.dir(&rel, 0);
    let total = w.out.len();
    let entries: Vec<Value> = w.out.into_iter().skip(offset).take(limit).collect();
    let mut v = json!({
        "path": rel,
        "depth": depth,
        "total": total,
        "offset": offset,
        "entries": entries,
    });
    if offset + limit < total {
        v["next_offset"] = json!(offset + limit);
    }
    if w.capped {
        v["capped"] = json!(true);
    }
    Ok(pretty(&v))
}

pub(crate) fn grep(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let pattern = req_str(args, "pattern")?;
    if pattern.is_empty() {
        return Err("pattern is empty".into());
    }
    let rel = inside(&root, &opt_str(args, "path")?.unwrap_or_default())?;
    let max = num(args, "max", 100, GREP_CAP)?.max(1) as usize;
    let g = Git { root: root.clone() };
    let in_git = Git::open(&root).is_ok();
    let mut cmd = g.cmd();
    cmd.args(["grep", "-n", "-I", "--no-color", "-z"]);
    if in_git {
        cmd.arg("--untracked");
    } else {
        cmd.arg("--no-index");
    }
    cmd.arg(if flag(args, "fixed")? { "-F" } else { "-E" });
    if flag(args, "ignore_case")? {
        cmd.arg("-i");
    }
    cmd.args(["-e", &pattern, "--"]);
    cmd.arg(if rel.is_empty() { "." } else { &rel });
    cmd.args(SECRET_EXCLUDES);
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("cannot run git: {e}"))?;
    let stdout = child.stdout.take().ok_or("cannot run git grep")?;
    let mut matches = Vec::new();
    let mut truncated = false;
    for line in BufReader::new(stdout).split(b'\n') {
        let Ok(line) = line else { break };
        let line = String::from_utf8_lossy(&line);
        let mut parts = line.splitn(3, '\0');
        let (Some(path), Some(n), Some(text)) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        if is_secret(&root, path) {
            continue;
        }
        if matches.len() >= max {
            truncated = true;
            break;
        }
        let text: String = if text.chars().count() > GREP_LINE_CHARS {
            format!(
                "{}…",
                text.chars().take(GREP_LINE_CHARS).collect::<String>()
            )
        } else {
            text.to_string()
        };
        matches.push(json!({"path": path, "line": n.parse::<u64>().unwrap_or(0), "text": text}));
    }
    if truncated {
        let _ = child.kill();
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    // 1: no match; killed: we stopped it.
    if !truncated && !out.status.success() && out.status.code() != Some(1) {
        return Err(format!(
            "grep failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(pretty(&json!({
        "pattern": pattern,
        "path": rel,
        "matches": matches,
        "truncated": truncated,
    })))
}

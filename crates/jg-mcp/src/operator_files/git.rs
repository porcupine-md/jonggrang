//! The git tab: status, log, branches and a structured, paged diff (read
//! tools), and stage, unstage, commit and branch switch (control mode).
//! Paths are relative to the project root; secrets never show up.
use super::{flag, inside, is_secret, num, paths, spec, Git, SECRET_EXCLUDES};
use crate::operator::Operator;
use crate::operator_tools::resolve;
use crate::{opt_str, pretty, req_str, ToolOut};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::Path;

pub const LOG_CAP: u64 = 500;
pub const DIFF_BYTES: u64 = 64 * 1024;
pub const DIFF_BYTES_CAP: u64 = 1024 * 1024;
pub const DIFF_FILES_CAP: u64 = 500;
/// The whole patch git may print before the rest is listed without hunks.
const PATCH_READ_CAP: usize = 32 * 1024 * 1024;

fn word(c: char) -> &'static str {
    match c {
        'M' => "modified",
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        'T' => "typechange",
        'U' => "conflicted",
        _ => "changed",
    }
}

/// `git status` as JSON: branch, upstream, ahead/behind, staged, unstaged,
/// untracked and conflicted files.
pub(crate) fn status(root: &Path) -> Result<Value, String> {
    let g = Git::open(root)?;
    let prefix = g.prefix();
    let out = g.run(&[
        "status",
        "--porcelain=v2",
        "--branch",
        "-z",
        "--untracked-files=all",
        "--",
        ".",
    ])?;
    let strip = |p: &str| p.strip_prefix(prefix.as_str()).unwrap_or(p).to_string();
    let mut v = json!({
        "branch": null, "detached": false, "commit": null, "upstream": null,
        "ahead": 0, "behind": 0,
        "staged": [], "unstaged": [], "untracked": [], "conflicted": [],
    });
    let (mut staged, mut unstaged, mut untracked, mut conflicted) =
        (vec![], vec![], vec![], vec![]);
    let mut recs = out.split('\0');
    while let Some(r) = recs.next() {
        if let Some(h) = r.strip_prefix("# ") {
            let (k, val) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" if val != "(initial)" => v["commit"] = json!(val),
                "branch.head" if val == "(detached)" => v["detached"] = json!(true),
                "branch.head" => v["branch"] = json!(val),
                "branch.upstream" => v["upstream"] = json!(val),
                "branch.ab" => {
                    for n in val.split(' ') {
                        if let Some(a) = n.strip_prefix('+') {
                            v["ahead"] = json!(a.parse::<u64>().unwrap_or(0));
                        } else if let Some(b) = n.strip_prefix('-') {
                            v["behind"] = json!(b.parse::<u64>().unwrap_or(0));
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let kind = r.chars().next().unwrap_or(' ');
        match kind {
            '1' | '2' => {
                let n = if kind == '1' { 8 } else { 9 };
                let f: Vec<&str> = r.splitn(n + 1, ' ').collect();
                let (Some(xy), Some(path)) = (f.get(1), f.get(n)) else {
                    continue;
                };
                let orig = if kind == '2' { recs.next() } else { None };
                let path = strip(path);
                if is_secret(root, &path) {
                    continue;
                }
                let mut xy = xy.chars();
                let (x, y) = (xy.next().unwrap_or('.'), xy.next().unwrap_or('.'));
                let entry = |c: char| {
                    let mut e = json!({"path": path, "status": word(c)});
                    if let Some(o) = orig {
                        e["from"] = json!(strip(o));
                    }
                    e
                };
                if x != '.' {
                    staged.push(entry(x));
                }
                if y != '.' {
                    unstaged.push(entry(y));
                }
            }
            'u' => {
                if let Some(path) = r.splitn(11, ' ').nth(10) {
                    let path = strip(path);
                    if !is_secret(root, &path) {
                        conflicted.push(json!(path));
                    }
                }
            }
            '?' => {
                let path = strip(&r[2..]);
                if !is_secret(root, &path) {
                    untracked.push(json!(path));
                }
            }
            _ => {}
        }
    }
    v["staged"] = json!(staged);
    v["unstaged"] = json!(unstaged);
    v["untracked"] = json!(untracked);
    v["conflicted"] = json!(conflicted);
    Ok(v)
}

pub(crate) fn status_tool(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    Ok(pretty(&status(&root)?))
}

pub(crate) fn log(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let g = Git::open(&root)?;
    let n = num(args, "n", 30, LOG_CAP)?.max(1);
    let offset = num(args, "offset", 0, u64::MAX)?;
    let rel = inside(&root, &opt_str(args, "path")?.unwrap_or_default())?;
    if !g.has_head() {
        return Ok(pretty(&json!({"commits": [], "offset": offset})));
    }
    let (n_s, skip) = (format!("-n{n}"), format!("--skip={offset}"));
    let path = spec(&rel);
    let out = g.run(&[
        "log",
        &n_s,
        &skip,
        "--format=%H%x1f%h%x1f%an%x1f%aI%x1f%P%x1f%s%x1e",
        "--",
        &path,
    ])?;
    let commits: Vec<Value> = out
        .split('\x1e')
        .filter_map(|r| {
            let f: Vec<&str> = r.trim_start_matches('\n').split('\x1f').collect();
            let [hash, short, author, date, parents, subject] = f[..] else {
                return None;
            };
            Some(json!({
                "commit": hash, "short": short, "author": author, "date": date,
                "parents": parents.split_whitespace().collect::<Vec<_>>(),
                "subject": subject,
            }))
        })
        .collect();
    let mut v = json!({"offset": offset, "commits": commits});
    if commits_len(&v) as u64 == n {
        v["next_offset"] = json!(offset + n);
    }
    Ok(pretty(&v))
}

fn commits_len(v: &Value) -> usize {
    v["commits"].as_array().map_or(0, Vec::len)
}

pub(crate) fn branches(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let g = Git::open(&root)?;
    let mut refs = vec!["refs/heads"];
    if flag(args, "remotes")? {
        refs.push("refs/remotes");
    }
    let mut a = vec![
        "for-each-ref",
        "--format=%(refname)%1f%(refname:short)%1f%(HEAD)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(committerdate:iso-strict)%1f%(subject)",
    ];
    a.extend(refs);
    let out = g.run(&a)?;
    let current = g
        .run(&["branch", "--show-current"])
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    let list: Vec<Value> = out
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\x1f').collect();
            let [full, name, head, commit, upstream, track, date, subject] = f[..] else {
                return None;
            };
            if full.ends_with("/HEAD") && full.starts_with("refs/remotes/") {
                return None;
            }
            let (mut ahead, mut behind) = (0u64, 0u64);
            for part in track.split(", ") {
                if let Some(n) = part.strip_prefix("ahead ") {
                    ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix("behind ") {
                    behind = n.parse().unwrap_or(0);
                }
            }
            Some(json!({
                "name": name,
                "remote": full.starts_with("refs/remotes/"),
                "current": head == "*",
                "commit": commit,
                "upstream": (!upstream.is_empty()).then_some(upstream),
                "upstream_gone": track == "gone",
                "ahead": ahead, "behind": behind,
                "date": date, "subject": subject,
            }))
        })
        .collect();
    Ok(pretty(&json!({
        "current": (!current.is_empty()).then_some(current),
        "branches": list,
    })))
}

/// One file of a parsed patch: its hunks' lines.
struct Hunk {
    header: String,
    old_start: u64,
    old_lines: u64,
    new_start: u64,
    new_lines: u64,
    lines: Vec<String>,
}

/// `@@ -a,b +c,d @@ ctx` → (a, b, c, d).
fn hunk_range(h: &str) -> (u64, u64, u64, u64) {
    let mut it = h.split(' ').skip(1);
    let parse = |s: Option<&str>, sign: char| {
        let s = s.and_then(|s| s.strip_prefix(sign)).unwrap_or("0");
        let (a, b) = s.split_once(',').unwrap_or((s, "1"));
        (a.parse().unwrap_or(0), b.parse().unwrap_or(1))
    };
    let (a, b) = parse(it.next(), '-');
    let (c, d) = parse(it.next(), '+');
    (a, b, c, d)
}

/// The patch split per file (at `diff --git`), each file's hunks.
fn parse_patch(text: &str) -> Vec<Vec<Hunk>> {
    let mut files: Vec<Vec<Hunk>> = Vec::new();
    for line in text.split('\n') {
        if line.starts_with("diff --git ") {
            files.push(Vec::new());
            continue;
        }
        let Some(file) = files.last_mut() else {
            continue;
        };
        if line.starts_with("@@ ") {
            let (old_start, old_lines, new_start, new_lines) = hunk_range(line);
            file.push(Hunk {
                header: line.to_string(),
                old_start,
                old_lines,
                new_start,
                new_lines,
                lines: Vec::new(),
            });
        } else if let Some(h) = file.last_mut() {
            if line.starts_with([' ', '+', '-', '\\']) {
                h.lines.push(line.to_string());
            }
        }
    }
    files
}

/// The diff arguments for `against`: head (working tree vs HEAD, the
/// default), staged (index vs HEAD) or unstaged (working tree vs index).
fn against_args(g: &Git, against: &str) -> Result<Vec<String>, String> {
    Ok(match against {
        "" | "head" => {
            if g.has_head() {
                vec!["HEAD".into()]
            } else {
                let empty = g.run(&["hash-object", "-t", "tree", "--stdin"])?;
                vec![empty.trim().to_string()]
            }
        }
        "staged" => vec!["--cached".into()],
        "unstaged" => vec![],
        other => {
            return Err(format!(
                "against must be head, staged or unstaged, not {other}"
            ))
        }
    })
}

pub(crate) fn diff(root: &Path, args: &Map<String, Value>) -> Result<Value, String> {
    let g = Git::open(root)?;
    let against = opt_str(args, "against")?.unwrap_or_default();
    let base = against_args(&g, against.trim())?;
    let rel = inside(root, &opt_str(args, "path")?.unwrap_or_default())?;
    let offset = num(args, "offset", 0, u64::MAX)? as usize;
    let max_bytes = num(args, "max_bytes", DIFF_BYTES, DIFF_BYTES_CAP)?.max(1) as usize;
    let max_files = num(args, "max_files", 100, DIFF_FILES_CAP)?.max(1) as usize;
    let common = |extra: &[&str]| -> Vec<String> {
        let mut a: Vec<String> = ["diff", "--no-ext-diff", "--no-textconv", "-M", "--relative"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        a.extend(extra.iter().map(|s| s.to_string()));
        a.extend(base.iter().cloned());
        a.push("--".into());
        a.push(spec(&rel));
        a.extend(SECRET_EXCLUDES.iter().map(|s| s.to_string()));
        a
    };
    let run = |a: Vec<String>| {
        let refs: Vec<&str> = a.iter().map(String::as_str).collect();
        g.run(&refs)
    };
    // The file list: numstat (counts, binary, renames) and name-status.
    let numstat = run(common(&["--numstat", "-z"]))?;
    let names = run(common(&["--name-status", "-z"]))?;
    let mut status: Vec<char> = Vec::new();
    {
        let mut it = names.split('\0').filter(|s| !s.is_empty());
        while let Some(st) = it.next() {
            let c = st.chars().next().unwrap_or('M');
            it.next();
            if c == 'R' || c == 'C' {
                it.next();
            }
            status.push(c);
        }
    }
    struct File {
        path: String,
        from: Option<String>,
        add: Option<u64>,
        del: Option<u64>,
        status: char,
    }
    let mut files: Vec<File> = Vec::new();
    {
        let mut it = numstat.split('\0');
        let mut k = 0;
        while let Some(rec) = it.next() {
            if rec.is_empty() {
                continue;
            }
            let mut f = rec.splitn(3, '\t');
            let (Some(a), Some(d), Some(p)) = (f.next(), f.next(), f.next()) else {
                continue;
            };
            let (path, from) = if p.is_empty() {
                let from = it.next().unwrap_or("").to_string();
                (it.next().unwrap_or("").to_string(), Some(from))
            } else {
                (p.to_string(), None)
            };
            let st = status.get(k).copied().unwrap_or('M');
            k += 1;
            if is_secret(root, &path) || from.as_deref().is_some_and(|f| is_secret(root, f)) {
                continue;
            }
            files.push(File {
                path,
                from,
                add: a.parse().ok(),
                del: d.parse().ok(),
                status: st,
            });
        }
    }
    let total = files.len();
    // The patch of the page only, parsed per file in git's order.
    let page: Vec<usize> = (offset..total).take(max_files).collect();
    let mut hunks: Vec<Vec<Hunk>> = Vec::new();
    if !page.is_empty() {
        let mut a = common(&["--no-color", "-p", "--unified=3"]);
        let cut = a.iter().position(|s| s == "--").unwrap_or(a.len());
        a.truncate(cut + 1);
        for &i in &page {
            let f = &files[i];
            if let Some(from) = &f.from {
                a.push(format!(":(literal){from}"));
            }
            a.push(format!(":(literal){}", f.path));
        }
        let mut cmd = g.cmd();
        cmd.args(&a);
        let out = cmd.output().map_err(|e| format!("cannot run git: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "git diff failed: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }
        let mut bytes = out.stdout;
        bytes.truncate(PATCH_READ_CAP);
        hunks = parse_patch(&String::from_utf8_lossy(&bytes));
    }
    let mut used = 0usize;
    let mut shown = Vec::new();
    let mut hunks = hunks.into_iter();
    for &i in &page {
        let f = &files[i];
        let hs = hunks.next().unwrap_or_default();
        let size: usize = hs
            .iter()
            .map(|h| h.header.len() + h.lines.iter().map(|l| l.len() + 1).sum::<usize>())
            .sum();
        if !shown.is_empty() && used + size > max_bytes {
            break;
        }
        let mut truncated = false;
        let mut out_hunks = Vec::new();
        for h in hs {
            let room = max_bytes.saturating_sub(used);
            let mut lines = Vec::new();
            let mut cost = h.header.len();
            if cost > room && !out_hunks.is_empty() {
                truncated = true;
                break;
            }
            for l in h.lines {
                if cost + l.len() + 1 > room {
                    truncated = true;
                    break;
                }
                cost += l.len() + 1;
                lines.push(l);
            }
            used += cost;
            out_hunks.push(json!({
                "header": h.header,
                "old_start": h.old_start, "old_lines": h.old_lines,
                "new_start": h.new_start, "new_lines": h.new_lines,
                "lines": lines,
            }));
            if truncated {
                break;
            }
        }
        let binary = f.add.is_none() && f.del.is_none();
        let mut e = json!({
            "path": f.path,
            "status": word(f.status),
            "binary": binary,
            "additions": f.add.unwrap_or(0),
            "deletions": f.del.unwrap_or(0),
            "hunks": out_hunks,
        });
        if let Some(from) = &f.from {
            e["from"] = json!(from);
        }
        if truncated {
            e["truncated"] = json!(true);
        }
        shown.push(e);
        if truncated {
            break;
        }
    }
    let next = offset + shown.len();
    let mut v = json!({
        "against": if against.trim().is_empty() { "head" } else { against.trim() },
        "total_files": total,
        "offset": offset,
        "files": shown,
    });
    if next < total {
        v["next_offset"] = json!(next);
    }
    Ok(v)
}

pub(crate) fn diff_tool(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    Ok(pretty(&diff(&root, args)?))
}

/// `git_stage` / `git_unstage`: the status after.
pub(crate) fn stage(op: &Operator, args: &Map<String, Value>, add: bool) -> ToolOut {
    let root = resolve(op, args, false)?;
    let g = Git::open(&root)?;
    let specs: Vec<String> = paths(&root, args)?.iter().map(|p| spec(p)).collect();
    if !add {
        let mut a: Vec<&str> = if g.has_head() {
            vec!["restore", "--staged", "--"]
        } else {
            vec!["rm", "--cached", "-r", "-q", "--"]
        };
        a.extend(specs.iter().map(String::as_str));
        g.run(&a)?;
        return Ok(pretty(&status(&root)?));
    }
    let before = index_entries(&g, &specs)?;
    let mut a: Vec<&str> = vec!["add", "--"];
    a.extend(specs.iter().map(String::as_str));
    a.extend(SECRET_EXCLUDES);
    g.run(&a)?;
    // Keys, credentials and stores the excludes miss: put their index
    // entries back as they were before this call.
    let mut refused = Vec::new();
    for (path, entry) in index_entries(&g, &specs)? {
        if before.get(&path) == Some(&entry) || !is_secret(&root, &path) {
            continue;
        }
        match before.get(&path) {
            Some(old) => {
                let mut cmd = g.cmd();
                cmd.args(["update-index", "-z", "--index-info"])
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::piped());
                let mut child = cmd.spawn().map_err(|e| format!("cannot run git: {e}"))?;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin
                        .write_all(format!("{old}\0").as_bytes())
                        .map_err(|e| format!("cannot run git: {e}"))?;
                }
                let out = child
                    .wait_with_output()
                    .map_err(|e| format!("cannot run git: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "git update-index failed: {}",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
            }
            None => {
                g.run(&["update-index", "--force-remove", "--", &path])?;
            }
        }
        refused.push(path);
    }
    let mut v = status(&root)?;
    if !refused.is_empty() {
        v["refused"] = json!(refused);
    }
    Ok(pretty(&v))
}

/// The index entries under `specs`: path (relative to the root) → git's
/// `mode sha stage\tpath` line, the form `update-index --index-info` reads.
fn index_entries(
    g: &Git,
    specs: &[String],
) -> Result<std::collections::HashMap<String, String>, String> {
    let mut a: Vec<&str> = vec!["ls-files", "--stage", "-z", "--"];
    a.extend(specs.iter().map(String::as_str));
    let out = g.run(&a)?;
    Ok(out
        .split('\0')
        .filter_map(|rec| {
            let (_, path) = rec.split_once('\t')?;
            Some((path.to_string(), rec.to_string()))
        })
        .collect())
}

fn dirty(s: &Value) -> bool {
    ["staged", "unstaged", "conflicted"]
        .iter()
        .any(|k| s[*k].as_array().is_some_and(|a| !a.is_empty()))
}

pub(crate) fn commit(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let g = Git::open(&root)?;
    let message = req_str(args, "message")?;
    if message.trim().is_empty() {
        return Err("message is empty".into());
    }
    let staged = g.run(&["diff", "--cached", "--name-only", "-z"])?;
    if staged.trim_matches('\0').is_empty() {
        return Err("nothing staged: git_stage files first".into());
    }
    op.confirm("git_commit", confirm_reason_commit())?;
    let mut cmd = g.cmd();
    cmd.args(["commit", "-q", "-F", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("cannot run git: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(message.as_bytes())
            .map_err(|e| format!("cannot run git: {e}"))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = if msg.trim().is_empty() {
            String::from_utf8_lossy(&out.stdout).into_owned()
        } else {
            msg.into_owned()
        };
        return Err(format!("git commit failed: {}", msg.trim()));
    }
    let head = g.run(&["log", "-1", "--format=%H%x1f%h%x1f%s"])?;
    let f: Vec<&str> = head.trim_end().split('\x1f').collect();
    let s = status(&root)?;
    Ok(pretty(&json!({
        "commit": f.first(), "short": f.get(1), "subject": f.get(2),
        "branch": s["branch"],
    })))
}

fn confirm_reason_commit() -> Option<&'static str> {
    super::confirm_reason("git_commit", &Map::new())
}

pub(crate) fn switch(op: &Operator, args: &Map<String, Value>) -> ToolOut {
    let root = resolve(op, args, false)?;
    let g = Git::open(&root)?;
    let branch = req_str(args, "branch")?;
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') {
        return Err(format!("not a branch name: {branch}"));
    }
    if g.run(&["check-ref-format", "--branch", branch]).is_err() {
        return Err(format!("not a branch name: {branch}"));
    }
    let create = flag(args, "create")?;
    let s = status(&root)?;
    if dirty(&s) {
        return Err(
            "refused: the working tree has uncommitted changes (commit or discard them first)"
                .into(),
        );
    }
    // Secrets are left out of status: a changed one still makes it dirty.
    let all = g.run(&["status", "--porcelain=v1", "-uno", "-z"])?;
    if !all.trim_matches('\0').is_empty() {
        return Err(
            "refused: the working tree has uncommitted changes (commit or discard them first)"
                .into(),
        );
    }
    op.confirm(
        "git_branch_switch",
        super::confirm_reason("git_branch_switch", args),
    )?;
    let mut a = vec!["switch", "-q"];
    if create {
        a.push("-c");
    }
    a.push(branch);
    g.run(&a)?;
    Ok(pretty(&status(&root)?))
}

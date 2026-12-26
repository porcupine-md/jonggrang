//! large-read-hint (post_tool, managed agents): a read of a whole file over
//! `large_read_lines` lines (Read without offset/limit, or `cat FILE` in
//! Bash) is allowed, then answered with a hint to search or read a part.
//! At most once per file per task; it never blocks. See docs/guards.md.
use jg_proto::{HookInput, Tool};
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Default `large_read_lines` (jonggrang.yaml): files over this many lines.
pub const DEFAULT_LARGE_READ_LINES: usize = 800;

/// Range arguments a read tool may take (Claude/Pi `offset`/`limit`, others'
/// line ranges). Any of them set: the agent read a part, no hint.
const RANGE_KEYS: &[&str] = &[
    "offset",
    "limit",
    "start_line",
    "end_line",
    "line",
    "lines",
    "view_range",
    "range",
];

/// `large_read_lines:` of `<root>/jonggrang.yaml` (a top-level key), else the
/// default. 0 turns the hint off.
pub fn threshold(root: &Path) -> usize {
    std::fs::read_to_string(root.join("jonggrang.yaml"))
        .ok()
        .and_then(|s| parse_threshold(&s))
        .unwrap_or(DEFAULT_LARGE_READ_LINES)
}

fn parse_threshold(yaml: &str) -> Option<usize> {
    yaml.lines().find_map(|l| {
        let v = l.strip_prefix("large_read_lines:")?;
        let v = v.split('#').next().unwrap_or("").trim();
        v.parse().ok()
    })
}

/// Files this call read whole: a read tool's path without a range, or the
/// operands of a `cat` whose output is not piped or redirected.
pub fn whole_reads(input: &HookInput) -> Vec<String> {
    match input.tool.as_ref() {
        Some(Tool::Read) => {
            let ranged = ["tool_input", "input", "args", "arguments"]
                .iter()
                .filter_map(|k| input.raw.get(*k))
                .any(|ti| {
                    RANGE_KEYS
                        .iter()
                        .any(|r| ti.get(*r).is_some_and(|v| !v.is_null()))
                });
            if ranged {
                return Vec::new();
            }
            input.file_path.iter().cloned().collect()
        }
        Some(Tool::Bash) => input
            .command
            .as_deref()
            .map(cat_operands)
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

/// Operands of every plain `cat FILE…` in `cmd` whose output reaches the
/// agent: not piped onward, not redirected, not a heredoc.
pub fn cat_operands(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let normalized = cmd
        .replace("&&", "\n")
        .replace("||", "\n")
        .replace([';', '&'], "\n");
    for list in normalized.lines() {
        let stages: Vec<&str> = list.split('|').collect();
        if stages.len() != 1 {
            continue; // piped: head, grep, wc … see only part of it
        }
        let words = shell_words(stages[0]);
        let Some(first) = words.first() else {
            continue;
        };
        if first.rsplit('/').next() != Some("cat") {
            continue;
        }
        if words.iter().any(|w| w.contains('<') || w.contains('>')) {
            continue;
        }
        let mut opts = true;
        for w in &words[1..] {
            if opts && w == "--" {
                opts = false;
            } else if opts && w.starts_with('-') && w.len() > 1 {
            } else if !w.is_empty() && !w.contains('$') && !w.contains('`') {
                out.push(w.clone());
            }
        }
    }
    out
}

/// Whitespace-separated words of `s`, with single and double quotes joining
/// and removed (`'a b'` is one word `a b`). Good enough for a hint.
fn shell_words(s: &str) -> Vec<String> {
    let (mut out, mut cur, mut quote, mut any) = (Vec::new(), String::new(), None, false);
    for c in s.chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                any = true;
            }
            (None, c) if c.is_whitespace() => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                any = false;
            }
            (None, c) => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Lines in the regular file at `p` (a last line without `\n` counts).
pub fn count_lines(p: &Path) -> Option<usize> {
    if !std::fs::metadata(p).ok()?.is_file() {
        return None;
    }
    let mut f = std::fs::File::open(p).ok()?;
    let mut buf = [0u8; 64 * 1024];
    let (mut n, mut last) = (0usize, b'\n');
    loop {
        let k = f.read(&mut buf).ok()?;
        if k == 0 {
            break;
        }
        n += buf[..k].iter().filter(|b| **b == b'\n').count();
        last = buf[k - 1];
    }
    Some(n + usize::from(last != b'\n'))
}

fn state_file(root: &Path, agent: &str) -> PathBuf {
    let safe: String = agent
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    root.join(".jonggrang")
        .join("largeread")
        .join(format!("{safe}.json"))
}

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct Seen {
    task: String,
    files: BTreeSet<String>,
}

/// The hint for this call, if it read a large file whole that `agent` has not
/// been told about during `task` (`None`: no task). Records what it hints.
pub fn hint(
    input: &HookInput,
    base: &Path,
    root: &Path,
    agent: &str,
    task: Option<&str>,
) -> Option<String> {
    let files = whole_reads(input);
    if files.is_empty() {
        return None;
    }
    let max = threshold(root);
    if max == 0 {
        return None;
    }
    let task = task.unwrap_or("-");
    let sf = state_file(root, agent);
    let mut seen: Seen = std::fs::read(&sf)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .filter(|s: &Seen| s.task == task)
        .unwrap_or_else(|| Seen {
            task: task.to_string(),
            files: BTreeSet::new(),
        });
    let mut big = Vec::new();
    for f in files {
        let p = crate::security::resolve(&f, base);
        let key = p.display().to_string();
        if seen.files.contains(&key) {
            continue;
        }
        if let Some(n) = count_lines(&p).filter(|n| *n > max) {
            seen.files.insert(key);
            big.push((f, n));
        }
    }
    if big.is_empty() {
        return None;
    }
    if let Some(d) = sf.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    if let Ok(b) = serde_json::to_vec(&seen) {
        let _ = std::fs::write(&sf, b);
    }
    let list: Vec<String> = big
        .iter()
        .map(|(f, n)| format!("'{f}' ({n} lines)"))
        .collect();
    Some(format!(
        "LARGE READ: you read {} whole (over large_read_lines = {max}). That fills your context. \
         Next time search for the symbol you need (Grep, `grep -n`), then read only that part \
         (Read with offset and limit, or `sed -n 'A,Bp' FILE`). Shown once per file per task.",
        list.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cat_operands_only_whole_unpiped_reads() {
        assert_eq!(cat_operands("cat a.rs"), ["a.rs"]);
        assert_eq!(cat_operands("cat -n a.rs b.rs"), ["a.rs", "b.rs"]);
        assert_eq!(cat_operands("cd x && /bin/cat 'a b'"), ["a b"]);
        assert_eq!(cat_operands("cat a.rs; ls"), ["a.rs"]);
        assert!(cat_operands("cat a.rs | head -50").is_empty());
        assert!(cat_operands("cat a.rs > b.rs").is_empty());
        assert!(cat_operands("cat <<EOF\nhi\nEOF").is_empty());
        assert!(cat_operands("sed -n 1,20p a.rs").is_empty());
        assert!(cat_operands("cat $F").is_empty());
    }

    #[test]
    fn threshold_from_yaml() {
        assert_eq!(
            parse_threshold("max_agents: 3\nlarge_read_lines: 1500 # x\n"),
            Some(1500)
        );
        assert_eq!(parse_threshold("  large_read_lines: 5\n"), None);
        assert_eq!(parse_threshold("tabs: []\n"), None);
    }

    #[test]
    fn counts_lines() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, "a\nb\nc").unwrap();
        assert_eq!(count_lines(&p), Some(3));
        std::fs::write(&p, "a\nb\n").unwrap();
        assert_eq!(count_lines(&p), Some(2));
        std::fs::write(&p, "").unwrap();
        assert_eq!(count_lines(&p), Some(0));
        assert_eq!(count_lines(d.path()), None);
    }
}

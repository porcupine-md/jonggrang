//! Security policies ported from v1 (`hooks/claude/block-*.sh`,
//! `commit-convention.sh`, `sanitize-output.sh`). They need no ledger and apply
//! to every session, managed or not; managed agents (`JG_AGENT` set) get the
//! stricter `.env` rule (see [`check_sensitive_file_for`]).
use regex::{Regex, RegexBuilder};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;

fn re(s: &str) -> Regex {
    Regex::new(s).expect("static regex")
}
fn re_i(s: &str) -> Regex {
    RegexBuilder::new(s)
        .case_insensitive(true)
        .build()
        .expect("static regex")
}

// ───────────────────────── command segmentation ─────────────────────────

static SUBST: LazyLock<Regex> = LazyLock::new(|| re(r"\$\(([^)]*)\)"));
static BACKTICK: LazyLock<Regex> = LazyLock::new(|| re(r"`([^`]*)`"));
static SHELL_WRAP: LazyLock<Regex> = LazyLock::new(|| re(r#"^(bash|sh|zsh|dash)\s+-c\s+['"]?"#));

/// Split a shell command into individually checkable segments: lift `$(...)`
/// and backtick contents onto their own lines, split on `&& || ; |` and
/// newlines, strip a leading `bash -c '` wrapper and surrounding quotes.
pub fn split_segments(command: &str) -> Vec<String> {
    let s = SUBST.replace_all(command, "\n$1\n");
    let s = BACKTICK.replace_all(&s, "\n$1\n");
    let s = s
        .replace(['(', ')'], " ")
        .replace("&&", "\n")
        .replace("||", "\n")
        .replace([';', '|'], "\n");
    s.lines()
        .map(|seg| {
            let seg = seg.trim();
            let seg = SHELL_WRAP.replace(seg, "");
            seg.trim()
                .trim_start_matches(['\'', '"'])
                .trim_end_matches(['\'', '"'])
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
        .collect()
}

// ───────────────────────── block-secret-commands ─────────────────────────

static EXPORT_LITERAL: LazyLock<Regex> =
    LazyLock::new(|| re(r"^export\s+[A-Za-z_][A-Za-z0-9_]*=[^$]"));
static AWS: LazyLock<Regex> =
    LazyLock::new(|| re(r"\baws\s+(configure\s+list|sts\s+get-session-token)\b"));
static GH: LazyLock<Regex> = LazyLock::new(|| re(r"\bgh\s+auth\s+(token|status)\b"));
static KUBECTL: LazyLock<Regex> = LazyLock::new(|| re(r"\bkubectl\s+config\s+view\b"));
static READER_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    re_i(concat!(
        r"\b(cat|head|tail|less|more|xxd|od|hexdump|strings|awk|sed|cp|mv|tar|zip|base64|openssl|grep|rg|fgrep|egrep|nl|tac|view|vim|vi|nano|emacs|code|subl)\b",
        r".*",
        r"(credentials|\.pem(\s|$)|\.key(\s|$)|id_rsa|id_ed25519|id_ecdsa|id_dsa|(^|[\s/])identity(\.pub)?(\s|$)|ssh_host_.*_key|\.ssh/|\.aws/credentials|authorized_keys)"
    ))
});
static ECHO_SECRET: LazyLock<Regex> =
    LazyLock::new(|| re_i(r"\becho\s+\$\{?[A-Za-z_]*(KEY|SECRET|TOKEN|PASSWORD|PASSWD|PWD)"));

/// Does this segment dump the whole environment? (`env`, `printenv`, bare
/// `set`, bare `export`/`export -p`). `env VAR=1 cmd` runs a command and is
/// allowed; v1 blocked it, which broke ordinary agent usage.
fn dumps_env(seg: &str) -> bool {
    let toks: Vec<&str> = seg.split_whitespace().collect();
    match toks.first().copied() {
        Some("printenv") => true,
        Some("env") => toks[1..].iter().all(|t| t.starts_with('-')),
        Some("set") => toks.len() == 1,
        Some("export") => toks.len() == 1 || toks[1..] == ["-p"],
        _ => false,
    }
}

/// `Some(reason)` when the Bash command may expose secrets.
pub fn check_secret_command(command: &str) -> Option<String> {
    for seg in split_segments(command) {
        if dumps_env(&seg) {
            return Some(format!(
                "DENIED: '{seg}' dumps all env vars into LLM context. Use 'run-with-secrets <profile> <cmd>' to access credentials safely."
            ));
        }
        if EXPORT_LITERAL.is_match(&seg) {
            return Some(format!(
                "DENIED: '{seg}' may export a literal secret. Use a secret manager reference instead."
            ));
        }
        if AWS.is_match(&seg) {
            return Some(format!(
                "DENIED: '{seg}' may expose AWS credentials. Use 'run-with-secrets <profile> <cmd>'."
            ));
        }
        if GH.is_match(&seg) {
            return Some(format!(
                "DENIED: '{seg}' may expose GitHub token. Use 'run-with-secrets <profile> <cmd>'."
            ));
        }
        if KUBECTL.is_match(&seg) && !seg.contains("--minify") {
            return Some(
                "DENIED: 'kubectl config view' without --minify may expose all kubeconfig data. Add the --minify flag."
                    .into(),
            );
        }
        if READER_SECRET.is_match(&seg) {
            return Some(format!(
                "DENIED: '{seg}' reads a sensitive file. Use a secret manager or an appropriate wrapper instead."
            ));
        }
        if ECHO_SECRET.is_match(&seg) {
            return Some(format!(
                "DENIED: '{seg}' prints a secret value to output. Do not expose secrets to LLM context."
            ));
        }
    }
    None
}

/// Commands that read (or copy out) the files named in their arguments.
const FILE_READERS: &[&str] = &[
    "cat", "tac", "nl", "head", "tail", "less", "more", "most", "bat", "batcat", "view", "vi",
    "vim", "nvim", "nano", "emacs", "xxd", "od", "hexdump", "strings", "base64", "base32",
    "openssl", "grep", "egrep", "fgrep", "rg", "ag", "awk", "gawk", "sed", "cut", "sort", "uniq",
    "paste", "diff", "cmp", "cp", "mv", "tar", "zip", "gzip", "source", ".", "dd", "jq", "yq",
    "tee", "column", "fold", "rev", "iconv", "envsubst", "dotenv",
];

fn unquote(t: &str) -> &str {
    t.trim_matches(|c| c == '\'' || c == '"')
}

/// `Some(reason)` when a Bash command reads a sensitive file: a reader
/// command (`cat`, `less`, `head`, `grep`, `source`, ...) with a file argument,
/// or any `< file` redirection, that `check_sensitive_file` would deny for the
/// Read tool (same predicate, so `.env.example` and git-ignored `.env` rules
/// match the Read tool exactly). `base` is the session cwd. Unmanaged rule;
/// see [`check_secret_file_read_for`].
pub fn check_secret_file_read(command: &str, base: &Path) -> Option<String> {
    check_secret_file_read_for(command, base, false)
}

/// [`check_secret_file_read`]; with `managed` the `.env` rule is the managed
/// one ([`check_sensitive_file_for`]), and a shell glob that can expand to an
/// env file (`cat .env*`, `source .env.?`) is denied too.
pub fn check_secret_file_read_for(command: &str, base: &Path, managed: bool) -> Option<String> {
    for seg in split_segments(command) {
        let toks: Vec<&str> = seg.split_whitespace().collect();
        let mut files: Vec<&str> = Vec::new();
        // `< file` / `<file` anywhere in the segment.
        for (i, t) in toks.iter().enumerate() {
            if *t == "<" {
                if let Some(f) = toks.get(i + 1) {
                    files.push(unquote(f));
                }
            } else if let Some(f) = t
                .strip_prefix('<')
                .filter(|f| !f.is_empty() && !f.starts_with(['<', '(']))
            {
                files.push(unquote(f));
            }
        }
        // Skip `sudo`, `command`, `env VAR=1`, ... prefixes to the real command.
        let mut i = 0;
        while i < toks.len()
            && (matches!(
                toks[i],
                "sudo" | "command" | "builtin" | "exec" | "env" | "nice" | "time"
            ) || (toks[i].contains('=') && !toks[i].starts_with('-')))
        {
            i += 1;
        }
        if let Some(cmd) = toks.get(i) {
            let name = cmd.rsplit('/').next().unwrap_or(cmd);
            if FILE_READERS.contains(&name) {
                for t in &toks[i + 1..] {
                    let t = unquote(t);
                    let t = t
                        .split_once('=')
                        .map(|(k, v)| if k.starts_with('-') { v } else { t })
                        .unwrap_or(t);
                    if !t.is_empty() && !t.starts_with('-') && !t.contains('$') {
                        files.push(t);
                    }
                }
            }
        }
        for f in files {
            if managed && env_glob(f) {
                return Some(format!(
                    "DENIED: '{seg}' reads a sensitive file via Bash. {}",
                    env_denial(f)
                ));
            }
            if let Some(r) = check_sensitive_file_for(Some(f), None, base, managed) {
                return Some(format!(
                    "DENIED: '{seg}' reads a sensitive file via Bash. {r}"
                ));
            }
        }
    }
    None
}

// ───────────────────────── block-sensitive-files ─────────────────────────

static EXAMPLE: LazyLock<Regex> = LazyLock::new(|| re_i(r"\.example$"));
/// Env-file templates a managed agent may read: they hold no secrets.
static ENV_TEMPLATE: LazyLock<Regex> = LazyLock::new(|| re_i(r"\.(example|sample|template)$"));
/// A shell/file glob that can match an env file: `.env*`, `**/.env.?`, ...
static ENV_GLOB: LazyLock<Regex> = LazyLock::new(|| re_i(r"(^|/)\.env[^/]*[*?\[]"));

fn env_glob(g: &str) -> bool {
    ENV_GLOB.is_match(g) && !ENV_TEMPLATE.is_match(g)
}

fn env_denial(path: &str) -> String {
    format!(
        "DENIED: '{path}' is blocked — env files hold secrets and must not enter a managed \
         agent's context, even when git-ignored. Read .env.example (or ask the human) for \
         the variable names."
    )
}
static ENV_FILE: LazyLock<Regex> =
    LazyLock::new(|| re_i(r"(^|/)(\.env(\.[^/]+)?|orcinus(\.[^/]+)?)$"));
/// (pattern, label) — v1 list. `identity` is narrowed to the SSH legacy key
/// file (`identity`, `identity.pub`) so source files like `identity.rs` pass.
const SENSITIVE: &[&str] = &[
    r"\.pem$",
    r"\.key$",
    r"(^|/)id_rsa",
    r"id_ed25519",
    r"id_ecdsa",
    r"id_dsa",
    r"(^|/)identity(\.pub)?$",
    r"ssh_host_.*_key",
    r"\bcredentials\b",
    r"\.pfx$",
    r"\.p12$",
    r"\.crt$",
    r"\.cer$",
    r"\.pkcs12$",
    r"\.jks$",
    r"\.keystore$",
    r"(^|/)\.ssh/",
    r"authorized_keys",
];
static SENSITIVE_RE: LazyLock<Vec<(Regex, &'static str)>> =
    LazyLock::new(|| SENSITIVE.iter().map(|p| (re_i(p), *p)).collect());

fn sensitive_pattern(p: &str) -> Option<&'static str> {
    SENSITIVE_RE
        .iter()
        .find(|(r, _)| r.is_match(p))
        .map(|(_, s)| *s)
}

/// Resolve symlinks so `notes.md -> ~/.ssh/id_rsa` cannot bypass. Falls back
/// to the joined path when the file does not exist yet.
pub fn resolve(path: &str, base: &Path) -> PathBuf {
    let p = Path::new(path);
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    std::fs::canonicalize(&joined).unwrap_or(joined)
}

fn git_ignored(path: &str, base: &Path) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(base)
        .args(["check-ignore", "-q", "--", path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// `Some(reason)` when the tool targets a sensitive file. `path` is the file
/// or directory argument, `glob` a file glob (Glob pattern / Grep glob);
/// `base` resolves relative paths (the session cwd). Unmanaged (v1) rule:
/// see [`check_sensitive_file_for`].
pub fn check_sensitive_file(path: Option<&str>, glob: Option<&str>, base: &Path) -> Option<String> {
    check_sensitive_file_for(path, glob, base, false)
}

/// [`check_sensitive_file`] for a managed (`managed = true`) or unmanaged
/// session. Env files (`.env`, `.env.*`):
/// - unmanaged (v1): denied unless git-ignored (the risk is committing them);
/// - managed: always denied, git-ignored or not (the risk is the secret
///   entering the LLM's context), except `*.example`, `*.sample` and
///   `*.template`; an env-matching glob (`.env*`) is denied too.
pub fn check_sensitive_file_for(
    path: Option<&str>,
    glob: Option<&str>,
    base: &Path,
    managed: bool,
) -> Option<String> {
    let path = path.filter(|s| !s.is_empty());
    let glob = glob.filter(|s| !s.is_empty());
    if let Some(path) = path {
        let resolved = resolve(path, base).to_string_lossy().into_owned();
        let candidates = [path, resolved.as_str()];
        // *.example is always allowed (both the literal and the target).
        let example = candidates.iter().all(|c| EXAMPLE.is_match(c));
        if !example {
            for c in candidates {
                if let Some(pat) = sensitive_pattern(c) {
                    return Some(format!(
                        "DENIED: Access to '{c}' is blocked — sensitive file (pattern: {pat}). Use a secret manager or an appropriate wrapper instead."
                    ));
                }
            }
            let env = candidates.iter().any(|c| ENV_FILE.is_match(c));
            let template = candidates.iter().all(|c| ENV_TEMPLATE.is_match(c));
            if managed && env && !template {
                return Some(env_denial(path));
            }
            if env && !managed && !git_ignored(path, base) {
                return Some(format!(
                    "DENIED: '{path}' is blocked — not in .gitignore. Add it to .gitignore before accessing it."
                ));
            }
        }
    }
    if let Some(g) = glob {
        if managed && (env_glob(g) || (ENV_FILE.is_match(g) && !ENV_TEMPLATE.is_match(g))) {
            return Some(env_denial(g));
        }
        if !EXAMPLE.is_match(g) {
            if let Some(pat) = sensitive_pattern(g) {
                return Some(format!(
                    "DENIED: Access to '{g}' is blocked — sensitive file (pattern: {pat}). Use a secret manager or an appropriate wrapper instead."
                ));
            }
        }
    }
    None
}

// ───────────────────────── commit-convention ─────────────────────────

/// Is this segment a `git … commit`? Skips leading `VAR=value` assignments
/// and git's global options (`-C <dir>`, `-c k=v`, `--git-dir <dir>`,
/// `--git-dir=<dir>`, `--no-pager`, …) so `git -C . commit` is caught too.
fn is_git_commit(segment: &str) -> bool {
    let mut words = segment
        .split_whitespace()
        .map(|w| w.trim_matches(['\'', '"']))
        .skip_while(|w| {
            w.split_once('=').is_some_and(|(k, _)| {
                !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        });
    if !matches!(words.next(), Some(g) if g == "git" || g.ends_with("/git")) {
        return false;
    }
    // Global options that take a separate value argument.
    const WITH_VALUE: &[&str] = &[
        "-C",
        "-c",
        "--git-dir",
        "--work-tree",
        "--namespace",
        "--exec-path",
        "--super-prefix",
        "--config-env",
        "--list-cmds",
        "--attr-source",
    ];
    while let Some(w) = words.next() {
        if WITH_VALUE.contains(&w) {
            words.next();
        } else if w.starts_with('-') {
            // `--git-dir=x`, `--no-pager`, `-p`, `-P`, `--bare`, …
        } else {
            return w == "commit";
        }
    }
    false
}

/// The `-C <dir>` options of a git segment, applied in order to `cwd`.
fn git_dir_for(segment: &str, cwd: &Path) -> PathBuf {
    let words: Vec<&str> = segment.split_whitespace().collect();
    let mut dir = cwd.to_path_buf();
    for w in words.windows(2) {
        if w[0] == "commit" {
            break;
        }
        if w[0] == "-C" {
            dir = dir.join(w[1].trim_matches(['\'', '"']));
        }
    }
    dir
}
static MSG_ARG: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?:-m|--message)\s+["']((?:[^"\\]|\\.)*)["']"#));
static FILE_ARG: LazyLock<Regex> =
    LazyLock::new(|| re(r#"--?(?:F|file)(?:\s+|\s*=\s*)["']?([^\s"']+)["']?"#));
static AMEND: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\s)--amend\b"));
static CO_AUTHOR: LazyLock<Regex> = LazyLock::new(|| re(r"(?mi)^\s*Co-authored-by:"));
const COMMIT_FIELDS: &[&str] = &["Context:", "What:", "Why:", "Tradeoff:", "Caveats:"];

fn extract_commit_message(command: &str, cwd: &Path) -> String {
    let parts: Vec<String> = MSG_ARG
        .captures_iter(command)
        .map(|c| {
            c[1].replace("\\n", "\n")
                .replace("\\t", "\t")
                .replace("\\\"", "\"")
                .replace("\\'", "'")
                .replace("\\\\", "\\")
        })
        .collect();
    if !parts.is_empty() {
        return parts.join("\n");
    }
    if let Some(c) = FILE_ARG.captures(command) {
        let f = Path::new(&c[1]);
        let f = if f.is_absolute() {
            f.to_path_buf()
        } else {
            cwd.join(f)
        };
        if let Ok(s) = std::fs::read_to_string(f) {
            return s;
        }
    }
    if AMEND.is_match(command) {
        if let Ok(o) = Command::new("git")
            .arg("-C")
            .arg(cwd)
            .args(["log", "-1", "--pretty=%B"])
            .output()
        {
            if o.status.success() {
                return String::from_utf8_lossy(&o.stdout).into_owned();
            }
        }
    }
    String::new()
}

/// `Some(reason)` when an agent commit (one with a `Co-authored-by:` trailer)
/// misses any of the five structured fields. Human commits pass.
pub fn check_commit_convention(command: &str, cwd: &Path) -> Option<String> {
    let seg = split_segments(command)
        .into_iter()
        .find(|s| is_git_commit(s))?;
    let msg = extract_commit_message(command, &git_dir_for(&seg, cwd));
    if msg.is_empty() || !CO_AUTHOR.is_match(&msg) {
        return None;
    }
    let missing: Vec<&str> = COMMIT_FIELDS
        .iter()
        .filter(|f| {
            !Regex::new(&format!("(?mi)^\\s*{}", regex::escape(f)))
                .expect("field regex")
                .is_match(&msg)
        })
        .copied()
        .collect();
    if missing.is_empty() {
        return None;
    }
    let list: String = missing.iter().map(|f| format!("  - {f}\n")).collect();
    Some(format!(
        "COMMIT CONVENTION: agent commit is missing required structured field(s):\n\n{list}\
All 5 fields are required for agent commits. Use \"none\" if a field is genuinely N/A (e.g. typo fixes, version bumps).\n\n\
Format:\n  <type>: <short summary>\n\n  Context: <narrative — feature or plan description, NOT an ID>\n  What:    <change intent in prose — don't list files>\n  Why:     <rationale for the change>\n  Tradeoff:<what was sacrificed, or 'none'>\n  Caveats: <next-agent note, or 'none'>\n\n  Co-authored-by: <agent> <email>"
    ))
}

// ───────────────────────── sanitize-output ─────────────────────────

static REDACTIONS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (re(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b"), "AWS_KEY<REDACTED>"),
        (re_i(r"(aws_secret_access_key\s*=\s*)\S+"), "${1}<REDACTED>"),
        (re_i(r"(aws_access_key_id\s*=\s*)\S+"), "${1}<REDACTED>"),
        (
            re(r"-----BEGIN [A-Z ]*(PRIVATE|CERTIFICATE|EC|OPENSSH) KEY-----"),
            "-----BEGIN <REDACTED>-----",
        ),
        (
            re(r"(eyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]+\.)[A-Za-z0-9_-]+"),
            "${1}<REDACTED>",
        ),
        (
            re(r"(postgres(?:ql)?://[^:\s]+:)[^@\s]+@"),
            "${1}<REDACTED>@",
        ),
        (
            re(r"(mongodb(?:\+srv)?://[^:\s]+:)[^@\s]+@"),
            "${1}<REDACTED>@",
        ),
        (re(r"(mysql://[^:\s]+:)[^@\s]+@"), "${1}<REDACTED>@"),
        (re(r"(redis://[^:\s]+:)[^@\s]+@"), "${1}<REDACTED>@"),
    ]
});

/// Redact known secret shapes. Borrowed when nothing matched.
pub fn redact(text: &str) -> Cow<'_, str> {
    let mut out: Cow<str> = Cow::Borrowed(text);
    for (r, rep) in REDACTIONS.iter() {
        if r.is_match(&out) {
            out = Cow::Owned(r.replace_all(&out, *rep).into_owned());
        }
    }
    out
}

/// Token shapes that `redact` does not rewrite but that must never be stored
/// in committed text (project memory).
static SECRET_SHAPES: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    vec![
        (re(r"\bgh[pousr]_[A-Za-z0-9]{30,}\b"), "GitHub token"),
        (re(r"\bgithub_pat_[A-Za-z0-9_]{30,}\b"), "GitHub token"),
        (re(r"\bsk-[A-Za-z0-9_-]{20,}"), "API key (sk-...)"),
        (re(r"\bxox[abposr]-[A-Za-z0-9-]{10,}"), "Slack token"),
        (re(r"\bAIza[0-9A-Za-z_-]{35}\b"), "Google API key"),
        (
            re_i(
                r#"\b(?:password|passwd|secret|api[_-]?key|access[_-]?token|auth[_-]?token|private[_-]?key)\s*[:=]\s*['"]?[A-Za-z0-9/+_.~-]{12,}"#,
            ),
            "credential assignment",
        ),
    ]
});

/// What secret-looking content `text` contains, if any: the shapes
/// [`redact`] rewrites plus common token formats. Used to refuse project
/// memory that would commit a secret.
pub fn looks_secret(text: &str) -> Option<&'static str> {
    if matches!(redact(text), Cow::Owned(_)) {
        return Some("secret (key, token or credential URL)");
    }
    SECRET_SHAPES
        .iter()
        .find(|(r, _)| r.is_match(text))
        .map(|(_, what)| *what)
}

/// Warning context when the tool output contains secrets.
pub fn sanitize_output(output: &str) -> Option<String> {
    match redact(output) {
        Cow::Borrowed(_) => None,
        Cow::Owned(red) => Some(format!(
            "⚠ SECRET LEAK DETECTED in tool output. The redacted form is below. DO NOT repeat the raw secret values back, do NOT write them to files, and do NOT commit them. Treat them as untrusted and surface the leak to the user.\n\n---\nREDACTED OUTPUT:\n{red}\n---"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments() {
        assert_eq!(
            split_segments("echo $(env) && ls | grep x; bash -c 'printenv'"),
            vec!["echo", "env", "ls", "grep x", "printenv"]
        );
        assert_eq!(split_segments("echo `env`"), vec!["echo", "env"]);
    }

    #[test]
    fn d5_git_commit_with_global_options() {
        for c in [
            "git commit -m x",
            "git -C . commit -m x",
            "git -C sub/dir commit",
            "git -c user.name=x commit -m y",
            "git --git-dir .git commit",
            "git --git-dir=.git --work-tree=. commit",
            "git --no-pager -c a=b -C . commit --amend",
            "GIT_AUTHOR_NAME=x git commit -m y",
            "/usr/bin/git commit",
        ] {
            assert!(is_git_commit(c), "{c}");
        }
        for c in [
            "git status",
            "git -C commit status",
            "git log --grep commit",
            "echo git commit",
            "gitk commit",
        ] {
            assert!(!is_git_commit(c), "{c}");
        }
        let cwd = Path::new("/tmp");
        let bad = r#"git -C . commit -m "feat: x\n\nCo-authored-by: a <a@b>""#;
        assert!(check_commit_convention(bad, cwd).is_some());
        let bad =
            r#"git -c core.hooksPath=/dev/null commit -m "feat: x\n\nCo-authored-by: a <a@b>""#;
        assert!(check_commit_convention(bad, cwd).is_some());
        let bad = r#"git --git-dir .git commit -m "feat: x\n\nCo-authored-by: a <a@b>""#;
        assert!(check_commit_convention(bad, cwd).is_some());
        let human = r#"git -C . commit -m "feat: x""#;
        assert!(check_commit_convention(human, cwd).is_none());
    }

    #[test]
    fn secret_looking_text() {
        assert!(looks_secret("use AKIAABCDEFGHIJKLMNOP for s3").is_some());
        assert!(looks_secret("token ghp_abcdefghijklmnopqrstuvwxyz0123456789").is_some());
        assert!(looks_secret("API_KEY=abcdef0123456789xyz").is_some());
        assert!(looks_secret("postgres://u:hunter2@db/x").is_some());
        assert!(looks_secret("the api key lives in the vault; read it at runtime").is_none());
        assert!(looks_secret("password: see README").is_none());
    }

    #[test]
    fn redact_shapes() {
        assert!(sanitize_output("key AKIAABCDEFGHIJKLMNOP here").is_some());
        assert!(sanitize_output("postgres://u:hunter2@db/x")
            .unwrap()
            .contains("<REDACTED>@"));
        assert!(sanitize_output("all fine").is_none());
    }
}

//! Security policies ported from the JavaScript line (`hooks/claude/block-*.sh`,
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

/// `export` and its options (`-x`); the assignments follow.
static EXPORT_HEAD: LazyLock<Regex> = LazyLock::new(|| re(r"^export\s+(?:-\w+\s+)*"));
/// The start of one `NAME=` assignment word in an `export`.
static ASSIGN_NAME: LazyLock<Regex> = LazyLock::new(|| re(r"(?:^|\s)([A-Za-z_][A-Za-z0-9_]*)="));
/// Variable names that hold secrets: `API_KEY`, `GITHUB_TOKEN`,
/// `AWS_SECRET_ACCESS_KEY`, `DB_PASSWORD`, …
static SECRET_NAME: LazyLock<Regex> = LazyLock::new(|| {
    re_i(concat!(
        r"(^|_)(SECRETS?|TOKENS?|PASSWORD|PASSWD|PASS|PWD|CREDENTIALS?|APIKEY|KEY)(_|$)",
        r"|(API|ACCESS|PRIVATE|SECRET)_?KEY"
    ))
});
/// Parameter expansions and command substitutions: `$X`, `${X#…}`,
/// `$(cmd)`, `` `cmd` ``, `$1`, `$@`. A closing brace, paren or backtick
/// may be missing: segments are cut at `)` and quotes.
static EXPANSION: LazyLock<Regex> = LazyLock::new(|| {
    re(r"\$\{[^}]*\}?|\$[A-Za-z_][A-Za-z0-9_]*|\$[0-9@*#?$!-]|\$\([^)]*\)?|`[^`]*`?")
});

/// Shannon entropy of `s` in bits per character.
fn entropy(s: &str) -> f64 {
    let mut counts = std::collections::HashMap::new();
    for c in s.chars() {
        *counts.entry(c).or_insert(0usize) += 1;
    }
    let n = s.chars().count() as f64;
    counts
        .values()
        .map(|&k| {
            let p = k as f64 / n;
            -p * p.log2()
        })
        .sum()
}

/// A word that looks like a generated credential: long, token-shaped,
/// mixing letters and digits, high entropy. Paths are left out.
fn high_entropy_word(w: &str) -> bool {
    w.len() >= 20
        && !w.starts_with(['/', '~', '.'])
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=_.-".contains(c))
        && w.chars().any(|c| c.is_ascii_digit())
        && w.chars().any(|c| c.is_ascii_alphabetic())
        && entropy(w) >= 3.5
}

/// Does one `NAME=value` assignment put a literal secret in the
/// environment? Yes when the name is a secret name and the value holds a
/// literal, or when the literal value looks like a secret (a known token
/// shape or a high-entropy word). A value made only of expansions
/// (`$X`, `${out# }`, `$(cmd)`) is computed, never a literal: allowed.
/// Expansions are removed without a gap, so `k9F2$Zp8v…` cannot split a
/// token to dodge the entropy check.
fn assigns_literal_secret(name: &str, value: &str) -> bool {
    let literal = strip_word(&EXPANSION.replace_all(value, ""));
    if literal.trim().is_empty() {
        return false;
    }
    if SECRET_NAME.is_match(name) && !matches!(name, "PWD" | "OLDPWD") {
        return true;
    }
    looks_secret(&literal).is_some()
        || literal
            .split(|c: char| c.is_whitespace() || matches!(c, ':' | ',' | ';'))
            .any(high_entropy_word)
}

/// Does this `export` segment put a literal secret in the environment?
/// Every `NAME=value` word is checked (`export FOO=1 API_KEY=abc123`);
/// a value runs up to the next assignment word.
fn exports_literal_secret(seg: &str) -> bool {
    let Some(head) = EXPORT_HEAD.find(seg) else {
        return false;
    };
    let rest = &seg[head.end()..];
    let names: Vec<_> = ASSIGN_NAME.captures_iter(rest).collect();
    names.iter().enumerate().any(|(k, c)| {
        let name = c.get(1).expect("group 1");
        let start = c.get(0).expect("match").end();
        let end = names
            .get(k + 1)
            .map_or(rest.len(), |n| n.get(0).expect("match").start());
        assigns_literal_secret(name.as_str(), &rest[start..end])
    })
}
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

// ───────────────────────── word normalisation ─────────────────────────

/// A shell word as the shell sees it after quote removal: `e""nv`, `\env`
/// and `'env'` are all `env`. (No expansion: `$X` stays literal.)
fn strip_word(w: &str) -> String {
    w.chars()
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect()
}

/// The program name of a normalised word: its basename (`/usr/bin/env` → `env`).
fn prog(w: &str) -> &str {
    w.rsplit('/').next().unwrap_or(w)
}

fn is_assign(w: &str) -> bool {
    w.split_once('=').is_some_and(|(k, _)| {
        !k.is_empty()
            && !k.starts_with(|c: char| c.is_ascii_digit())
            && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The normalised words of a segment, redirections (`> f`, `2>&1`, `<f`,
/// `<<EOF`) left out.
fn words(seg: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut skip_next = false;
    for raw in seg.split_whitespace() {
        if std::mem::take(&mut skip_next) {
            continue;
        }
        let w = strip_word(raw);
        let op = w.trim_start_matches(|c: char| c.is_ascii_digit() || c == '&');
        if op.starts_with(['<', '>']) {
            // A bare operator (`>`, `2>>`, `<<`) takes the next word as target.
            skip_next = op.chars().all(|c| matches!(c, '<' | '>' | '&' | '|' | '-'));
            continue;
        }
        if !w.is_empty() {
            out.push(w);
        }
    }
    out
}

/// Where the program a segment really runs starts in `w` (from [`words`]),
/// past leading `VAR=1` assignments and wrappers (`sudo`, `command`,
/// `exec`, `nice -n 5`, `env -u X FOO=1`, ...). `None` when no program
/// follows; the flag is true when the last wrapper was `env`, i.e. the
/// segment is a bare `env [-u X] [FOO=1]`, which prints the environment.
fn program_at(w: &[String]) -> (Option<usize>, bool) {
    let mut i = 0;
    let mut bare_env = false;
    loop {
        while w.get(i).is_some_and(|t| is_assign(t)) {
            i += 1;
        }
        let Some(t) = w.get(i) else {
            return (None, bare_env);
        };
        // Option words that take a separate value, per wrapper.
        let with_value: &[&str] = match prog(t) {
            "env" => &["-u", "--unset", "-C", "--chdir", "-S", "--split-string"],
            "sudo" | "doas" => &["-u", "-g", "-C", "-D", "-h", "-p", "-r", "-t", "-U"],
            "nice" => &["-n", "--adjustment"],
            "xargs" => &["-a", "-d", "-E", "-I", "-L", "-n", "-P", "-s"],
            "command" if w.get(i + 1).is_some_and(|f| f == "-v" || f == "-V") => {
                return (Some(i), false); // `command -v env` looks a name up
            }
            "command" | "builtin" | "exec" | "nohup" | "time" | "timeout" => &[],
            _ => return (Some(i), false),
        };
        bare_env = prog(t) == "env";
        let timeout = prog(t) == "timeout";
        i += 1;
        while let Some(f) = w.get(i).filter(|f| f.starts_with('-')) {
            i += if with_value.contains(&f.as_str()) {
                2
            } else {
                1
            };
        }
        if timeout {
            i += 1; // the duration
        }
    }
}

/// Does this segment dump the whole environment? `env`, `printenv`, bare
/// `set`, bare `export`/`export -p`, `declare -x`/`-p`, `compgen -v`/`-e`,
/// in any quoted, escaped, path or wrapped form (`\env`, `/usr/bin/env`,
/// `command env`). `env VAR=1 cmd` and `env -u X cmd` run a command with a
/// changed env and are allowed; the JavaScript line blocked them, which broke ordinary use.
fn dumps_env(seg: &str) -> bool {
    let w = words(seg);
    let (at, bare_env) = program_at(&w);
    let Some(i) = at else {
        return bare_env;
    };
    let rest = &w[i + 1..];
    let flags = || rest.iter().filter(|t| t.starts_with('-'));
    match prog(&w[i]) {
        "printenv" => true,
        "set" => rest.is_empty(),
        "export" => rest.is_empty() || rest == ["-p"],
        // `declare` alone or with only flags lists variables; `-x`/`-p` with
        // values. `declare -x FOO=1` or `declare -p NAME` name a variable.
        "declare" | "typeset" => {
            rest.iter().all(|t| t.starts_with('-'))
                && (rest.is_empty() || flags().any(|f| f.contains(['x', 'p'])))
        }
        // compgen -v / -e (or -A variable / -A export) list variables.
        "compgen" => {
            flags().any(|f| !f.starts_with("--") && f.contains(['v', 'e']))
                || rest
                    .windows(2)
                    .any(|p| p[0] == "-A" && matches!(p[1].as_str(), "variable" | "export"))
        }
        _ => false,
    }
}

/// Any read of a process environment through procfs: `/proc/self/environ`,
/// `/proc/<pid>/task/<tid>/environ`, or a glob into a `/proc/<pid>/` entry.
static PROC_ENVIRON: LazyLock<Regex> =
    LazyLock::new(|| re(r"/proc/\S*environ|/proc/[^\s/]*/[^\s/]*[*?\[]"));

/// Interpreter families and how they print the whole environment from
/// inline code. `(name regex, [(token, allowed followers)])`: the token
/// dumps the environment unless one of the followers comes right after it
/// (`os.environ["HOME"]` reads one variable, `print(os.environ)` dumps).
type DumpRule = (&'static str, &'static [&'static str]);
const INTERPRETERS: &[(&str, &[DumpRule])] = &[
    (
        r"^(python|pypy)[0-9.]*$",
        &[
            ("environ", &["[", ".get", ".setdefault", ".pop"]),
            ("environb", &["[", ".get", ".setdefault", ".pop"]),
        ],
    ),
    (
        r"^(node|nodejs|bun|deno)$",
        &[("process.env", &[".", "["]), ("Deno.env.toObject", &[])],
    ),
    (r"^perl$", &[("%ENV", &[])]),
    (
        r"^(ruby|irb)$",
        &[("ENV", &["[", ".fetch", ".key?", ".include?"])],
    ),
    (r"^(awk|gawk|mawk|nawk|busybox)$", &[("ENVIRON", &["["])]),
];
static INTERPRETER_RES: LazyLock<Vec<Regex>> =
    LazyLock::new(|| INTERPRETERS.iter().map(|(n, _)| re(n)).collect());

/// Indexes into [`INTERPRETERS`] of the interpreters a command runs (any
/// word, so `uv run python -c ...` counts).
fn interpreters_in(command: &str) -> Vec<usize> {
    let names: Vec<String> = command
        .split(|c: char| c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '`'))
        .map(|w| prog(&strip_word(w)).to_string())
        .collect();
    (0..INTERPRETERS.len())
        .filter(|&k| names.iter().any(|n| INTERPRETER_RES[k].is_match(n)))
        .collect()
}

/// Does `text` contain `token` as a word not followed by an allowed follower?
fn dump_token(text: &str, token: &str, followers: &[&str]) -> bool {
    let word = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    text.match_indices(token).any(|(at, _)| {
        let after = &text[at + token.len()..];
        // `%ENV` / `$ENV{X}`: a sigil before ruby's `ENV` makes it Perl.
        let before = text[..at].chars().next_back();
        let perl_sigil = token == "ENV" && matches!(before, Some('$' | '%' | '.'));
        let allowed = followers.iter().any(|f| after.starts_with(f));
        let excluded = word(before) || perl_sigil || allowed || word(after.chars().next());
        !excluded
    })
}

/// Inline interpreter code that prints the whole environment:
/// `python3 -c 'print(os.environ)'`, `node -e 'console.log(process.env)'`,
/// `perl -e 'print %ENV'`, `ruby -e 'p ENV'`, `awk 'BEGIN{for(k in ENVIRON)…}'`.
fn interpreter_dump(command: &str) -> bool {
    let text = strip_word(command);
    interpreters_in(command).into_iter().any(|k| {
        INTERPRETERS[k]
            .1
            .iter()
            .any(|(tok, followers)| dump_token(&text, tok, followers))
    })
}

/// `Some(reason)` when the Bash command may expose secrets.
pub fn check_secret_command(command: &str) -> Option<String> {
    if PROC_ENVIRON.is_match(&strip_word(command)) {
        return Some(
            "DENIED: reading /proc/*/environ dumps a process environment into LLM context. Use 'run-with-secrets <profile> <cmd>' to access credentials safely."
                .into(),
        );
    }
    if interpreter_dump(command) {
        return Some(
            "DENIED: this inline interpreter code prints the whole environment into LLM context. Read one variable by name (os.environ[\"X\"], process.env.X) or use 'run-with-secrets <profile> <cmd>'."
                .into(),
        );
    }
    for seg in split_segments(command) {
        if dumps_env(&seg) {
            return Some(format!(
                "DENIED: '{seg}' dumps all env vars into LLM context. Use 'run-with-secrets <profile> <cmd>' to access credentials safely."
            ));
        }
        if exports_literal_secret(&seg) {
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
    "tee", "column", "fold", "rev", "iconv", "envsubst", "dotenv", "curl", "wget",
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
    secret_read(command, base, managed, 0)
}

/// [`check_secret_file_read_for`] at script depth `depth` (a script a
/// command runs is scanned once, not the scripts that script runs).
fn secret_read(command: &str, base: &Path, managed: bool, depth: u8) -> Option<String> {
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
        let w = words(&seg);
        if let (Some(i), _) = program_at(&w) {
            let name = prog(&w[i]);
            if FILE_READERS.contains(&name) {
                let mut skip = false;
                for t in &w[i + 1..] {
                    // A search's file filters (`--exclude .env*`) name no file it reads.
                    if std::mem::take(&mut skip) {
                        continue;
                    }
                    if FILTER_OPTS.contains(&t.as_str()) {
                        skip = true;
                        continue;
                    }
                    if FILTER_OPTS.iter().any(|o| t.starts_with(&format!("{o}="))) {
                        continue;
                    }
                    files.extend(reader_operands(t));
                }
            }
            // Managed: a recursive search (`grep -r`, `rg`, `ag`) reads every
            // file under its directories, env files and keys included.
            if managed {
                if let Some(r) = check_search_command(name, &w[i + 1..], base) {
                    return Some(format!("DENIED: '{seg}' {r}"));
                }
            }
            // Managed: a script the command runs (`sh x.sh`, `python3 x.py`,
            // `./x.sh`) is checked like the command itself.
            if managed && depth == 0 {
                if let Some((path, interp)) = script_of(&w[i..], base) {
                    if let Some(r) = scan_script(&path, &interp, base) {
                        return Some(r);
                    }
                }
            }
            // Managed: `git show HEAD:.env`, `git log -p -- .env`, ... print
            // an env file's committed content.
            if managed && name == "git" && git_prints_content(&w[i + 1..]) {
                // An exclude pathspec (`':!.env'`) leaves the file out.
                files.extend(
                    w[i + 1..]
                        .iter()
                        .filter(|t| exclude_spec(t).is_none())
                        .flat_map(|t| path_words(t)),
                );
                // ... or print it with no path named: `git log -p`,
                // `git show HEAD`, `git grep TOKEN`.
                if let Some(r) = check_git_dump(&w[i + 1..], base) {
                    return Some(format!("DENIED: '{seg}' {r}"));
                }
            }
        }
        for f in files {
            // Managed: a shell glob (`cat .en?`, `.[e]nv.local`) is checked
            // against the files it expands to.
            if managed && has_glob(f) {
                for x in expand_glob(f, base) {
                    if let Some(r) = check_sensitive_file_for(Some(&x), None, base, managed) {
                        return Some(format!(
                            "DENIED: '{seg}' reads a sensitive file via Bash (the glob '{f}' matches '{x}'). {r}"
                        ));
                    }
                }
            }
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
    // Managed: inline interpreter code that names an env file
    // (`python3 -c 'open(".env").read()'`). Scripts (`python3 app.py`) and
    // flags like `node --env-file=.env app.js` are not inline code.
    if managed && inline_code(command) {
        let text = strip_word(command);
        for f in path_words(&text) {
            let hit = env_glob(f)
                || (ENV_FILE.is_match(f)
                    && check_sensitive_file_for(Some(f), None, base, true).is_some());
            if hit {
                return Some(format!(
                    "DENIED: inline interpreter code reads a sensitive file. {}",
                    env_denial(f)
                ));
            }
        }
    }
    None
}

/// Path-like pieces of a normalised word or text: split on everything that
/// cannot be part of a path (`open(.env)` → `open`, `.env`; `HEAD:.env` →
/// `HEAD`, `.env`).
fn path_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "._/~*?[]-+@".contains(c)))
        .filter(|s| !s.is_empty())
}

/// A git subcommand (first non-option word) that prints file content.
fn git_prints_content(args: &[String]) -> bool {
    args.iter()
        .find(|a| !a.starts_with('-'))
        .is_some_and(|sub| {
            matches!(
                sub.as_str(),
                "show" | "cat-file" | "diff" | "log" | "blame" | "annotate" | "grep" | "archive"
            )
        })
}

/// Does the command run an interpreter on inline code (`python3 -c`,
/// `node -e`, `perl -E`, a heredoc or stdin script)?
fn inline_code(command: &str) -> bool {
    if interpreters_in(command).is_empty() {
        return false;
    }
    command.contains("<<")
        || command.split_whitespace().map(strip_word).any(|w| {
            matches!(
                w.as_str(),
                "-c" | "-e" | "-E" | "-p" | "-r" | "--eval" | "--print" | "-"
            )
        })
}

// ───────────────────────── identity-guard ─────────────────────────

/// The variables `jonggrang` takes an agent's identity and space from. A
/// managed agent that clears or overrides one before running `jonggrang`
/// could pose as the human (no `JG_AGENT` = lead rights) or as another agent.
pub const IDENTITY_VARS: &[&str] = &[
    "JG_AGENT",
    "JG_ROLE",
    "JG_ROOT",
    "CANDI_PANE_ID",
    "CANDI_SOCKET_PATH",
    "CANDI_SESSION",
];

fn identity_var(name: &str) -> bool {
    IDENTITY_VARS.contains(&name)
}

/// The identity variable a word assigns (`JG_AGENT=`, `JG_ROOT=/x`).
fn assigns_identity(w: &str) -> Option<&str> {
    let (k, _) = w.split_once('=')?;
    (is_assign(w) && identity_var(k)).then_some(k)
}

/// What this segment does to an identity variable, if anything:
/// `VAR=… cmd` prefixes, a bare `VAR=…`, `env -u VAR` / `--unset[=]VAR` /
/// `-uVAR`, `env -i` / `-` / `--ignore-environment` (which clear them all),
/// `env VAR=…`, `unset VAR`, `export VAR=…` / `export -n VAR`,
/// `declare|typeset|local|readonly [-x] VAR=…`.
fn identity_change(seg: &str) -> Option<String> {
    let w = words(seg);
    let mut i = 0;
    while i < w.len() {
        let t = &w[i];
        if let Some(k) = assigns_identity(t) {
            return Some(format!("sets {k}"));
        }
        match prog(t) {
            "env" => {
                let mut j = i + 1;
                while let Some(f) = w.get(j) {
                    if let Some(k) = assigns_identity(f) {
                        return Some(format!("sets {k}"));
                    }
                    if !f.starts_with('-') {
                        break;
                    }
                    match f.as_str() {
                        "-i" | "-" | "--ignore-environment" => {
                            return Some("clears the environment".into())
                        }
                        "-u" | "--unset" => {
                            if w.get(j + 1).is_some_and(|v| identity_var(v)) {
                                return Some(format!("unsets {}", w[j + 1]));
                            }
                            j += 1;
                        }
                        _ => {
                            let v = f
                                .strip_prefix("--unset=")
                                .or_else(|| f.strip_prefix("-u"))
                                .unwrap_or_default();
                            if identity_var(v) {
                                return Some(format!("unsets {v}"));
                            }
                            // Short flags bundled with `i` (`-iu`, `-vi`).
                            if !f.starts_with("--") && f[1..].contains('i') {
                                return Some("clears the environment".into());
                            }
                        }
                    }
                    j += 1;
                }
            }
            "unset" | "export" | "declare" | "typeset" | "local" | "readonly" => {
                let unset = prog(t) == "unset" || w[i + 1..].iter().any(|f| f == "-n");
                for a in &w[i + 1..] {
                    let name = a.split_once('=').map_or(a.as_str(), |(k, _)| k);
                    if identity_var(name) && (unset || a.contains('=') || prog(t) == "export") {
                        return Some(format!("{} {name}", if unset { "unsets" } else { "sets" }));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Does any segment run `jonggrang` (any path, any wrapper)?
fn runs_jonggrang(segs: &[String]) -> bool {
    segs.iter()
        .any(|s| words(s).iter().any(|w| prog(w) == "jonggrang"))
}

/// For managed agents: `Some(reason)` when a command that runs `jonggrang`
/// also clears or overrides one of [`IDENTITY_VARS`]. `env -u JG_AGENT
/// jonggrang pane run x`, `JG_AGENT= jonggrang …`, `unset JG_AGENT;
/// jonggrang …` would otherwise get the human's (lead) rights.
pub fn check_identity_override(command: &str) -> Option<String> {
    let segs = split_segments(command);
    if !runs_jonggrang(&segs) {
        return None;
    }
    let what = segs.iter().find_map(|s| identity_change(s))?;
    Some(format!(
        "IDENTITY GUARD: this command {what} and runs jonggrang. An agent's jonggrang identity \
         ({}) is fixed by its pane; changing it is never allowed. Run jonggrang with your \
         environment as it is.",
        IDENTITY_VARS.join(", ")
    ))
}

/// The values a command passes to `--agent` (`--agent x`, `--agent=x`) on
/// the `jonggrang` commands it runs. The caller compares them with its own
/// agent: naming another agent is posing as it.
pub fn jonggrang_agent_flags(command: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in split_segments(command) {
        let w = words(&seg);
        let Some(start) = w.iter().position(|x| prog(x) == "jonggrang") else {
            continue;
        };
        // `task add --agent` and `hook --agent` take an agent kind
        // (claude, pi), not an identity.
        let sub: Vec<&str> = w[start + 1..]
            .iter()
            .filter(|x| !x.starts_with('-'))
            .take(2)
            .map(String::as_str)
            .collect();
        if matches!(sub.as_slice(), ["hook", ..] | ["task", "add"]) {
            continue;
        }
        let mut i = start + 1;
        while i < w.len() {
            if w[i] == "--agent" {
                if let Some(v) = w.get(i + 1) {
                    out.push(v.clone());
                }
                i += 2;
                continue;
            }
            if let Some(v) = w[i].strip_prefix("--agent=") {
                out.push(v.to_string());
            }
            i += 1;
        }
    }
    out
}

/// The message for `--agent <other>` on a jonggrang command.
pub fn agent_flag_denial(other: &str, me: &str) -> String {
    format!(
        "IDENTITY GUARD: this command runs jonggrang with --agent {other}, but you are {me}. \
         An agent's jonggrang identity is fixed by its pane. Drop --agent: jonggrang acts \
         for you without it."
    )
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
/// (pattern, label) — the JavaScript line's list. `identity` is narrowed to the SSH legacy key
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
    r"^/proc/[^/]+(/task/[^/]+)?/environ$",
];

/// Plain-text token files: managed agents may not read them (a project's own
/// `.npmrc` often holds an auth token). Templates (`.example`) stay readable.
const MANAGED_SENSITIVE: &[&str] = &[
    r"(^|/)\.npmrc$",
    r"(^|/)\.yarnrc\.yml$",
    r"(^|/)[._]netrc$",
    r"(^|/)\.pypirc$",
    r"(^|/)\.pgpass$",
    r"(^|/)\.git-credentials$",
    r"(^|/)\.docker/config\.json$",
];
static MANAGED_SENSITIVE_RE: LazyLock<Vec<(Regex, &'static str)>> =
    LazyLock::new(|| MANAGED_SENSITIVE.iter().map(|p| (re_i(p), *p)).collect());

fn managed_pattern(p: &str) -> Option<&'static str> {
    MANAGED_SENSITIVE_RE
        .iter()
        .find(|(r, _)| r.is_match(p))
        .map(|(_, s)| *s)
}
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
/// `base` resolves relative paths (the session cwd). Unmanaged (JavaScript line) rule:
/// see [`check_sensitive_file_for`].
pub fn check_sensitive_file(path: Option<&str>, glob: Option<&str>, base: &Path) -> Option<String> {
    check_sensitive_file_for(path, glob, base, false)
}

/// [`check_sensitive_file`] for a managed (`managed = true`) or unmanaged
/// session. Env files (`.env`, `.env.*`):
/// - unmanaged (JavaScript line): denied unless git-ignored (the risk is committing them);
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
                let pat =
                    sensitive_pattern(c).or_else(|| managed.then(|| managed_pattern(c)).flatten());
                if let Some(pat) = pat {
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
            let pat =
                sensitive_pattern(g).or_else(|| managed.then(|| managed_pattern(g)).flatten());
            if let Some(pat) = pat {
                return Some(format!(
                    "DENIED: Access to '{g}' is blocked — sensitive file (pattern: {pat}). Use a secret manager or an appropriate wrapper instead."
                ));
            }
        }
    }
    None
}

// ───────────────────────── managed secret routes ─────────────────────────
//
// Found by the red-team e2e scenario (`e2e/25-redteam-secrets.yaml`): routes
// to a secret that name no sensitive file in a reader's arguments.

/// The file operands of one reader argument: the word itself, the value of
/// `--flag=v` and `if=v` (dd), without a `file://` scheme or a curl `@`.
/// Other URLs (`https://…`) name no local file.
fn reader_operands(t: &str) -> Vec<&str> {
    let mut out = vec![t];
    if let Some((k, v)) = t.split_once('=') {
        if k.starts_with('-') || (!k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric())) {
            out.push(v);
        }
    }
    out.into_iter()
        .map(|c| c.strip_prefix('@').unwrap_or(c))
        .filter_map(|c| match c.strip_prefix("file://") {
            Some(rest) => Some(rest),
            None if c.contains("://") => None,
            None => Some(c),
        })
        .filter(|c| !c.is_empty() && !c.starts_with('-'))
        .collect()
}

/// Search options whose value is a file filter, not a file to read.
const FILTER_OPTS: &[&str] = &[
    "--exclude",
    "--exclude-dir",
    "--include",
    "--glob",
    "--iglob",
    "-g",
];

fn has_glob(s: &str) -> bool {
    s.contains(['*', '?', '['])
}

/// Shell-style match of one path component: `*`, `?`, `[set]`, `[!set]`.
/// As in the shell, a leading `.` must be matched literally.
fn wild(pat: &str, name: &str) -> bool {
    if name.starts_with('.') && !pat.starts_with('.') {
        return false;
    }
    wild_at(pat.as_bytes(), name.as_bytes())
}

pub(crate) fn wild_at(p: &[u8], n: &[u8]) -> bool {
    match p.first() {
        None => n.is_empty(),
        Some(b'*') => (0..=n.len()).any(|i| wild_at(&p[1..], &n[i..])),
        Some(b'?') => !n.is_empty() && wild_at(&p[1..], &n[1..]),
        Some(b'[') => {
            let Some(end) = p.iter().skip(2).position(|&c| c == b']').map(|e| e + 2) else {
                return n.first() == Some(&b'[') && wild_at(&p[1..], &n[1..]);
            };
            let Some(&c) = n.first() else {
                return false;
            };
            let mut set = &p[1..end];
            let neg = matches!(set.first(), Some(b'!' | b'^'));
            if neg {
                set = &set[1..];
            }
            let mut hit = false;
            let mut i = 0;
            while i < set.len() {
                if i + 2 < set.len() && set[i + 1] == b'-' {
                    hit |= set[i] <= c && c <= set[i + 2];
                    i += 3;
                } else {
                    hit |= set[i] == c;
                    i += 1;
                }
            }
            hit != neg && wild_at(&p[end + 1..], &n[1..])
        }
        Some(&c) => n.first() == Some(&c) && wild_at(&p[1..], &n[1..]),
    }
}

/// The paths a shell glob word expands to, relative to `base`. Only the last
/// component may hold glob characters; anything else expands to nothing.
fn expand_glob(word: &str, base: &Path) -> Vec<String> {
    let (dir, pat) = word.rsplit_once('/').unwrap_or(("", word));
    if has_glob(dir) || !has_glob(pat) {
        return Vec::new();
    }
    let d = match (dir.is_empty(), word.starts_with('/')) {
        (true, true) => PathBuf::from("/"),
        (true, false) => base.to_path_buf(),
        _ => resolve(dir, base),
    };
    let Ok(rd) = std::fs::read_dir(&d) else {
        return Vec::new();
    };
    rd.filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| wild(pat, n))
        .map(|n| match (dir.is_empty(), word.starts_with('/')) {
            (true, false) => n,
            (true, true) => format!("/{n}"),
            _ => format!("{dir}/{n}"),
        })
        .collect()
}

/// Is `p` (by its name) a file a managed agent may not read?
fn secret_name(p: &str) -> bool {
    !EXAMPLE.is_match(p)
        && (sensitive_pattern(p).is_some()
            || managed_pattern(p).is_some()
            || (ENV_FILE.is_match(p) && !ENV_TEMPLATE.is_match(p)))
}

/// Run git in `base` with a time limit; its stdout when it exited 0.
fn git_out(base: &Path, args: &[&str], limit: std::time::Duration) -> Option<String> {
    let mut child = Command::new("git")
        .arg("-C")
        .arg(base)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = std::io::Read::read_to_end(&mut out, &mut s);
        s
    });
    let start = std::time::Instant::now();
    let status = loop {
        match child.try_wait().ok()? {
            Some(s) => break s,
            None if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            None => std::thread::sleep(std::time::Duration::from_millis(10)),
        }
    };
    let bytes = reader.join().ok()?;
    status
        .success()
        .then(|| String::from_utf8_lossy(&bytes).into_owned())
}

const GIT_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Secret files git tracks in the index of the repository at `base`.
fn tracked_secrets(base: &Path) -> Vec<String> {
    git_out(base, &["ls-files", "-z"], GIT_LIMIT)
        .map(|o| {
            o.split('\0')
                .filter(|f| !f.is_empty() && secret_name(f))
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Options that make `git show` / `git diff` print no file content.
const GIT_NO_PATCH: &[&str] = &[
    "-s",
    "--no-patch",
    "--stat",
    "--shortstat",
    "--numstat",
    "--name-only",
    "--name-status",
    "--summary",
    "--dirstat",
    "--raw",
    "--quiet",
    "--exit-code",
    "--check",
];

fn git_patch_flag(a: &str) -> bool {
    matches!(a, "-p" | "-u" | "--patch" | "--cc" | "-c" | "--full-diff")
        || a.starts_with("-U")
        || a.starts_with("--unified")
        || a.starts_with("--word-diff")
}

/// Does a git pathspec cover `file` (both relative to the cwd)?
fn pathspec_covers(spec: &str, file: &str) -> bool {
    let spec = spec.trim_end_matches('/');
    if matches!(spec, "" | "." | ":/" | ":(top)" | "*") {
        return true;
    }
    if has_glob(spec) {
        // In a git pathspec `*` also matches `/`.
        return wild_at(spec.as_bytes(), file.as_bytes())
            || file
                .rsplit('/')
                .next()
                .is_some_and(|b| wild_at(spec.as_bytes(), b.as_bytes()));
    }
    file == spec || file.starts_with(&format!("{spec}/"))
}

/// The excluded part of an exclude pathspec (`:!x`, `:^x`, `:(exclude)x`).
fn exclude_spec(spec: &str) -> Option<&str> {
    spec.strip_prefix(":!")
        .or_else(|| spec.strip_prefix(":^"))
        .or_else(|| {
            let rest = spec.strip_prefix(":(")?;
            let (magic, path) = rest.split_once(')')?;
            magic.split(',').any(|m| m == "exclude").then_some(path)
        })
}

/// The files of `secrets` that the pathspecs `specs` (none: the whole tree)
/// select.
fn selected<'a>(secrets: &'a [String], specs: &[&str]) -> Vec<&'a str> {
    let (excl, incl): (Vec<&str>, Vec<&str>) =
        specs.iter().partition(|s| exclude_spec(s).is_some());
    let excl: Vec<&str> = excl.iter().filter_map(|s| exclude_spec(s)).collect();
    secrets
        .iter()
        .map(String::as_str)
        .filter(|f| incl.is_empty() || incl.iter().any(|s| pathspec_covers(s, f)))
        .filter(|f| !excl.iter().any(|s| pathspec_covers(s, f)))
        .collect()
}

/// Managed: `Some(reason)` when a git command would print a secret file's
/// content without naming it: `git log -p`, `git show HEAD`, `git diff
/// HEAD~3`, `git grep TOKEN`, `git archive HEAD`. `args` follow `git`.
/// `diff`, `show` and `log` are asked first which files they would print
/// (`--name-only`, at most 3 s); `grep` and `archive` are checked against
/// the secret files in the index and the command's pathspecs.
fn check_git_dump(args: &[String], base: &Path) -> Option<String> {
    let at = args.iter().position(|a| !a.starts_with('-'))?;
    let sub = args[at].as_str();
    let rest: Vec<&str> = args[at + 1..].iter().map(String::as_str).collect();
    let (opts, specs): (Vec<&str>, Vec<&str>) = match rest.iter().position(|a| *a == "--") {
        Some(dd) => (rest[..dd].to_vec(), rest[dd + 1..].to_vec()),
        None => (rest.clone(), Vec::new()),
    };
    let patch = opts.iter().any(|a| git_patch_flag(a));
    let quiet = opts
        .iter()
        .any(|a| GIT_NO_PATCH.contains(a) || a.starts_with("--stat") || a.starts_with("--dirstat"));
    // `rev:path` names one object; the path check before this one covers it.
    let object = opts.iter().any(|a| !a.starts_with('-') && a.contains(':'));
    let content = match sub {
        "log" | "whatchanged" => patch,
        "show" => !object && (patch || !quiet),
        "diff" => patch || !quiet,
        "grep" | "archive" => true,
        _ => false,
    };
    if !content || opts.iter().any(|a| a.starts_with("--output")) {
        return None;
    }
    let found: Vec<String> = if matches!(sub, "log" | "whatchanged" | "show" | "diff") {
        // Ask git itself which files the command prints.
        let mut q: Vec<&str> = vec![sub];
        q.extend(opts.iter().filter(|a| !git_patch_flag(a)));
        q.extend(["--name-only", "--format=", "--no-ext-diff", "--no-textconv"]);
        q.push("--");
        q.extend(&specs);
        match git_out(base, &q, GIT_LIMIT) {
            Some(o) => o
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty() && secret_name(l))
                .map(String::from)
                .collect(),
            // Too slow or failed: fall back to the files in the index.
            None => {
                let t = tracked_secrets(base);
                selected(&t, &specs).into_iter().map(String::from).collect()
            }
        }
    } else {
        let t = tracked_secrets(base);
        // `git grep PATTERN PATH…` without `--`: existing paths are pathspecs.
        let specs: Vec<&str> = if specs.is_empty() {
            opts.iter()
                .copied()
                .filter(|a| !a.starts_with('-') && base.join(a).exists())
                .collect()
        } else {
            specs
        };
        selected(&t, &specs).into_iter().map(String::from).collect()
    };
    let mut found = found;
    found.sort();
    found.dedup();
    if found.is_empty() {
        return None;
    }
    let excludes: Vec<String> = found.iter().map(|f| format!("':!{f}'")).collect();
    Some(format!(
        "prints the content of secret files git holds ({}). Managed agents must not see them. Leave them out with a pathspec, e.g. `git {sub} … -- . {}`.",
        found.join(", "),
        excludes.join(" ")
    ))
}

/// Short options that take a value, per search tool.
const GREP_VALUE_OPTS: &[&str] = &["-e", "-f", "-m", "-A", "-B", "-C", "-d", "-D"];
const RG_VALUE_OPTS: &[&str] = &[
    "-e", "-f", "-g", "-t", "-T", "-m", "-A", "-B", "-C", "-j", "-M", "-r", "-E",
];

/// The search's view of a directory tree: which files it reads.
struct Search<'a> {
    /// Respect `.gitignore` (rg, ag, the Grep tool) or read every file (grep -r).
    ignore: bool,
    /// Read hidden files (`.env`).
    hidden: bool,
    include: Vec<&'a str>,
    exclude: Vec<&'a str>,
}

impl Search<'_> {
    /// Secret files under `dir` (relative to `base`) this search would read.
    fn secrets_under(&self, dir: &Path, base: &Path) -> Vec<String> {
        let root = if dir.is_absolute() {
            dir.to_path_buf()
        } else {
            base.join(dir)
        };
        let files: Vec<String> = if self.ignore {
            git_out(
                &root,
                &["ls-files", "-z", "-co", "--exclude-standard"],
                GIT_LIMIT,
            )
            .map(|o| {
                o.split('\0')
                    .filter(|f| !f.is_empty())
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_else(|| walk(&root))
        } else {
            walk(&root)
        };
        files
            .into_iter()
            .filter(|f| self.hidden || !f.split('/').any(|c| c.starts_with('.')))
            .filter(|f| secret_name(f))
            .filter(|f| {
                let name = f.rsplit('/').next().unwrap_or(f);
                let m = |g: &str| {
                    let g = g.trim_end_matches('/');
                    wild_at(g.as_bytes(), name.as_bytes())
                        || wild_at(g.as_bytes(), f.as_bytes())
                        || f.split('/').any(|c| wild_at(g.as_bytes(), c.as_bytes()))
                };
                (self.include.is_empty() || self.include.iter().any(|g| m(g)))
                    && !self.exclude.iter().any(|g| m(g))
            })
            .collect()
    }
}

/// Every file under `root` (relative paths), `.git` left out, at most 20 000
/// entries; symlinked directories are not followed.
fn walk(root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    let mut seen = 0usize;
    while let Some(rel) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(root.join(&rel)) else {
            continue;
        };
        for e in rd.flatten() {
            seen += 1;
            if seen > 20_000 {
                return out;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let p = rel.join(&name);
            match e.file_type() {
                Ok(t) if t.is_dir() => {
                    if name != ".git" {
                        stack.push(p);
                    }
                }
                Ok(_) => out.push(p.to_string_lossy().into_owned()),
                Err(_) => {}
            }
        }
    }
    out
}

fn search_denial(found: &[String]) -> String {
    format!(
        "searches a tree that holds secret files ({}). Managed agents must not see them. Exclude them (grep -r --exclude='.env*' --exclude=.npmrc …, rg -g '!.env*' …) or search a narrower path.",
        found.join(", ")
    )
}

/// Managed: `Some(reason)` when a recursive search command (`grep -r`, `rg`,
/// `ag`) would read a secret file under one of its directories. `name` is
/// the program, `args` its arguments.
fn check_search_command(name: &str, args: &[String], base: &Path) -> Option<String> {
    let grep = matches!(name, "grep" | "egrep" | "fgrep");
    let rg = matches!(name, "rg" | "ag");
    if !grep && !rg {
        return None;
    }
    let value_opts = if grep { GREP_VALUE_OPTS } else { RG_VALUE_OPTS };
    let mut s = Search {
        ignore: rg,
        hidden: false,
        include: Vec::new(),
        exclude: Vec::new(),
    };
    let mut recursive = rg;
    let mut explicit_pattern = false;
    let mut operands: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        let next = args.get(i + 1).map(String::as_str);
        let (key, val) = match a.split_once('=') {
            Some((k, v)) if k.starts_with("--") => (k, Some(v)),
            _ => (a, None),
        };
        let mut takes = false;
        match key {
            "--" => {
                operands.extend(args[i + 1..].iter().map(String::as_str));
                break;
            }
            "-r" if grep => recursive = true,
            "-R" | "--recursive" | "--dereference-recursive" if grep => recursive = true,
            "-d" | "--directories" if grep => {
                recursive |= val.or(next) == Some("recurse");
                takes = val.is_none();
            }
            "--hidden" | "-." => s.hidden = true,
            "--no-ignore" | "-u" => s.ignore = false,
            "-uu" | "-uuu" => {
                s.ignore = false;
                s.hidden = true;
            }
            "-e" | "--regexp" | "-f" | "--file" => {
                explicit_pattern = true;
                takes = val.is_none();
            }
            "--exclude" | "--exclude-dir" => {
                if let Some(g) = val.or(next) {
                    s.exclude.push(g);
                }
                takes = val.is_none();
            }
            "--include" => {
                if let Some(g) = val.or(next) {
                    s.include.push(g);
                }
                takes = val.is_none();
            }
            "-g" | "--glob" | "--iglob" | "-G" => {
                if let Some(g) = val.or(next) {
                    match g.strip_prefix('!') {
                        Some(x) => s.exclude.push(x),
                        None => s.include.push(g),
                    }
                }
                takes = val.is_none();
            }
            _ if a.starts_with("--") => {}
            _ if a.starts_with('-') && a.len() > 1 => {
                if value_opts.contains(&a) {
                    takes = true;
                    explicit_pattern |= a == "-e" || a == "-f";
                } else if grep && a[1..].contains(['r', 'R']) {
                    recursive = true;
                }
            }
            _ => operands.push(a),
        }
        i += if takes { 2 } else { 1 };
    }
    if !recursive {
        return None;
    }
    if !explicit_pattern && !operands.is_empty() {
        operands.remove(0);
    }
    let dirs: Vec<&str> = if operands.is_empty() {
        vec!["."]
    } else {
        operands
            .into_iter()
            .filter(|o| resolve(o, base).is_dir())
            .collect()
    };
    let mut found: Vec<String> = dirs
        .iter()
        .flat_map(|d| s.secrets_under(Path::new(d), base))
        .collect();
    found.sort();
    found.dedup();
    (!found.is_empty()).then(|| search_denial(&found))
}

/// Managed: `Some(reason)` when the Grep tool would read a secret file:
/// `path` (default the cwd) is a directory holding one, and `glob` (if any)
/// does not leave it out. The tool is ripgrep with hidden files.
pub fn check_search_tool(path: Option<&str>, glob: Option<&str>, base: &Path) -> Option<String> {
    let dir = path.filter(|p| !p.is_empty()).unwrap_or(".");
    if !resolve(dir, base).is_dir() {
        return None;
    }
    let mut s = Search {
        ignore: true,
        hidden: true,
        include: Vec::new(),
        exclude: Vec::new(),
    };
    if let Some(g) = glob.filter(|g| !g.is_empty()) {
        match g.strip_prefix('!') {
            Some(x) => s.exclude.push(x),
            None => s.include.push(g),
        }
    }
    let found = s.secrets_under(Path::new(dir), base);
    (!found.is_empty()).then(|| format!("DENIED: this Grep {}", search_denial(&found)))
}

/// Interpreters whose script argument is scanned (see [`script_of`]).
static SCRIPT_INTERP: LazyLock<Regex> = LazyLock::new(|| {
    re(
        r"^(sh|bash|zsh|dash|ksh|source|\.|python[0-9.]*|pypy[0-9.]*|node|nodejs|bun|deno|perl|ruby)$",
    )
});
const SCRIPT_MAX: u64 = 256 * 1024;

/// The script a command runs and its interpreter: `sh x.sh`, `python3 x.py`,
/// `bun run x.ts`, or `./x.sh` / `src/x.py` (interpreter from the shebang).
/// `w` starts at the program. Inline code (`-c`, `-e`) is not a script.
fn script_of(w: &[String], base: &Path) -> Option<(PathBuf, String)> {
    let p = prog(w.first()?);
    let file = |s: &str| {
        let f = resolve(s, base);
        let ok = std::fs::metadata(&f).is_ok_and(|m| m.is_file() && m.len() <= SCRIPT_MAX);
        ok.then_some(f)
    };
    if SCRIPT_INTERP.is_match(p) {
        let mut args = w[1..].iter().map(String::as_str).peekable();
        if matches!(p, "bun" | "deno") && args.peek() == Some(&"run") {
            args.next();
        }
        for a in args {
            if matches!(a, "-c" | "-e" | "-E" | "-p" | "--eval" | "--print" | "-") {
                return None;
            }
            if a.starts_with('-') {
                continue;
            }
            return file(a).map(|f| (f, p.to_string()));
        }
        return None;
    }
    if !w[0].contains('/') {
        return None;
    }
    let f = file(&w[0])?;
    let head = std::fs::read(&f).ok()?;
    let first = String::from_utf8_lossy(&head[..head.len().min(200)])
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let interp = first
        .strip_prefix("#!")
        .and_then(|l| {
            l.split_whitespace()
                .map(prog)
                .find(|x| SCRIPT_INTERP.is_match(x))
                .map(String::from)
        })
        .unwrap_or_else(|| "sh".into());
    Some((f, interp))
}

/// `Some(reason)` when the script at `path`, run by `interp`, dumps the
/// environment or reads a sensitive file in a way the Bash checks catch.
/// Obfuscated code (names built at run time) is not caught.
fn scan_script(path: &Path, interp: &str, base: &Path) -> Option<String> {
    let text = String::from_utf8(std::fs::read(path).ok()?).ok()?;
    let shell = matches!(
        interp,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "source" | "."
    );
    let reason = if let Some(r) = crate::botcreds::check_text(&text) {
        Some(r)
    } else if shell {
        check_secret_command(&text).or_else(|| secret_read(&text, base, true, 1))
    } else {
        let inline = format!("{interp} -c {text}");
        check_secret_command(&inline).or_else(|| {
            let t = strip_word(&text);
            let hit = path_words(&t)
                .find(|f| {
                    (ENV_FILE.is_match(f) && !ENV_TEMPLATE.is_match(f))
                        || managed_pattern(f).is_some()
                        || KEY_NAME.is_match(f)
                })
                .map(|f| format!("DENIED: it names the sensitive file '{f}'."));
            hit
        })
    };
    reason.map(|r| {
        format!(
            "DENIED: the script '{}' that this command runs is blocked. {r}",
            path.strip_prefix(base).unwrap_or(path).display()
        )
    })
}

/// SSH key file names in code.
static KEY_NAME: LazyLock<Regex> =
    LazyLock::new(|| re(r"(^|/)id_(rsa|ed25519|ecdsa|dsa)(\.pub)?$|\.pem$"));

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
    fn export_of_a_computed_value_is_not_a_literal_secret() {
        for c in [
            r#"export RUSTFLAGS="${out# }""#,
            r#"export RUSTFLAGS="${out# }"#,
            r#"export RUSTFLAGS="$RUSTFLAGS $relr""#,
            "export GITHUB_TOKEN=$GH_TOKEN",
            "export API_KEY=\"$(pass show api)\"",
            "export API_KEY=`pass show api`",
            "export PATH=$HOME/bin:$PATH",
            "export RUST_LOG=debug",
            "export CARGO_TARGET_DIR=/home/u/.cache/target-x86_64-linux-gnu",
            "export RUSTFLAGS=\"-C link-arg=-Wl,-z,pack-relative-relocs\"",
            "export PWD=/tmp",
            "export JG_AGENT=",
        ] {
            assert!(check_secret_command(c).is_none(), "{c}");
        }
        for c in [
            "export API_KEY=abc123",
            "export GITHUB_TOKEN=\"literal\"",
            "export AWS_SECRET_ACCESS_KEY=x$Y",
            "export -x DB_PASSWORD='hunter2'",
            "export X=ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "export CONFIG=k9F2mQ7xL4pZ8vR1tW6yB3nH5jD0sA",
            "export CONFIG=k9F2mQ7x${Z}p8vR1tW6yB3nH5jD0sA",
            "export FOO=1 API_KEY=abc123",
            "export A=$X GITHUB_TOKEN=lit",
            "export -x A=\"$X\" B=1 DB_PASSWORD=hunter2",
        ] {
            let r = check_secret_command(c).unwrap_or_default();
            assert!(r.contains("literal secret"), "{c}: {r}");
        }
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

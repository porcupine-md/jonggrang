//! `jonggrang.exec` / `jonggrang.exec.result`: run an allowlisted jonggrang
//! CLI command on the machine of the session's server.
//!
//! candi is embedded in the `jonggrang` binary. A client attached to a remote
//! server (`jonggrang attach --remote`) must not run `jonggrang …` on its own
//! machine: the project lives next to the server. The server runs the command
//! with its own executable and the client polls for the outcome, so a slow
//! command (`branch`) never holds the client's serial endpoint lane.

use serde::{Deserialize, Serialize};

/// Start `jonggrang --root <root> <args…>` in `root` on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecParams {
    /// Project (or branch) directory: the command's cwd and `--root`.
    pub root: String,
    /// Subcommand and operands, without `--root` (see [`jonggrang_exec_allowed`]).
    pub args: Vec<String>,
}

/// Poll a job started by `jonggrang.exec`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecResultParams {
    pub job: String,
}

/// Outcome of a `jonggrang.exec` job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangExecOutcome {
    pub success: bool,
    /// Exit code; absent when the process was killed by a signal or did not start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    /// Tail of stdout (bounded).
    pub stdout: String,
    /// Tail of stderr (bounded).
    pub stderr: String,
}

/// `jonggrang.root`: which jonggrang project each directory belongs to, on
/// the server's filesystem, and how the server's jonggrang binary is invoked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangRootParams {
    /// Absolute directories (pane cwds). At most [`JONGGRANG_ROOT_MAX_CWDS`].
    pub cwds: Vec<String>,
}

/// Most directories one `jonggrang.root` request may ask about.
pub const JONGGRANG_ROOT_MAX_CWDS: usize = 256;

/// One directory's project: the nearest ancestor holding `.jonggrang/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct JonggrangRootEntry {
    pub cwd: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
}

const MAX_OPERAND_BYTES: usize = 200;

/// A name or other operand: not a flag, no control characters.
fn operand(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= MAX_OPERAND_BYTES
        && !value.starts_with('-')
        && !value.chars().any(char::is_control)
}

/// Longest path `projects ls|new` take.
const MAX_PATH_BYTES: usize = 1024;

/// A server path for `projects ls|new`: absolute or `~`/`~/…` (expanded on
/// the server), no control characters (NUL included), at most
/// [`MAX_PATH_BYTES`].
fn server_path(value: &str) -> bool {
    value.len() <= MAX_PATH_BYTES
        && (value.starts_with('/') || value == "~" || value.starts_with("~/"))
        && !value.chars().any(char::is_control)
}

/// A new project's folder name for `projects new`: one path component.
fn folder_name(name: &str) -> bool {
    operand(name) && !matches!(name, "." | "..") && !name.contains(['/', '\\'])
}

/// Longest URL `projects clone` takes.
pub const MAX_CLONE_URL_BYTES: usize = 2048;

/// A repository for `projects clone`, checked as strictly as the server's
/// jonggrang does (crates/jg-cli/src/projects/clone.rs `normalize`):
/// `https://`, `http://`, `ssh://` or `file://` URLs, `user@host:path`, an
/// absolute path, or the shorthand `owner/repo`. Never a git transport
/// (`ext::`, `fd::`), a leading `-`, control characters, whitespace outside
/// the path, or over [`MAX_CLONE_URL_BYTES`].
fn clone_url(value: &str) -> bool {
    let url = value;
    if url.is_empty()
        || url.len() > MAX_CLONE_URL_BYTES
        || url != url.trim()
        || url.starts_with('-')
        || url.chars().any(char::is_control)
        || url.contains("::")
    {
        return false;
    }
    let word = |s: &str| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    };
    let has_path = |p: &str| !p.trim_matches('/').is_empty();
    for scheme in ["https://", "http://", "ssh://"] {
        if let Some(rest) = url.strip_prefix(scheme) {
            let (auth, path) = rest.split_once('/').unwrap_or((rest, ""));
            let host = auth.rsplit('@').next().unwrap_or(auth);
            return !auth.is_empty()
                && !host.is_empty()
                && !auth.starts_with('-')
                && !host.starts_with('-')
                && !auth.chars().any(char::is_whitespace)
                && has_path(path);
        }
    }
    if let Some(rest) = url.strip_prefix("file://") {
        return rest.starts_with('/') && has_path(rest);
    }
    if url.starts_with('/') {
        return has_path(url);
    }
    if let Some((owner, repo)) = url.split_once('/') {
        let part = |s: &str| word(s) && s.len() <= 100 && !s.starts_with(['.', '-']);
        if part(owner) && part(repo) {
            return true;
        }
    }
    if let Some((user_host, path)) = url.split_once(':') {
        if let Some((user, host)) = user_host.split_once('@') {
            return word(user)
                && word(host)
                && !host.starts_with('-')
                && has_path(path)
                && !path.starts_with('-');
        }
    }
    false
}

/// The largest quoted selection a client may send.
pub const MAX_QUOTE_BYTES: usize = 64 * 1024;

/// `PREFIX…`: a `--text=` / `--comment=` argument of `link quote`. Any text
/// (it is one argv element, never a shell word) except NUL, up to
/// [`MAX_QUOTE_BYTES`].
fn quote_value(arg: &str, prefix: &str) -> bool {
    arg.strip_prefix(prefix)
        .is_some_and(|v| v.len() <= MAX_QUOTE_BYTES && !v.contains('\0'))
}

/// Whether `args` (after `--root <root>`) is one of the commands a client may
/// run on the server. Everything else is rejected:
///
/// - `branch [NAME]`, `branch close NAME [--no-push] [--yes]`,
///   `branch list [--json]`, and the same under the old name `clone`
/// - `--json agent list` (the hidden-agent ledger query)
/// - `agent hide NAME`, `agent show NAME|--all`, `agent stop NAME`,
///   `agent rename OLD NEW`, `agent add --role worker --harness claude|pi`
/// - `agent add --role worker|reviewer --spec SPEC|--profile NAME`
/// - `compact on|off|status` (auto compact mode on a small terminal)
/// - `board hide|show|toggle` (`toggle_board` key, "Hide board" / "Show
///   board" in the pane and space menus)
/// - space menu "Reset layout…": `--json layout reset --dry-run` (the
///   plan the confirmation shows), then `layout reset`
/// - space menu "Apply team config…": `--json team apply --dry-run` (the
///   plan), then `team apply` or `team apply --now`
/// - space menu "Restart agents…": `--json agent restart --idle|--all
///   --dry-run` (who restarts), then `agent restart --idle|--all` (never
///   `--include-lead`: the menu leaves the lead alone)
/// - pane menu "Restart pane" / "Restart pane (resume chat)": `--json agent
///   restart --pane PANE [--resume] --force --dry-run` (the plan: its
///   `confirm` says whether something still runs there), then `agent
///   restart --pane PANE [--resume] --force`
/// - Settings "Team": `--json harness list`, `--json team show [--global]`,
///   `--json team set [--global] …` with only the wizard's flags, values
///   checked (SPEC = `KIND[:MODEL][@EFFORT]`)
/// - pane "Send to lead…": `link quote --pane PANE --text=TEXT
///   [--comment=TEXT]` (the text as one `=` argument, so a leading `-` is
///   never a flag; at most [`MAX_QUOTE_BYTES`])
/// - project picker: `--json projects` (the Recent list), `--json projects
///   ls PATH [--prefix=NAME]` (Browse folder… completion), `--json projects
///   new [PATH] NAME` (New project…; PATH absolute or `~`/`~/…`, NAME one
///   folder name; without PATH the server's projects folder), `--json
///   projects dir` (that folder, shown in New project…), `--json projects clone URL [--dir PATH] [--dry-run]`
///   (git import, or with `--dry-run` only its target folder, shown while
///   the URL is typed; URL checked by [`clone_url`]), and `up --session
///   SESSION --no-interactive` (start, or focus, the team of the picked
///   project in the client's candi session; SESSION is `default` or a valid
///   session name). The server's `--root` is the project directory.
/// - space menu "Move to session…" (and the picker's "move it here"):
///   `--json session move SESSION --dry-run` (the plan), then `session move
///   SESSION --yes`
/// - "New tab" chooser in a jonggrang project: `--json tab kinds` (the
///   items it offers), then `--json tab new KIND --workspace WS` with KIND
///   `files`, `git`, `board`, `changes` or `issues` (Shell needs no command)
pub fn jonggrang_exec_allowed(args: &[String]) -> bool {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["branch" | "clone"] => true,
        ["branch" | "clone", "list"] | ["branch" | "clone", "list", "--json"] => true,
        ["branch" | "clone", "close", name, flags @ ..] => {
            operand(name)
                && flags.len() <= 2
                && flags
                    .iter()
                    .all(|flag| matches!(*flag, "--no-push" | "--yes"))
                && (flags.len() < 2 || flags[0] != flags[1])
        }
        ["branch" | "clone", name] => operand(name) && !matches!(*name, "close" | "list"),
        ["--json", "agent", "list"] => true,
        ["agent", "hide" | "stop", name] => operand(name),
        ["agent", "show", "--all"] => true,
        ["agent", "show", name] => operand(name),
        ["agent", "rename", old, new] => operand(old) && operand(new),
        ["agent", "add", "--role", "worker", "--harness", "claude" | "pi"] => true,
        ["agent", "add", "--role", "worker" | "reviewer", "--spec", spec] => agent_spec(spec),
        ["agent", "add", "--role", "worker" | "reviewer", "--profile", name] => profile_name(name),
        ["compact", "on" | "off" | "status"] => true,
        ["board", "hide" | "show" | "toggle"] => true,
        ["--json", "layout", "reset", "--dry-run"] | ["layout", "reset"] => true,
        ["--json", "team", "apply", "--dry-run"]
        | ["team", "apply"]
        | ["team", "apply", "--now"] => true,
        ["--json", "agent", "restart", "--idle" | "--all", "--dry-run"]
        | ["agent", "restart", "--idle" | "--all"] => true,
        ["--json", "agent", "restart", "--pane", pane, "--force", "--dry-run"]
        | ["--json", "agent", "restart", "--pane", pane, "--resume", "--force", "--dry-run"]
        | ["agent", "restart", "--pane", pane, "--force"]
        | ["agent", "restart", "--pane", pane, "--resume", "--force"] => operand(pane),
        ["--json", "harness", "list"] => true,
        ["--json", "tab", "kinds"] => true,
        ["--json", "tab", "new", "files" | "git" | "board" | "changes" | "issues", "--workspace", workspace] => {
            operand(workspace)
        }
        ["--json", "projects"] => true,
        ["--json", "projects", "ls", dir] => server_path(dir),
        ["--json", "projects", "ls", dir, prefix] => {
            server_path(dir)
                && prefix.strip_prefix("--prefix=").is_some_and(|p| {
                    p.len() <= 255 && !p.contains('/') && !p.chars().any(char::is_control)
                })
        }
        ["--json", "projects", "new", parent, name] => server_path(parent) && folder_name(name),
        // No parent: the server's projects folder. A lone `~…` is a
        // parent typed without a name, never a folder name.
        ["--json", "projects", "new", name] => folder_name(name) && !name.starts_with('~'),
        ["--json", "projects", "dir"] => true,
        ["--json", "projects", "clone", url] => clone_url(url),
        ["--json", "projects", "clone", url, "--dir", dir] => clone_url(url) && server_path(dir),
        ["--json", "projects", "clone", url, "--dry-run"] => clone_url(url),
        ["--json", "projects", "clone", url, "--dir", dir, "--dry-run"] => {
            clone_url(url) && server_path(dir)
        }
        ["up", "--session", session, "--no-interactive"] => session_name(session),
        ["--json", "session", "move", session, "--dry-run"]
        | ["session", "move", session, "--yes"] => session_name(session),
        ["--json", "team", "show"] | ["--json", "team", "show", "--global"] => true,
        ["--json", "team", "set", rest @ ..] => team_set_flags(rest),
        ["link", "quote", "--pane", pane, text] => operand(pane) && quote_value(text, "--text="),
        ["link", "quote", "--pane", pane, text, comment] => {
            operand(pane) && quote_value(text, "--text=") && quote_value(comment, "--comment=")
        }
        _ => false,
    }
}

/// `KIND[:MODEL][@EFFORT]`: a lowercase harness, then model characters
/// (letters, digits, `.` `_` `-` `/` `:`), then an effort word.
fn agent_spec(value: &str) -> bool {
    if !operand(value) {
        return false;
    }
    let (head, effort) = match value.rsplit_once('@') {
        Some((head, effort)) => (head, Some(effort)),
        None => (value, None),
    };
    let (kind, model) = match head.split_once(':') {
        Some((kind, model)) => (kind, Some(model)),
        None => (head, None),
    };
    let word = |s: &str| {
        !s.is_empty()
            && s.len() <= 32
            && s.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    word(kind)
        && effort.is_none_or(word)
        && model.is_none_or(|m| {
            !m.is_empty()
                && m.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/' | ':'))
        })
}

/// A team profile name: letters, digits, `-`, `_` (at most 64).
fn profile_name(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// A candi session name: `default` or letters, digits, `.`, `_`, `-` (at
/// most 64, not `.`/`..`, not a flag).
fn session_name(value: &str) -> bool {
    !value.starts_with('-')
        && (value == crate::session::DEFAULT_SESSION_NAME
            || crate::session::validate_name(value).is_ok())
}

fn number(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4 && value.chars().all(|c| c.is_ascii_digit())
}

/// The flags of `team set` the Settings "Team" section sends; each at most
/// a bounded number of times, every value checked.
fn team_set_flags(args: &[&str]) -> bool {
    if args.len() > 160 {
        return false;
    }
    let mut i = 0;
    let mut global = false;
    while i < args.len() {
        let flag = args[i];
        match flag {
            "--global" if !global => {
                global = true;
                i += 1;
                continue;
            }
            "--files" | "--no-files" | "--git" | "--no-git" => {
                i += 1;
                continue;
            }
            _ => {}
        }
        let Some(value) = args.get(i + 1).copied() else {
            return false;
        };
        let ok = match flag {
            "--lead" | "--worker" => agent_spec(value),
            "--reviewer" => value == "none" || agent_spec(value),
            "--profile" => value.split_once('=').is_some_and(|(name, spec)| {
                profile_name(name) && (spec == "none" || agent_spec(spec))
            }),
            "--workers" | "--max-agents" => number(value),
            "--layout" => matches!(
                value,
                "rows" | "columns" | "grid" | "main-top" | "main-left"
            ),
            "--board" => matches!(value, "right" | "bottom" | "tab"),
            "--placement" => matches!(value, "tab" | "role" | "pane"),
            _ => false,
        };
        if !ok {
            return false;
        }
        i += 2;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{jonggrang_exec_allowed, MAX_CLONE_URL_BYTES};

    fn allowed(args: &[&str]) -> bool {
        jonggrang_exec_allowed(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn allowlist_accepts_the_client_commands() {
        for verb in ["branch", "clone"] {
            for args in [
                &[verb][..],
                &[verb, "feat-2"],
                &[verb, "list"],
                &[verb, "list", "--json"],
                &[verb, "close", "feat"],
                &[verb, "close", "feat", "--no-push", "--yes"],
            ] {
                assert!(allowed(args), "{args:?}");
            }
        }
        for args in [
            &["--json", "agent", "list"][..],
            &["agent", "hide", "worker-2"],
            &["agent", "show", "worker-2"],
            &["agent", "show", "--all"],
            &["agent", "stop", "worker-2"],
            &["agent", "rename", "worker-2", "fixer"],
            &["agent", "add", "--role", "worker", "--harness", "claude"],
            &["agent", "add", "--role", "worker", "--harness", "pi"],
            &["compact", "on"],
            &["compact", "off"],
            &["compact", "status"],
            &["board", "hide"],
            &["board", "show"],
            &["board", "toggle"],
            &["--json", "layout", "reset", "--dry-run"],
            &["layout", "reset"],
            &["--json", "agent", "restart", "--idle", "--dry-run"],
            &["--json", "agent", "restart", "--all", "--dry-run"],
            &["agent", "restart", "--idle"],
            &["agent", "restart", "--all"],
            &[
                "--json",
                "agent",
                "restart",
                "--pane",
                "w1:p4",
                "--force",
                "--dry-run",
            ],
            &[
                "--json",
                "agent",
                "restart",
                "--pane",
                "w1:p4",
                "--resume",
                "--force",
                "--dry-run",
            ],
            &["agent", "restart", "--pane", "w1:p4", "--force"],
            &["agent", "restart", "--pane", "w1:p4", "--resume", "--force"],
            &["--json", "team", "apply", "--dry-run"],
            &["team", "apply"],
            &["team", "apply", "--now"],
            &["--json", "harness", "list"],
            &["--json", "projects"],
            &["up", "--session", "default", "--no-interactive"],
            &["up", "--session", "team-a.2_x", "--no-interactive"],
            &["--json", "team", "show"],
            &["--json", "team", "show", "--global"],
            &[
                "agent",
                "add",
                "--role",
                "worker",
                "--spec",
                "pi:openai/gpt-5.5@high",
            ],
            &["agent", "add", "--role", "reviewer", "--spec", "codex"],
            &["agent", "add", "--role", "reviewer", "--profile", "deep_1"],
            &[
                "--json",
                "team",
                "set",
                "--global",
                "--lead",
                "claude:opus@max",
                "--workers",
                "0",
                "--reviewer",
                "none",
                "--profile",
                "deep=pi@high",
                "--profile",
                "old=none",
                "--max-agents",
                "6",
                "--layout",
                "main-top",
                "--board",
                "tab",
                "--no-files",
                "--git",
            ],
            &[
                "--json", "team", "set", "--worker", "pi@high", "--worker", "codex",
            ],
            &["--json", "team", "set", "--placement", "role"],
        ] {
            assert!(allowed(args), "{args:?}");
        }
    }

    #[test]
    fn allowlist_takes_projects_clone_with_a_checked_url() {
        let long = format!("https://h/{}", "a".repeat(MAX_CLONE_URL_BYTES));
        for ok in [
            &["--json", "projects", "clone", "https://github.com/a/b"][..],
            &["--json", "projects", "clone", "http://example.com/x/y.git"],
            &[
                "--json",
                "projects",
                "clone",
                "ssh://git@example.com:22/a/b.git",
            ],
            &[
                "--json",
                "projects",
                "clone",
                "git@github.com:owner/repo.git",
            ],
            &["--json", "projects", "clone", "file:///srv/git/r.git"],
            &["--json", "projects", "clone", "/srv/git/my repo"],
            &["--json", "projects", "clone", "owner/repo"],
            &[
                "--json",
                "projects",
                "clone",
                "owner/repo",
                "--dir",
                "~/code",
            ],
            &["--json", "projects", "clone", "owner/repo", "--dir", "/srv"],
            &["--json", "projects", "clone", "owner/repo", "--dry-run"],
            &[
                "--json",
                "projects",
                "clone",
                "owner/repo",
                "--dir",
                "/srv",
                "--dry-run",
            ],
        ] {
            assert!(allowed(ok), "{ok:?}");
        }
        for bad in [
            &["projects", "clone", "owner/repo"][..],
            &["--json", "projects", "clone"],
            &["--json", "projects", "clone", "ext::sh -c touch% /tmp/x"],
            &["--json", "projects", "clone", "fd::7"],
            &["--json", "projects", "clone", "-uhttps://x/y"],
            &["--json", "projects", "clone", "--upload-pack=x"],
            &["--json", "projects", "clone", "https://exa mple.com/a"],
            &["--json", "projects", "clone", "https://example.com/a\nb"],
            &["--json", "projects", "clone", "https://example.com/a\x07"],
            &["--json", "projects", "clone", "https://-oProxyCommand=x/a"],
            &["--json", "projects", "clone", "ssh://u@-oProxy/a"],
            &["--json", "projects", "clone", "git@-o:a/b"],
            &["--json", "projects", "clone", "https://example.com"],
            &["--json", "projects", "clone", "file://rel/x"],
            &["--json", "projects", "clone", "rel/a/b"],
            &["--json", "projects", "clone", "foo"],
            &["--json", "projects", "clone", " owner/repo"],
            &["--json", "projects", "clone", "ftp://h/a"],
            &["--json", "projects", "clone", &long],
            &["--json", "projects", "clone", "owner/repo", "--dir", "rel"],
            &["--json", "projects", "clone", "owner/repo", "--dir"],
            &["--json", "projects", "clone", "--dry-run", "owner/repo"],
            &["--json", "projects", "clone", "ext::x", "--dry-run"],
            &[
                "--json",
                "projects",
                "clone",
                "owner/repo",
                "--dry-run",
                "--dry-run",
            ],
            &["--json", "projects", "clone", "--dir", "/srv", "owner/repo"],
            &[
                "--json",
                "projects",
                "clone",
                "owner/repo",
                "--dir",
                "/a",
                "x",
            ],
            &["--json", "projects", "clone", "owner/repo", "--depth=1"],
        ] {
            assert!(!allowed(bad), "{bad:?}");
        }
    }

    #[test]
    fn allowlist_takes_projects_ls_and_new_with_checked_paths() {
        for args in [
            &["--json", "projects", "ls", "/srv"][..],
            &["--json", "projects", "ls", "~"],
            &["--json", "projects", "ls", "~/src/"],
            &["--json", "projects", "ls", "/", "--prefix=.conf"],
            &["--json", "projects", "ls", "/srv", "--prefix=-x"],
            &["--json", "projects", "new", "~", "shop"],
            &["--json", "projects", "new", "/srv/apps", "my shop"],
            &["--json", "projects", "new", "shop"],
            &["--json", "projects", "dir"],
        ] {
            assert!(allowed(args), "{args:?}");
        }
        let long = format!("/{}", "x".repeat(super::MAX_PATH_BYTES));
        for args in [
            &["projects", "ls", "/srv"][..],
            &["--json", "projects", "ls"],
            &["--json", "projects", "ls", "relative"],
            &["--json", "projects", "ls", "~user/x"],
            &["--json", "projects", "ls", "-x"],
            &["--json", "projects", "ls", "/a\0b"],
            &["--json", "projects", "ls", "/a\nb"],
            &["--json", "projects", "ls", &long],
            &["--json", "projects", "ls", "/srv", "--prefix", "x"],
            &["--json", "projects", "ls", "/srv", "--prefix=a/b"],
            &["--json", "projects", "ls", "/srv", "x"],
            &["--json", "projects", "ls", "/srv", "--prefix=a", "x"],
            &["--json", "projects", "new", "~"],
            &["--json", "projects", "new", "rel", "shop"],
            &["--json", "projects", "new", "~", "a/b"],
            &["--json", "projects", "new", "~", ".."],
            &["--json", "projects", "new", "~", "-x"],
            &["--json", "projects", "new", "~", ""],
            &["--json", "projects", "new", "~", "a\nb"],
            &["--json", "projects", "new", "~", "a", "b"],
            &["--json", "projects", "new", "~/x"],
            &["--json", "projects", "new", "-x"],
            &["--json", "projects", "new", ".."],
            &["--json", "projects", "new", "a/b"],
            &["--json", "projects", "dir", "x"],
            &["--json", "projects", "add", "/srv"],
            &["--json", "projects", "forget", "/srv"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
    }

    #[test]
    fn allowlist_takes_session_move_with_a_valid_name_only() {
        assert!(allowed(&[
            "--json",
            "session",
            "move",
            "scratch",
            "--dry-run"
        ]));
        assert!(allowed(&["session", "move", "default", "--yes"]));
        for args in [
            &["session", "move", "scratch"][..],
            &["session", "move", "--yes", "scratch"],
            &["session", "move", "a/b", "--yes"],
            &["session", "move", "..", "--yes"],
            &["--json", "session", "move", "-x", "--dry-run"],
            &["session", "move", "x", "--yes", "--dry-run"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
    }

    #[test]
    fn allowlist_takes_a_quote_with_any_text() {
        assert!(allowed(&[
            "link",
            "quote",
            "--pane",
            "p3",
            "--text=-rf /\n`x`"
        ]));
        assert!(allowed(&[
            "link",
            "quote",
            "--pane",
            "p3",
            "--text=error",
            "--comment=why?"
        ]));
        assert!(!allowed(&["link", "quote", "--pane", "-x", "--text=a"]));
        assert!(!allowed(&["link", "quote", "--pane", "p3", "--text", "a"]));
        assert!(!allowed(&[
            "link",
            "quote",
            "--pane",
            "p3",
            "--comment=a",
            "--text=a"
        ]));
        assert!(!allowed(&["link", "send", "lead", "hi"]));
        assert!(!allowed(&[
            "link", "quote", "--pane", "p3", "--text=a", "--to=x"
        ]));
        let big = format!("--text={}", "x".repeat(super::MAX_QUOTE_BYTES + 1));
        assert!(!allowed(&["link", "quote", "--pane", "p3", &big]));
    }

    #[test]
    fn allowlist_checks_team_values() {
        for args in [
            &["harness", "list"][..],
            &["--json", "harness", "list", "--all"],
            &["projects"],
            &["--json", "projects", "--root=/"],
            &["--json", "team", "show", "--root"],
            &["team", "set", "--lead", "claude"],
            &["--json", "team", "set", "--lead"],
            &["--json", "team", "set", "--lead", "--global"],
            &["--json", "team", "set", "--lead", "Claude;rm"],
            &["--json", "team", "set", "--lead", "claude:op us"],
            &["--json", "team", "set", "--worker", "pi@HIGH"],
            &["--json", "team", "set", "--reviewer", "-x"],
            &["--json", "team", "set", "--profile", "deep"],
            &["--json", "team", "set", "--profile", "-d=pi"],
            &["--json", "team", "set", "--max-agents", "lots"],
            &["--json", "team", "set", "--layout", "spiral"],
            &["--json", "team", "set", "--board", "none"],
            &["--json", "team", "set", "--placement", "side"],
            &["--json", "team", "set", "--global", "--global"],
            &["--json", "team", "set", "--config", "x"],
            &["--json", "team", "set", "--print"],
            &["agent", "add", "--role", "lead", "--spec", "claude"],
            &[
                "agent", "add", "--role", "worker", "--spec", "claude", "--force",
            ],
            &["agent", "add", "--role", "worker", "--profile", "a b"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
    }

    #[test]
    fn allowlist_rejects_other_subcommands_and_flags() {
        for args in [
            &[][..],
            &["--root", "/elsewhere", "clone"],
            &["task", "done"],
            &["init"],
            &["skill"],
            &["board"],
            &["agent", "list"],
            &["agent", "forget", "--all"],
            &["compact"],
            &["compact", "toggle"],
            &["compact", "on", "--json"],
            &["layout", "reset", "--dry-run"],
            &["layout", "team", "grid"],
            &["--json", "layout", "reset"],
            &["agent", "restart", "worker-2"],
            &["agent", "restart", "--all", "--include-lead"],
            &["agent", "restart", "--pane", "--force", "--force"],
            &["agent", "restart", "--pane", "w1:p4"],
            &[
                "agent",
                "restart",
                "--pane",
                "w1:p4",
                "--force",
                "--include-lead",
            ],
            &["agent", "restart", "--pane", "w1:p4", "--force", "--resume"],
            &["--json", "agent", "restart", "--pane", "w1:p4", "--force"],
            &["team", "apply", "--dry-run"],
            &["team", "apply", "--only", "worker-2"],
            &["--json", "team", "apply"],
            &["agent", "restart", "--idle", "--dry-run"],
            &["--json", "agent", "restart", "--all"],
            &["agent", "add", "--role", "lead", "--harness", "claude"],
            &["agent", "add", "--role", "worker", "--harness", "sh"],
            &["agent", "hide", "--all"],
            &["agent", "hide", "a", "b"],
            &["board"],
            &["board", "status", "--json"],
            &["board", "--interval", "1"],
            &["board", "hide", "now"],
            &["agent", "rename", "a", "--json"],
            &["--json", "agent", "list", "--all"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
        for verb in ["branch", "clone"] {
            for args in [
                &[verb, "--force"][..],
                &[verb, "close"],
                &[verb, "close", "feat", "--force"],
                &[verb, "close", "feat", "--yes", "--yes"],
                &[verb, "close", "feat", "--no-push", "--yes", "--no-push"],
                &[verb, "close", "-x"],
                &[verb, "a\nb"],
                &[verb, "feat", "extra"],
                &["--root", "/elsewhere", verb],
            ] {
                assert!(!allowed(args), "{args:?}");
            }
            assert!(!allowed(&[verb, &"x".repeat(201)]));
        }
        assert!(!allowed(&["branches"]));
        for args in [
            &["up"][..],
            &["up", "--no-interactive"],
            &["up", "--session", "default"],
            &["up", "--session", "-x", "--no-interactive"],
            &["up", "--session", "..", "--no-interactive"],
            &["up", "--session", "a/b", "--no-interactive"],
            &["up", "--session", "a b", "--no-interactive"],
            &["up", "--session", "", "--no-interactive"],
            &["up", "--no-interactive", "--session", "default"],
            &["up", "--session", "default", "--no-interactive", "--fresh"],
            &[
                "--root",
                "/x",
                "up",
                "--session",
                "default",
                "--no-interactive",
            ],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
        assert!(!allowed(&[
            "up",
            "--session",
            &"s".repeat(65),
            "--no-interactive"
        ]));
    }

    #[test]
    fn allowlist_takes_the_new_tab_chooser_commands_only() {
        assert!(allowed(&["--json", "tab", "kinds"]));
        for kind in ["files", "git", "board", "changes", "issues"] {
            assert!(allowed(&[
                "--json",
                "tab",
                "new",
                kind,
                "--workspace",
                "w1"
            ]));
        }
        for args in [
            &["tab", "kinds"][..],
            &["--json", "tab", "new", "shell", "--workspace", "w1"],
            &["--json", "tab", "new", "files"],
            &["tab", "new", "files", "--workspace", "w1"],
            &["--json", "tab", "new", "files", "--workspace", "--root"],
            &["--json", "tab", "new", "files", "--workspace", ""],
            &["--json", "tab", "new", "files", "--workspace", "w1\n"],
            &["--json", "tab", "new", "files", "--workspace", "w1", "--x"],
            &["--json", "tab", "new", "sh -c x", "--workspace", "w1"],
        ] {
            assert!(!allowed(args), "{args:?}");
        }
    }
}

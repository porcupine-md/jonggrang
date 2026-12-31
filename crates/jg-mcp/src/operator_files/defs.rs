//! Schemas, spec entries and confirm rules of the files/git tab tools.
use crate::operator::ToolSpec;
use crate::operator_spec::{Confirm, ToolDoc};
use crate::tool;
use serde_json::{json, Map, Value};

const COMMIT_WHY: &str = "creates a git commit in the project";
const SWITCH_WHY: &str = "switches the project's git branch";

/// Why a files/git call needs the user's confirm in control mode.
pub fn confirm_reason(tool: &str, _args: &Map<String, Value>) -> Option<&'static str> {
    match tool {
        "git_commit" => Some(COMMIT_WHY),
        "git_branch_switch" => Some(SWITCH_WHY),
        _ => None,
    }
}

fn s(d: &str) -> Value {
    json!({"type": "string", "description": d})
}
fn int(d: &str) -> Value {
    json!({"type": "integer", "description": d})
}
fn b(d: &str) -> Value {
    json!({"type": "boolean", "description": d})
}

fn spec(
    name: &'static str,
    read_only: bool,
    desc: &str,
    mut props: Value,
    req: &[&str],
) -> ToolSpec {
    props["project"] = s("Project name or root path. Optional when only one project is in scope.");
    ToolSpec {
        name,
        read_only,
        def: tool(name, desc, props, req),
    }
}

/// The files/git tab tools, read-only ones marked.
pub fn defs() -> Vec<ToolSpec> {
    let paths = json!({"type": "array", "items": {"type": "string"},
                       "description": "Paths relative to the project root (a folder means everything in it)."});
    vec![
        spec("files_list", true,
             "List a folder of a project: entries (folders first) with type, size, mtime and git status, walked to `depth`, paged. .git, hidden entries (unless include_hidden) and secret files are left out.",
             json!({"path": s("Folder relative to the project root. Default: the root."),
                    "depth": int("Levels to walk. Default 1, at most 8."),
                    "include_hidden": b("Include dot files and folders (never .git)."),
                    "offset": int("Skip this many entries (the previous page's next_offset)."),
                    "limit": int("Entries per page. Default 500, at most 2000.")}), &[]),
        spec("grep", true,
             "Search a project's text files (git grep: tracked and untracked, not ignored; binary and secret files skipped). Capped at `max` matches.",
             json!({"pattern": s("Extended regular expression (or a fixed string with fixed)."),
                    "path": s("Folder or file to search, relative to the project root. Default: the root."),
                    "max": int("Most matches returned. Default 100, at most 1000."),
                    "fixed": b("pattern is a literal string."),
                    "ignore_case": b("Case-insensitive.")}), &["pattern"]),
        spec("git_status", true,
             "A project's git status: branch, upstream, ahead/behind, staged, unstaged, untracked and conflicted files.",
             json!({}), &[]),
        spec("git_log", true,
             "A project's recent commits (newest first), optionally only those touching a path. Paged.",
             json!({"n": int("Commits per page. Default 30, at most 500."),
                    "offset": int("Skip this many commits (the previous page's next_offset)."),
                    "path": s("Only commits touching this path.")}), &[]),
        spec("git_branches", true,
             "A project's local branches (and with remotes its remote-tracking ones): current, upstream, ahead/behind, last commit.",
             json!({"remotes": b("Include remote-tracking branches.")}), &[]),
        spec("git_diff", true,
             "A project's diff as structured JSON: changed files with status, counts and hunks, paged by file (offset) and size (max_bytes). Untracked files are not in it (see git_status).",
             json!({"against": {"type": "string", "enum": ["head", "staged", "unstaged"],
                                "description": "head (default): working tree vs HEAD; staged: index vs HEAD; unstaged: working tree vs index."},
                    "path": s("Only this folder or file."),
                    "offset": int("First file (the previous page's next_offset)."),
                    "max_files": int("Most files per page. Default 100, at most 500."),
                    "max_bytes": int("Hunk text per page. Default 65536, at most 1048576. A file bigger than that alone is cut (truncated: true).")}), &[]),
        spec("git_stage", false,
             "Stage paths of a project (git add; deletions too). Returns git_status. Secret files are refused.",
             json!({"paths": paths.clone()}), &["paths"]),
        spec("git_unstage", false,
             "Unstage paths of a project (the working tree is kept). Returns git_status.",
             json!({"paths": paths}), &["paths"]),
        spec("git_commit", false,
             "Commit what is staged in a project, as the user's git identity. Needs the user's confirm in control mode.",
             json!({"message": s("The commit message.")}), &["message"]),
        spec("git_branch_switch", false,
             "Switch a project to another branch (create: a new one from HEAD). Refused while the working tree has uncommitted changes. Needs the user's confirm in control mode.",
             json!({"branch": s("Branch name."),
                    "create": b("Create the branch.")}), &["branch"]),
    ]
}

/// Their spec entries (docs/api.md).
pub fn docs() -> Vec<ToolDoc> {
    use Confirm::*;
    let d = |name, group, returns, example, confirm, errors| ToolDoc {
        name,
        group,
        format: "json",
        returns,
        example,
        confirm,
        errors,
    };
    const NOT_GIT: &str = "<root> is not a git repository";
    vec![
        d("files_list", "files",
          "`{path, depth, total, offset, entries: [{path, name, type: file|dir|symlink, size?, mtime, git?, git_changed?}], next_offset?, capped?}`. `git` is git's two-letter status (`\" M\"`, `\"A \"`, `\"??\"` …); `git_changed: true` marks a folder holding a change. `mtime` is Unix seconds; `capped`: the walk stopped at 20000 entries.",
          r#"{"path": "src", "depth": 1, "total": 2, "offset": 0, "entries": [{"path": "src/login", "name": "login", "type": "dir", "mtime": 1798000000, "git_changed": true}, {"path": "src/main.ts", "name": "main.ts", "type": "file", "size": 812, "mtime": 1798000000, "git": " M"}]}"#,
          Never, &["no directory <path> in <root>", "<path> is not a directory", "refused: <path> is a protected file", "refused: <path> is outside the project", "path must be relative to the project root"]),
        d("grep", "files",
          "`{pattern, path, matches: [{path, line, text}], truncated}`; `truncated`: more matches than `max`. Lines longer than 400 characters are shortened.",
          r#"{"pattern": "MIN", "path": "", "matches": [{"path": "src/login/form.ts", "line": 1, "text": "export const MIN = 8;"}], "truncated": false}"#,
          Never, &["pattern is empty", "grep failed: …", "refused: <path> is a protected file"]),
        d("git_status", "git",
          "`{branch, detached, commit, upstream, ahead, behind, staged: [{path, status, from?}], unstaged: [...], untracked: [path], conflicted: [path]}`; `status` is modified, added, deleted, renamed, copied or typechange. Secret files are left out.",
          r#"{"branch": "main", "detached": false, "commit": "9f2c…", "upstream": "origin/main", "ahead": 1, "behind": 0, "staged": [{"path": "src/login/form.ts", "status": "modified"}], "unstaged": [], "untracked": ["notes.txt"], "conflicted": []}"#,
          Never, &[NOT_GIT]),
        d("git_log", "git",
          "`{offset, commits: [{commit, short, author, date, parents, subject}], next_offset?}`; `date` is the author date (ISO 8601). An unborn branch gives no commits.",
          r#"{"offset": 0, "commits": [{"commit": "9f2c3e…", "short": "9f2c3e1", "author": "Dev", "date": "2026-12-29T06:49:32+00:00", "parents": ["41d0…"], "subject": "login-form: Login form"}], "next_offset": 30}"#,
          Never, &[NOT_GIT, "refused: <path> is a protected file"]),
        d("git_branches", "git",
          "`{current, branches: [{name, remote, current, commit, upstream, upstream_gone, ahead, behind, date, subject}]}`; `current` is null when detached.",
          r#"{"current": "main", "branches": [{"name": "main", "remote": false, "current": true, "commit": "9f2c3e1", "upstream": "origin/main", "upstream_gone": false, "ahead": 1, "behind": 0, "date": "2026-12-29T06:49:32+00:00", "subject": "login-form: Login form"}]}"#,
          Never, &[NOT_GIT]),
        d("git_diff", "git",
          "`{against, total_files, offset, files: [{path, from?, status, binary, additions, deletions, hunks: [{header, old_start, old_lines, new_start, new_lines, lines}], truncated?}], next_offset?}`. Each of `lines` keeps its ` `/`+`/`-` prefix. A page holds whole files until `max_bytes`; `next_offset` is the next call's `offset`. Env files, keys and local-mcp.toml are left out.",
          r#"{"against": "head", "total_files": 1, "offset": 0, "files": [{"path": "src/login/form.ts", "status": "modified", "binary": false, "additions": 1, "deletions": 0, "hunks": [{"header": "@@ -1 +1,2 @@", "old_start": 1, "old_lines": 1, "new_start": 1, "new_lines": 2, "lines": [" export {};", "+export const MIN = 8;"]}]}]}"#,
          Never, &[NOT_GIT, "against must be head, staged or unstaged, not <x>", "git diff failed: …", "refused: <path> is a protected file"]),
        d("git_stage", "git",
          "The git_status document after staging.",
          "",
          Never, &[NOT_GIT, "missing required argument `paths`", "git add failed: …", "refused: <path> is a protected file", "refused: <path> is outside the project", "path must be relative to the project root"]),
        d("git_unstage", "git",
          "The git_status document after unstaging.",
          "",
          Never, &[NOT_GIT, "missing required argument `paths`", "git restore failed: …", "refused: <path> is a protected file", "refused: <path> is outside the project", "path must be relative to the project root"]),
        d("git_commit", "git",
          "`{commit, short, subject, branch}` of the new commit.",
          r#"{"commit": "a1b2c3…", "short": "a1b2c3d", "subject": "Fix the login form", "branch": "main"}"#,
          Always(COMMIT_WHY), &[NOT_GIT, "message is empty", "nothing staged: git_stage files first", "git commit failed: …"]),
        d("git_branch_switch", "git",
          "The git_status document on the new branch.",
          "",
          Always(SWITCH_WHY), &[NOT_GIT, "not a branch name: <name>", "refused: the working tree has uncommitted changes (commit or discard them first)", "git switch failed: …"]),
    ]
}

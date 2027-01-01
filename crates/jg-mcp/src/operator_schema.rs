//! Output schemas: the JSON Schema of the result document of the tools
//! whose SDK methods return typed results ([`output_schema`]). They say
//! what the tools return today (read from their code), as the spec's
//! `result.schema`; the SDK generators turn every object with a `title`
//! into a type. Conventions the generators rely on: every object has a
//! `title`; `required` keys are always present, others may be absent; a
//! nullable value is `"type": [<type>, "null"]`; a value of mixed type
//! lists its types (`["boolean", "string"]`). Objects may grow new keys
//! (clients must ignore unknown ones).
use serde_json::{json, Value};

/// A string field.
fn s(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}

/// An integer field.
fn int(desc: &str) -> Value {
    json!({"type": "integer", "description": desc})
}

/// A boolean field.
fn b(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}

/// `t` or null.
fn null(t: &str, desc: &str) -> Value {
    json!({"type": [t, "null"], "description": desc})
}

/// An array of `items`.
fn arr(items: Value, desc: &str) -> Value {
    json!({"type": "array", "items": items, "description": desc})
}

/// An array of strings.
fn strs(desc: &str) -> Value {
    arr(json!({"type": "string"}), desc)
}

/// An object type: `(key, schema, required)` fields.
fn obj(title: &str, desc: &str, fields: &[(&str, Value, bool)]) -> Value {
    let mut props = serde_json::Map::new();
    let mut req = Vec::new();
    for (k, v, r) in fields {
        props.insert((*k).to_string(), v.clone());
        if *r {
            req.push(*k);
        }
    }
    json!({"type": "object", "title": title, "description": desc, "properties": props, "required": req})
}

fn session_info() -> Value {
    obj(
        "SessionInfo",
        "A candi session as an operator sees it (no socket or config paths).",
        &[
            ("name", s("Its name."), true),
            ("running", b("Whether its server runs."), true),
            ("default", b("Whether it is the default session."), true),
        ],
    )
}

fn harness_info() -> Value {
    obj(
        "HarnessInfo",
        "An agent harness on the host.",
        &[
            ("harness", s("claude, codex, pi or opencode."), true),
            ("installed", b("Found on $PATH."), true),
            (
                "logged_in",
                json!({"type": ["boolean", "string"], "description": "true, false or \"unknown\"."}),
                true,
            ),
            (
                "logged_in_source",
                json!({"type": "string", "enum": ["credential_file", "env", "none", "unknown"], "description": "What decided logged_in."}),
                true,
            ),
        ],
    )
}

fn file_change() -> Value {
    obj(
        "GitFileChange",
        "A changed file in git_status.",
        &[
            ("path", s("Relative to the project root."), true),
            (
                "status",
                s("modified, added, deleted, renamed, copied, typechange, conflicted or changed."),
                true,
            ),
            ("from", s("The original path of a rename or copy."), false),
        ],
    )
}

fn git_status() -> Value {
    obj(
        "GitStatus",
        "git_status: the branch and the changed files (secrets left out).",
        &[
            (
                "branch",
                null(
                    "string",
                    "The branch; null when detached or outside a branch.",
                ),
                true,
            ),
            ("detached", b("HEAD is detached."), true),
            (
                "commit",
                null("string", "HEAD's commit; null before the first commit."),
                true,
            ),
            (
                "upstream",
                null("string", "The upstream branch, or null."),
                true,
            ),
            ("ahead", int("Commits ahead of the upstream."), true),
            ("behind", int("Commits behind the upstream."), true),
            ("staged", arr(file_change(), "Changes in the index."), true),
            (
                "unstaged",
                arr(file_change(), "Changes in the work tree."),
                true,
            ),
            ("untracked", strs("Untracked paths."), true),
            ("conflicted", strs("Paths with merge conflicts."), true),
        ],
    )
}

fn files_list() -> Value {
    let entry = obj(
        "FileEntry",
        "One entry of files_list.",
        &[
            ("path", s("Relative to the project root."), true),
            ("name", s("The file name."), true),
            ("type", s("file, dir or symlink."), true),
            (
                "mtime",
                null("integer", "Unix seconds it was modified, or null."),
                true,
            ),
            ("size", int("Bytes (files only)."), false),
            (
                "git",
                s("git's two-letter status (`??` untracked) when it changed."),
                false,
            ),
            ("git_changed", b("A folder holding a changed file."), false),
        ],
    );
    obj(
        "FilesList",
        "files_list: a page of the folder tree.",
        &[
            ("path", s("The folder listed, relative to the root."), true),
            ("depth", int("Levels walked."), true),
            ("total", int("Entries walked in all."), true),
            ("offset", int("The first entry of this page."), true),
            (
                "entries",
                arr(entry, "This page: folders first, then by name."),
                true,
            ),
            (
                "next_offset",
                int("The next page's offset, when there is one."),
                false,
            ),
            ("capped", b("The walk stopped at its entry cap."), false),
        ],
    )
}

fn grep() -> Value {
    let m = obj(
        "GrepMatch",
        "One matched line.",
        &[
            ("path", s("Relative to the project root."), true),
            ("line", int("Line number, from 1."), true),
            ("text", s("The line (shortened past 400 characters)."), true),
        ],
    );
    obj(
        "GrepResult",
        "grep: matched lines (secrets left out).",
        &[
            ("pattern", s("The pattern searched."), true),
            (
                "path",
                s("The folder searched, relative to the root."),
                true,
            ),
            ("matches", arr(m, "The matches."), true),
            ("truncated", b("More matches than max."), true),
        ],
    )
}

fn git_log() -> Value {
    let c = obj(
        "GitCommit",
        "One commit of git_log.",
        &[
            ("commit", s("Full hash."), true),
            ("short", s("Abbreviated hash."), true),
            ("author", s("Author name."), true),
            ("date", s("Author date, ISO 8601."), true),
            ("parents", strs("Parent hashes."), true),
            ("subject", s("The subject line."), true),
        ],
    );
    obj(
        "GitLog",
        "git_log: a page of commits, newest first.",
        &[
            ("offset", int("Commits skipped."), true),
            ("commits", arr(c, "The commits."), true),
            (
                "next_offset",
                int("The next page's offset, when the page was full."),
                false,
            ),
        ],
    )
}

fn git_branches() -> Value {
    let br = obj(
        "GitBranch",
        "One branch of git_branches.",
        &[
            ("name", s("Short name (remote ones as origin/x)."), true),
            ("remote", b("A remote-tracking branch."), true),
            ("current", b("The checked-out branch."), true),
            ("commit", s("Its commit, abbreviated."), true),
            ("upstream", null("string", "Its upstream, or null."), true),
            ("upstream_gone", b("The upstream was deleted."), true),
            ("ahead", int("Commits ahead of the upstream."), true),
            ("behind", int("Commits behind the upstream."), true),
            ("date", s("Committer date, ISO 8601."), true),
            ("subject", s("Its commit's subject."), true),
        ],
    );
    obj(
        "GitBranches",
        "git_branches: local (and with remotes, remote) branches.",
        &[
            (
                "current",
                null("string", "The checked-out branch; null when detached."),
                true,
            ),
            ("branches", arr(br, "The branches."), true),
        ],
    )
}

fn git_diff() -> Value {
    let hunk = obj(
        "GitDiffHunk",
        "One hunk of a diffed file.",
        &[
            ("header", s("The @@ line."), true),
            ("old_start", int("First old line."), true),
            ("old_lines", int("Old line count."), true),
            ("new_start", int("First new line."), true),
            ("new_lines", int("New line count."), true),
            (
                "lines",
                strs("The lines, each with its ' ', '+' or '-' prefix."),
                true,
            ),
        ],
    );
    let file = obj(
        "GitDiffFile",
        "One file of git_diff.",
        &[
            ("path", s("Relative to the project root."), true),
            (
                "status",
                s("modified, added, deleted, renamed, copied, typechange or changed."),
                true,
            ),
            ("binary", b("A binary file (no hunks)."), true),
            ("additions", int("Lines added."), true),
            ("deletions", int("Lines removed."), true),
            ("hunks", arr(hunk, "Its hunks (cut at max_bytes)."), true),
            ("from", s("The original path of a rename or copy."), false),
            ("truncated", b("Its hunks were cut at max_bytes."), false),
        ],
    );
    obj(
        "GitDiff",
        "git_diff: a page of changed files with their hunks.",
        &[
            (
                "against",
                s("head, staged, unstaged or the ref compared with."),
                true,
            ),
            ("total_files", int("Changed files in all."), true),
            ("offset", int("The first file of this page."), true),
            ("files", arr(file, "This page."), true),
            (
                "next_offset",
                int("The next page's offset, when there is one."),
                false,
            ),
        ],
    )
}

fn ping() -> Value {
    obj(
        "Pong",
        "ping: the server's clock and version.",
        &[
            (
                "server_time_ms",
                int("The server's clock when it answered, in Unix milliseconds."),
                true,
            ),
            ("version", s("Its jonggrang version."), true),
        ],
    )
}

fn host_info() -> Value {
    obj(
        "HostInfo",
        "host_info: what the host is.",
        &[
            ("host", s("The host name."), true),
            ("version", s("Its jonggrang version."), true),
            (
                "path",
                null("string", "The running jonggrang binary, or null."),
                true,
            ),
            ("os", s("linux, macos …"), true),
            ("arch", s("x86_64, aarch64 …"), true),
            (
                "uptime_secs",
                null(
                    "integer",
                    "System uptime in seconds: Linux and macOS; null elsewhere.",
                ),
                true,
            ),
            (
                "harnesses",
                arr(harness_info(), "harness_status's summary."),
                true,
            ),
            (
                "mode",
                s("The operator's mode: read-only, control or full."),
                true,
            ),
            (
                "device",
                s("This tunnel device (control and full mode, over the tunnel)."),
                false,
            ),
            (
                "paired_devices",
                strs("The other paired devices (control and full mode)."),
                false,
            ),
        ],
    )
}

fn session_list() -> Value {
    obj(
        "SessionList",
        "session_list: candi sessions and the one in scope.",
        &[
            ("scope", s("The operator's session."), true),
            ("sessions", arr(session_info(), "The sessions."), true),
        ],
    )
}

fn session_move() -> Value {
    obj(
        "SessionMove",
        "session_move: the `jonggrang session move --json` document.",
        &[
            (
                "moved",
                json!({"type": ["boolean", "string"], "description": "true: moved; false: failed or nothing to do; \"started\": the move runs detached (the operator runs inside the source session)."}),
                true,
            ),
            ("from", s("The session it left."), false),
            ("to", s("The session it moved to."), false),
            ("workspace", s("Its workspace."), false),
            (
                "up_exit",
                int("The exit code of `jonggrang up` in the new session."),
                false,
            ),
            (
                "log",
                s("With moved \"started\": the move's log file."),
                false,
            ),
            ("changes", b("false: nothing to do (see lines)."), false),
            ("lines", strs("Why nothing was done."), false),
        ],
    )
}

fn session_created() -> Value {
    obj(
        "SessionCreated",
        "session_create: the new session.",
        &[
            ("created", b("Always true."), true),
            ("session", session_info(), true),
        ],
    )
}

fn session_renamed() -> Value {
    obj(
        "SessionRenamed",
        "session_rename: the session under its new name.",
        &[
            ("renamed", b("Always true."), true),
            ("from", s("Its old name."), true),
            ("session", session_info(), true),
        ],
    )
}

fn session_killed() -> Value {
    obj(
        "SessionKilled",
        "session_kill: the session after its server stopped.",
        &[
            (
                "killed",
                b("Its server was stopped (false: it was not running and delete removed it)."),
                true,
            ),
            ("deleted", b("delete removed it."), false),
            ("session", session_info(), true),
        ],
    )
}

/// The result schema of `tool`, for tools whose SDK methods are typed.
pub fn output_schema(tool: &str) -> Option<Value> {
    Some(match tool {
        "files_list" => files_list(),
        "grep" => grep(),
        "git_status" => git_status(),
        "git_log" => git_log(),
        "git_branches" => git_branches(),
        "git_diff" => git_diff(),
        "host_info" => host_info(),
        "ping" => ping(),
        "session_list" => session_list(),
        "session_move" => session_move(),
        "session_create" => session_created(),
        "session_rename" => session_renamed(),
        "session_kill" => session_killed(),
        _ => return None,
    })
}

/// Where `v` breaks `schema` (the subset above: type, properties,
/// required, items), or None. Unknown keys are allowed.
pub fn violation(v: &Value, schema: &Value, at: &str) -> Option<String> {
    let types: Vec<&str> = match &schema["type"] {
        Value::String(t) => vec![t.as_str()],
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        _ => vec![],
    };
    let ok = types.is_empty()
        || types.iter().any(|t| match *t {
            "string" => v.is_string(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            "boolean" => v.is_boolean(),
            "null" => v.is_null(),
            "array" => v.is_array(),
            "object" => v.is_object(),
            _ => false,
        });
    if !ok {
        return Some(format!("{at}: {v} is not {types:?}"));
    }
    if let (Some(o), Some(props)) = (v.as_object(), schema["properties"].as_object()) {
        for r in schema["required"].as_array().into_iter().flatten() {
            let r = r.as_str().unwrap_or_default();
            if !o.contains_key(r) {
                return Some(format!("{at}: missing {r}"));
            }
        }
        for (k, sub) in props {
            if let Some(x) = o.get(k) {
                if let Some(e) = violation(x, sub, &format!("{at}.{k}")) {
                    return Some(e);
                }
            }
        }
    }
    if let (Some(a), Some(items)) = (v.as_array(), schema.get("items")) {
        for (i, x) in a.iter().enumerate() {
            if let Some(e) = violation(x, items, &format!("{at}[{i}]")) {
                return Some(e);
            }
        }
    }
    None
}

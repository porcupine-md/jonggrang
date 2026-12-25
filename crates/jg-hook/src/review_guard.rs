//! The security review lane (reviewers with focus `security`, see
//! `jg_core::review`): the steps a security reviewer follows, and the
//! read-only policy it works under while it holds a security review.
//!
//! The review itself is the diff-review mode of the security-audit skill
//! (cloudflare/security-audit-skill, MIT), run by `jonggrang security …`:
//! `packet` builds the prompt, the reviewer follows it with read-only tools
//! and writes its JSON reply to [`reply_file`], `gate` checks the reply and
//! approves or rejects the lane. The skill's rule for that reviewer is "file
//! read, file search and content search tools, and nothing else", so while
//! the claim is held the hooks allow only reads, the reply files, and a few
//! read-only shell commands ([`check_bash`]).

/// The review lane (and reviewer focus) of security reviews.
pub const SECURITY_LANE: &str = "security";

/// Where a task's review files live (root-relative).
pub fn review_dir(task: &str) -> String {
    format!(".jonggrang/reviews/{task}")
}

/// The reviewer's JSON reply to the packet (root-relative).
pub fn reply_file(task: &str) -> String {
    format!("{}/review-output.txt", review_dir(task))
}

/// The second check's reply (root-relative).
pub fn verdicts_file(task: &str) -> String {
    format!("{}/review-verdicts.txt", review_dir(task))
}

/// May a security reviewer holding a review of `task` write `rel` (a
/// root-relative path)? Only its reply files.
pub fn may_write(task: &str, rel: &str) -> bool {
    rel == reply_file(task) || rel == verdicts_file(task)
}

/// What a security reviewer does with task `task` (`kind` names the
/// harness, for its tool names).
pub fn security_steps(task: &str, kind: &str) -> String {
    let tools = crate::harness::tools_of(kind);
    format!(
        "Security review of {task}: 1. run `jonggrang security packet {task}` (bash). \
         2. Read {packet} and follow it as your whole instructions, with read-only tools \
         only (read, search; no edits, no other commands: the hooks enforce it while you hold \
         this review). 3. Write your final JSON reply, exactly as the packet's Output section \
         says, to {reply}. 4. Run `jonggrang security gate {task}`: it checks the reply and \
         approves or rejects the security lane for you (do not call {approve} or {reject} \
         yourself). If the gate asks for a second check, follow what it prints.",
        packet = format_args!("{}/review-packet.md", review_dir(task)),
        reply = reply_file(task),
        approve = tools.hint_name("review_approve"),
        reject = tools.hint_name("review_reject"),
    )
}

/// Commands whose every form only reads.
const READ_ONLY: &[&str] = &["cat", "grep", "ls", "head", "tail", "wc", "pwd"];
/// `git` subcommands allowed.
const GIT_READ: &[&str] = &["show", "log", "diff"];
/// Options that make an allowed command write a file or run a program.
const BAD_OPTS: &[(&str, &[&str])] = &[
    // `-c`/`--config-env` set config (core.pager, core.fsmonitor run
    // programs); `-C`/`--git-dir`/`--work-tree` point git at another
    // repository, e.g. one committed by the task under review, whose own
    // config would then apply.
    (
        "git",
        &[
            "--output",
            "--ext-diff",
            "--textconv",
            "-c",
            "--config-env",
            "--exec-path",
            "-C",
            "--git-dir",
            "--work-tree",
        ],
    ),
    ("rg", &["--pre", "--hostname-bin", "--search-zip", "-z"]),
];

/// Is `cmd` allowed for a reviewer holding a security review? `Ok` for
/// `jonggrang security …`, `jonggrang diff …` and read-only commands
/// (cat, rg, grep, ls, head, tail, wc, pwd, git show/log/diff), alone or
/// piped into each other; `Err(why)` for anything else (redirects,
/// command lists, substitutions, other programs).
pub fn check_bash(cmd: &str) -> Result<(), String> {
    // Harmless stream plumbing, then no other redirect or control operator.
    let mut s = cmd.trim().to_string();
    for ok in ["2>/dev/null", "2>&1", "</dev/null"] {
        s = s.replace(ok, " ");
    }
    for bad in [
        ";", "&", ">", "<", "`", "$(", "${", "\n", "\r", "(", ")", "{", "}",
    ] {
        if s.contains(bad) {
            return Err(format!(
                "`{bad}` is not allowed (one read-only command, or a pipe of them)"
            ));
        }
    }
    if s.trim().is_empty() {
        return Err("empty command".into());
    }
    for seg in s.split('|') {
        let words = shell_words(seg)?;
        let Some(first) = words.first() else {
            return Err("empty pipe segment".into());
        };
        let prog = first.rsplit('/').next().unwrap_or(first);
        let args = &words[1..];
        match prog {
            // Not `security install` (it replaces the skill the gate runs)
            // nor `audit`: only the two review steps.
            "jonggrang" => match (
                args.first().map(String::as_str),
                args.get(1).map(String::as_str),
            ) {
                (Some("security"), Some("packet" | "gate")) | (Some("diff"), _) => {}
                _ => {
                    return Err(
                        "only `jonggrang security packet|gate …` and `jonggrang diff …`".into(),
                    )
                }
            },
            "git" => {
                let sub = args
                    .iter()
                    .find(|a| !a.starts_with('-'))
                    .map(String::as_str);
                if !sub.is_some_and(|s| GIT_READ.contains(&s)) {
                    return Err("only `git show`, `git log` and `git diff`".into());
                }
                bad_opts("git", args)?;
            }
            "rg" => bad_opts("rg", args)?,
            p if READ_ONLY.contains(&p) => {}
            p => return Err(format!("`{p}` is not one of the read-only commands")),
        }
    }
    Ok(())
}

fn bad_opts(prog: &str, args: &[String]) -> Result<(), String> {
    let Some((_, bad)) = BAD_OPTS.iter().find(|(p, _)| *p == prog) else {
        return Ok(());
    };
    for a in args {
        let name = a.split('=').next().unwrap_or(a);
        if bad.contains(&name) {
            return Err(format!(
                "`{prog} {name}` is not allowed (it writes or runs a program)"
            ));
        }
    }
    Ok(())
}

/// Split one segment into words: whitespace outside quotes, single and
/// double quotes removed. A backslash escapes the next character.
fn shell_words(seg: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has = false;
    let mut q: Option<char> = None;
    let mut it = seg.chars();
    while let Some(c) = it.next() {
        match (q, c) {
            (None, '\'' | '"') => {
                q = Some(c);
                has = true;
            }
            (Some(open), c) if c == open => q = None,
            (Some('"') | None, '\\') => {
                if let Some(n) = it.next() {
                    cur.push(n);
                    has = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (_, c) => {
                cur.push(c);
                has = true;
            }
        }
    }
    if q.is_some() {
        return Err("unbalanced quote".into());
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_reads_and_the_review_commands() {
        for ok in [
            "jonggrang security packet t3",
            "jonggrang security gate t3 --verdicts .jonggrang/reviews/t3/review-verdicts.txt",
            "/usr/local/bin/jonggrang diff t3",
            "cat crates/a.rs",
            "rg -n 'fn main' crates | head -20",
            "grep -rn foo src 2>/dev/null",
            "git log --oneline -5",
            "git --no-pager show HEAD:src/lib.rs",
            "git diff HEAD~1 -- src",
            "ls -la",
            "wc -l a.rs b.rs",
        ] {
            assert_eq!(check_bash(ok), Ok(()), "{ok}");
        }
    }

    #[test]
    fn refuses_writes_lists_and_other_programs() {
        for bad in [
            "cat a > b",
            "cat a; rm b",
            "ls && touch x",
            "echo hi",
            "sed -i s/a/b/ f",
            "python3 -c 'print(1)'",
            "git commit -m x",
            "git diff --output=x",
            "git diff --ext-diff",
            "git -c core.pager=sh log",
            "rg --pre ./x foo",
            "cat $(ls)",
            "cat `ls`",
            "jonggrang task done",
            "jonggrang review approve",
            "jonggrang security install --from . --ref abc --force",
            "jonggrang security install",
            "jonggrang security audit",
            "jonggrang --root /x security gate t3",
            "git --config-env=core.fsmonitor=X diff",
            "git -C evil log",
            "git --git-dir=evil log",
            "git --work-tree=. --git-dir evil diff",
            "cat 'unbalanced",
            "ls &",
        ] {
            assert!(check_bash(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn reply_files_only() {
        assert!(may_write("t3", ".jonggrang/reviews/t3/review-output.txt"));
        assert!(may_write("t3", ".jonggrang/reviews/t3/review-verdicts.txt"));
        assert!(!may_write("t3", ".jonggrang/reviews/t4/review-output.txt"));
        assert!(!may_write("t3", "src/lib.rs"));
        let s = security_steps("t3", "claude");
        assert!(s.contains("jonggrang security packet t3"), "{s}");
        assert!(s.contains(".jonggrang/reviews/t3/review-output.txt"), "{s}");
        assert!(s.contains("jonggrang security gate t3"), "{s}");
    }
}

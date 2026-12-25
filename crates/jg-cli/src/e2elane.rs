//! The `e2e` review lane: a reviewer with `focus: e2e` runs the end-to-end
//! scenarios that cover a task's change (`jonggrang e2e review tN`).
//!
//! The lane applies to tasks whose touched paths match its `paths` (by
//! default `jg_core::review::E2E_DEFAULT_PATHS`). For one task, the paths
//! its commits touched are matched against each scenario's `covers:` globs
//! ([`scenarios_for`]); the chosen scenarios run with `jonggrang e2e run
//! --json` built from the task's commit (exported with `git archive` into
//! `target/e2e-lane/`, built there; `--here` uses this binary and ./e2e),
//! and the runner's JSON becomes the lane's verdict ([`verdict`]): approve
//! when nothing FAILed (the note lists each scenario and its time, skips
//! and known failures), reject with the failing scenarios' output. A
//! SKIP-only run, or a change no scenario covers, approves with a note
//! saying so; `known_fail` scenarios never block.
use crate::project::Project;
use crate::style::{green, red};
use anyhow::{bail, Context};
use jg_core::review::E2E_LANE;
use jg_proto::{Inbox, Ledger, Role, TaskStatus};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What one scenario covers (from its `covers:` list).
#[derive(Debug, Clone)]
pub struct Cover {
    pub name: String,
    pub covers: Vec<String>,
}

/// Names of the scenarios (in `all`'s order) with a `covers` glob matching
/// one of `touched`.
pub fn scenarios_for(touched: &[String], all: &[Cover]) -> Vec<String> {
    all.iter()
        .filter(|c| {
            c.covers
                .iter()
                .any(|g| touched.iter().any(|p| jg_core::glob::matches(g, p)))
        })
        .map(|c| c.name.clone())
        .collect()
}

/// The lane's decision on one runner result.
#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    pub approve: bool,
    /// The approval note, or the rejection reason.
    pub text: String,
}

/// Longest rejection reason (the failing output is cut to fit).
const MAX_REASON: usize = 6000;

fn secs(s: &Value) -> String {
    format!("{:.1}s", s["secs"].as_f64().unwrap_or(0.0))
}

fn last_lines(s: &str, n: usize) -> String {
    let v: Vec<&str> = s.lines().collect();
    v[v.len().saturating_sub(n)..].join("\n")
}

/// Map `jonggrang e2e run --json` output to approve / reject. `Err` when
/// it is not runner output (the run itself broke: no verdict).
pub fn verdict(run: &Value) -> anyhow::Result<Verdict> {
    let Some(all) = run["scenarios"].as_array() else {
        bail!("not e2e runner output (no `scenarios`)");
    };
    let with = |st: &str| -> Vec<&Value> { all.iter().filter(|s| s["status"] == st).collect() };
    let (pass, fail, skip, xfail) = (with("PASS"), with("FAIL"), with("SKIP"), with("XFAIL"));
    let list = |v: &[&Value], why: bool| -> String {
        v.iter()
            .map(|s| {
                let name = s["name"].as_str().unwrap_or("?");
                match s["reason"].as_str().filter(|r| why && !r.is_empty()) {
                    Some(r) => format!("{name} ({}: {r})", secs(s)),
                    None => format!("{name} ({})", secs(s)),
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut tail = Vec::new();
    if !skip.is_empty() {
        tail.push(format!("skipped {}", list(&skip, true)));
    }
    if !xfail.is_empty() {
        tail.push(format!(
            "known failures (not blocking) {}",
            list(&xfail, true)
        ));
    }
    if !fail.is_empty() {
        let mut text = format!(
            "e2e: {} of {} scenario(s) failed: {}.",
            fail.len(),
            all.len(),
            list(&fail, false)
        );
        if !pass.is_empty() {
            text.push_str(&format!(" Passed {}.", list(&pass, false)));
        }
        for t in &tail {
            text.push_str(&format!(" {}{}.", t[..1].to_uppercase(), &t[1..]));
        }
        for s in &fail {
            text.push_str(&format!(
                "\n\n── {} FAIL",
                s["name"].as_str().unwrap_or("?")
            ));
            if let Some(r) = s["reason"].as_str().filter(|r| !r.is_empty()) {
                text.push_str(&format!(": {r}"));
            }
            if let Some(e) = s["detail"]["error"].as_str() {
                text.push('\n');
                text.push_str(&last_lines(e, 30));
            }
            for p in s["detail"]["panes"].as_array().into_iter().flatten() {
                text.push_str(&format!("\n── pane {}\n", p["pane"].as_str().unwrap_or("")));
                text.push_str(&last_lines(p["tail"].as_str().unwrap_or(""), 15));
            }
            for n in s["notes"].as_array().into_iter().flatten() {
                text.push_str(&format!("\nnote: {}", n.as_str().unwrap_or("")));
            }
        }
        text.push_str("\n\nRerun: `jonggrang e2e run ");
        text.push_str(
            &fail
                .iter()
                .map(|s| s["name"].as_str().unwrap_or("?"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        text.push('`');
        if text.chars().count() > MAX_REASON {
            text = text.chars().take(MAX_REASON).collect::<String>() + "\n…(cut)";
        }
        return Ok(Verdict {
            approve: false,
            text,
        });
    }
    let mut parts = Vec::new();
    if all.is_empty() {
        parts.push("e2e: no scenario covers this change".to_string());
    } else if pass.is_empty() {
        parts.push(format!(
            "e2e: nothing ran, every scenario was skipped or a known failure ({} scenario(s))",
            all.len()
        ));
    } else {
        parts.push(format!("e2e: passed {}", list(&pass, false)));
    }
    parts.extend(tail);
    Ok(Verdict {
        approve: true,
        text: parts.join("; "),
    })
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("run git")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Paths the commits changed (sorted, no duplicates).
pub fn touched(root: &Path, commits: &[String]) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    for c in commits {
        let s = git(
            root,
            &[
                "diff-tree",
                "--no-commit-id",
                "--name-only",
                "-r",
                "--root",
                c,
            ],
        )?;
        out.extend(s.lines().filter(|l| !l.is_empty()).map(str::to_string));
    }
    out.sort();
    out.dedup();
    Ok(out)
}

/// The caller, when it is a reviewer with focus `e2e`. `Err` says why not.
fn e2e_reviewer(p: &Project, who: Option<&str>) -> Result<String, String> {
    let Some(who) = who else {
        return Err("no agent (JG_AGENT): run it as the e2e reviewer".into());
    };
    let a = p
        .ledger
        .get_agent(who)
        .map_err(|_| format!("{who} is not an agent of this team"))?;
    if a.role != Role::Reviewer {
        return Err(format!(
            "{} is a {}, not an e2e reviewer",
            a.name,
            a.role.as_str()
        ));
    }
    let focus = p.ledger.agent_focus(&a.id).map_err(|e| e.to_string())?;
    if focus != E2E_LANE {
        return Err(format!("{} reviews lane {focus}, not {E2E_LANE}", a.name));
    }
    Ok(a.id)
}

/// The binary and scenario dir to test `sha` with: a build of that commit
/// (exported to `target/e2e-lane/src-<who>`, built into
/// `target/e2e-lane/target`), or with `here` this binary and ./e2e.
fn prepare(root: &Path, sha: &str, who: &str, here: bool) -> anyhow::Result<(PathBuf, PathBuf)> {
    if here || !root.join("crates/jg-cli/Cargo.toml").is_file() {
        let bin = match std::env::var("JG_E2E_BIN") {
            Ok(b) if !b.is_empty() => PathBuf::from(b),
            _ => std::env::current_exe()?,
        };
        return Ok((bin, root.join("e2e")));
    }
    let base = root.join("target/e2e-lane");
    let src = base.join(format!("src-{who}"));
    if src.exists() {
        std::fs::remove_dir_all(&src).with_context(|| format!("clear {}", src.display()))?;
    }
    std::fs::create_dir_all(&src)?;
    let mut archive = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["archive", "--format=tar", sha])
        .stdout(Stdio::piped())
        .spawn()
        .context("run git archive")?;
    let tar = Command::new("tar")
        .arg("-x")
        .arg("-C")
        .arg(&src)
        .stdin(archive.stdout.take().context("git archive stdout")?)
        .status()
        .context("run tar")?;
    if !archive.wait()?.success() || !tar.success() {
        bail!("could not export commit {sha} to {}", src.display());
    }
    let target = base.join("target");
    eprintln!(
        "building commit {} in {} …",
        &sha[..sha.len().min(12)],
        src.display()
    );
    let st = Command::new("cargo")
        .args(["build", "-q", "-p", "jg-cli", "--bin", "jonggrang"])
        .current_dir(&src)
        .env("CARGO_TARGET_DIR", &target)
        .stdin(Stdio::null())
        .status()
        .context("run cargo build")?;
    if !st.success() {
        bail!("cargo build of commit {sha} failed");
    }
    Ok((target.join("debug/jonggrang"), src.join("e2e")))
}

/// Run `names` with `bin e2e run --json` and return its JSON.
fn run_scenarios(bin: &Path, dir: &Path, names: &[String], keep: bool) -> anyhow::Result<Value> {
    let mut c = Command::new(bin);
    c.args(["e2e", "run", "--json", "--dir"])
        .arg(dir)
        .args(names)
        .env("JG_E2E_BIN", bin)
        .stdin(Stdio::null())
        .stderr(Stdio::inherit());
    if keep {
        c.arg("--keep");
    }
    let out = c
        .output()
        .with_context(|| format!("run {}", bin.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(&text).with_context(|| {
        format!(
            "e2e run exited {:?} without JSON: {}",
            out.status.code(),
            last_lines(&text, 20)
        )
    })
}

/// Options of `jonggrang e2e review`.
pub struct ReviewOpts {
    pub task: String,
    pub who: Option<String>,
    /// Only print the scenarios that would run.
    pub plan: bool,
    /// Use this runner JSON instead of running scenarios.
    pub results: Option<PathBuf>,
    /// Test with this binary and ./e2e, not a build of the task's commit.
    pub here: bool,
    pub keep: bool,
}

/// `jonggrang e2e review tN`. Returns the exit code (0 approved / planned,
/// 1 rejected or no ledger change).
pub fn review(root: &Path, o: ReviewOpts, json: bool) -> anyhow::Result<i32> {
    let p = crate::project::open(root)?;
    let t = p.ledger.get_task(&o.task)?;
    let me = e2e_reviewer(&p, o.who.as_deref());
    let commits = crate::security::task_commits(root, &t.id)?;
    let Some(sha) = commits.last().cloned() else {
        bail!(
            "task {} has no commit (no `Jonggrang-Task: {}` trailer)",
            t.id,
            t.id
        );
    };
    let paths = touched(root, &commits)?;
    let me_id = me.clone().unwrap_or_else(|_| "anyone".into());
    let (bin, dir) = if o.plan || o.results.is_some() {
        (PathBuf::new(), root.join("e2e"))
    } else {
        if t.status != TaskStatus::Approval {
            bail!(
                "task {} is {}, not awaiting approval",
                t.id,
                t.status.as_str()
            );
        }
        if let Err(why) = &me {
            bail!("{why}");
        }
        prepare(root, &sha, &me_id, o.here)?
    };
    let covers: Vec<Cover> = if dir.is_dir() {
        crate::e2e::load_covers(&dir)?
    } else {
        Vec::new()
    };
    let names = scenarios_for(&paths, &covers);
    if o.plan {
        if json {
            crate::task::print_json(&json!({"task": t.id, "commit": sha, "touched": paths,
                "scenarios": names}));
        } else if names.is_empty() {
            println!(
                "{}: no e2e scenario covers its {} touched path(s)",
                t.id,
                paths.len()
            );
        } else {
            println!("{}: jonggrang e2e run {}", t.id, names.join(" "));
        }
        return Ok(0);
    }
    let run = match (&o.results, names.is_empty()) {
        (Some(f), _) => serde_json::from_str(
            &std::fs::read_to_string(f).with_context(|| format!("read {}", f.display()))?,
        )
        .with_context(|| format!("{} is not JSON", f.display()))?,
        (None, true) => json!({"scenarios": []}),
        (None, false) => run_scenarios(&bin, &dir, &names, o.keep)?,
    };
    let v = verdict(&run)?;
    let (line, ok) = act(&p, &t.id, me, &v);
    if json {
        crate::task::print_json(&json!({"task": t.id, "commit": sha, "scenarios": names,
            "approve": v.approve, "text": v.text, "applied": ok, "result": line}));
    } else {
        println!("{line}");
    }
    Ok(if ok && v.approve { 0 } else { 1 })
}

/// Apply `v` to the e2e lane of `task` as `me`. Returns what happened and
/// whether the ledger changed.
fn act(p: &Project, task: &str, me: Result<String, String>, v: &Verdict) -> (String, bool) {
    let me = match me {
        Ok(m) => m,
        Err(why) => return (format!("{}\nNo ledger change: {why}.", v.text), false),
    };
    if v.approve {
        return match p
            .ledger
            .review_approve_lane(task, &me, Some(E2E_LANE), Some(&v.text))
        {
            Ok(t) => (
                format!(
                    "{} e2e lane of {task} approved: {} (task is {})",
                    green("✔"),
                    v.text,
                    t.status.as_str()
                ),
                true,
            ),
            Err(e) => (
                format!("{}\nApproving the e2e lane failed: {e}", v.text),
                false,
            ),
        };
    }
    match p
        .ledger
        .review_reject_lane(task, &me, Some(E2E_LANE), &v.text)
    {
        Ok(t) => {
            let mut told = String::new();
            if let Some(a) = &t.assignee {
                let body = format!(
                    "The e2e review rejected task {task} ({}).\n{}\nIt is queued for you again (its commit stays). Call task_next to take it back, fix it, and task_done.",
                    t.title, v.text
                );
                if p.inbox.send(&me, a, &body).is_ok() {
                    told = format!(" {} was told.", jg_proto::AgentNames::of(&p.ledger).name(a));
                }
            }
            (
                format!(
                    "{} e2e lane of {task} rejected: it is {} again.{told}\n{}",
                    red("✗"),
                    t.status.as_str(),
                    v.text
                ),
                true,
            )
        }
        Err(e) => (
            format!("Rejecting the e2e lane failed: {e}\n{}", v.text),
            false,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cover(name: &str, globs: &[&str]) -> Cover {
        Cover {
            name: name.into(),
            covers: globs.iter().map(|g| g.to_string()).collect(),
        }
    }

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn touched_paths_pick_the_scenarios_that_cover_them() {
        let all = [
            cover(
                "worker-flow",
                &["crates/jg-cli/src/{board,agentcmd}.rs", "crates/jg-core/**"],
            ),
            cover(
                "placement-order",
                &[
                    "crates/jg-cli/src/placement.rs",
                    "crates/jg-cli/src/placement/**",
                ],
            ),
            cover("remote-attach", &["candi/src/remote/**"]),
            cover("nothing", &[]),
        ];
        assert_eq!(
            scenarios_for(&s(&["crates/jg-cli/src/board.rs"]), &all),
            ["worker-flow"]
        );
        assert_eq!(
            scenarios_for(
                &s(&[
                    "candi/src/remote/ssh.rs",
                    "crates/jg-cli/src/placement/tests.rs"
                ]),
                &all
            ),
            ["placement-order", "remote-attach"],
            "in scenario order"
        );
        assert!(scenarios_for(&s(&["README.md"]), &all).is_empty());
        assert!(scenarios_for(&[], &all).is_empty());
    }

    fn sc(name: &str, status: &str, secs: f64) -> Value {
        json!({"name": name, "status": status, "secs": secs, "reason": null,
               "detail": null, "notes": []})
    }

    #[test]
    fn all_pass_approves_with_names_and_timings() {
        let v = verdict(&json!({"scenarios": [sc("worker-flow", "PASS", 12.34),
                                               sc("branch", "PASS", 3.0)]}))
        .unwrap();
        assert!(v.approve);
        assert_eq!(v.text, "e2e: passed worker-flow (12.3s), branch (3.0s)");
    }

    #[test]
    fn a_failure_rejects_with_its_output() {
        let mut f = sc("placement-order", "FAIL", 8.0);
        f["reason"] = json!("step 4 (layout): tabs differ");
        f["detail"] = json!({"error": "want [team, worker-1]\ngot [team, worker-2]",
                             "panes": [{"pane": "w1:1", "tail": "line\nlast line"}]});
        let mut x = sc("compact-placed-tab", "XFAIL", 2.0);
        x["reason"] = json!("known: compact ignores placement");
        let v = verdict(&json!({"scenarios": [sc("worker-flow", "PASS", 1.0), f, x]})).unwrap();
        assert!(!v.approve);
        assert!(
            v.text
                .starts_with("e2e: 1 of 3 scenario(s) failed: placement-order (8.0s)."),
            "{}",
            v.text
        );
        assert!(v.text.contains("Passed worker-flow (1.0s)."), "{}", v.text);
        assert!(v.text.contains("Known failures (not blocking) compact-placed-tab (2.0s: known: compact ignores placement)"), "{}", v.text);
        assert!(v.text.contains("── placement-order FAIL: step 4 (layout): tabs differ\nwant [team, worker-1]\ngot [team, worker-2]"), "{}", v.text);
        assert!(
            v.text.contains("── pane w1:1\nline\nlast line"),
            "{}",
            v.text
        );
        assert!(
            v.text
                .ends_with("Rerun: `jonggrang e2e run placement-order`"),
            "{}",
            v.text
        );
    }

    #[test]
    fn known_failures_and_skips_do_not_block() {
        let mut k = sc("remote-attach", "SKIP", 0.0);
        k["reason"] = json!("host l4 unreachable");
        let v = verdict(
            &json!({"scenarios": [sc("a", "PASS", 1.0), sc("b", "XFAIL", 2.0), k.clone()]}),
        )
        .unwrap();
        assert!(v.approve);
        assert_eq!(
            v.text,
            "e2e: passed a (1.0s); skipped remote-attach (0.0s: host l4 unreachable); \
             known failures (not blocking) b (2.0s)"
        );
        let v = verdict(&json!({"scenarios": [k]})).unwrap();
        assert!(v.approve, "skip-only approves");
        assert!(
            v.text
                .starts_with("e2e: nothing ran, every scenario was skipped"),
            "{}",
            v.text
        );
        let v = verdict(&json!({"scenarios": []})).unwrap();
        assert!(
            v.approve && v.text == "e2e: no scenario covers this change",
            "{}",
            v.text
        );
    }

    /// Every scenario in the source tree says what it covers, and every
    /// default path of the e2e lane is covered by some scenario.
    #[test]
    fn the_source_scenarios_cover_the_lane() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../e2e");
        let all = crate::e2e::load_covers(&dir).unwrap();
        assert!(!all.is_empty());
        for c in &all {
            assert!(!c.covers.is_empty(), "scenario {} has no covers:", c.name);
        }
        for g in jg_core::review::E2E_DEFAULT_PATHS {
            assert!(
                all.iter()
                    .any(|c| c.covers.iter().any(|x| jg_core::glob::overlap(g, x))),
                "no scenario covers {g}"
            );
        }
    }

    #[test]
    fn broken_runner_output_gives_no_verdict() {
        assert!(verdict(&json!({"error": "boom"})).is_err());
    }

    #[test]
    fn a_long_failure_is_cut() {
        let mut f = sc("x", "FAIL", 1.0);
        f["detail"] = json!({"panes": (0..50).map(|i| json!({"pane": i.to_string(),
            "tail": "y".repeat(400)})).collect::<Vec<_>>()});
        let v = verdict(&json!({"scenarios": [f]})).unwrap();
        assert!(!v.approve && v.text.ends_with("…(cut)"));
        assert!(v.text.chars().count() <= MAX_REASON + 10);
    }
}

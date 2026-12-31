//! `jonggrang clean`: free the disk that gates and builds fill.
//!
//! Two things grow without bound in a busy project. Gate copies under
//! `.git/jg-gate/` that older versions made per gate (or a broken slot),
//! and cargo build units in the target dir that nothing has used for days
//! (old dependency versions, old flags, removed tests). `clean` removes the
//! stale gate dirs and prunes those units: a unit is `build/<pkg>/<hash>`
//! (cargo's newer layout) or `.fingerprint/<pkg>-<hash>` with its
//! `build/<pkg>-<hash>` dir and `deps/` files (older layout), plus
//! `incremental/<crate>-<hash>` dirs. "Used" is the newest access or change
//! time of the unit's fingerprint files: cargo reads them on every build
//! that checks the unit, so a unit a build still needs stays.
//!
//! It never deletes the target dir wholesale, and refuses to prune while a
//! cargo or rustc process works in this project (`--force` overrides).
//! See docs/commands.md.
use clap::Args;
use serde::Serialize;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

#[derive(Args, Debug, Clone)]
pub struct CleanArgs {
    /// Prune build units not used for this long: a number with s, m, h, d
    /// or w (e.g. 12h, 3d, 2w).
    #[arg(long, value_name = "AGE", default_value = "3d")]
    pub older_than: String,
    /// Show what would be removed and how much space it frees; remove
    /// nothing.
    #[arg(long)]
    pub dry_run: bool,
    /// Prune even while a cargo or rustc process runs in this project.
    #[arg(long)]
    pub force: bool,
    /// The cargo target dir (default: $CARGO_TARGET_DIR, else
    /// <root>/target).
    #[arg(long, value_name = "DIR")]
    pub target_dir: Option<PathBuf>,
    /// Only remove stale gate dirs; leave the target dir alone.
    #[arg(long)]
    pub gates_only: bool,
}

/// Parse `12h`, `3d`, `2w`, `90m`, `30s` (a bare number is days).
pub fn parse_age(s: &str) -> anyhow::Result<Duration> {
    let s = s.trim();
    let (num, unit) = match s.char_indices().find(|(_, c)| !c.is_ascii_digit()) {
        Some((i, _)) => (&s[..i], &s[i..]),
        None => (s, "d"),
    };
    let n: u64 = num
        .parse()
        .map_err(|_| anyhow::anyhow!("bad age {s:?}: use e.g. 12h, 3d, 2w"))?;
    let secs = match unit {
        "s" => 1,
        "m" => 60,
        "h" => 3600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        _ => anyhow::bail!("bad age {s:?}: use e.g. 12h, 3d, 2w"),
    };
    Ok(Duration::from_secs(n * secs))
}

/// The target dir: `--target-dir`, else `$CARGO_TARGET_DIR`, else
/// `<root>/target`; a relative path is taken from `root`.
pub fn target_dir(root: &Path, arg: Option<&Path>) -> PathBuf {
    let p = match arg {
        Some(p) => p.to_path_buf(),
        None => match std::env::var_os("CARGO_TARGET_DIR") {
            Some(v) if !v.is_empty() => PathBuf::from(v),
            _ => PathBuf::from("target"),
        },
    };
    if p.is_relative() {
        root.join(p)
    } else {
        p
    }
}

/// Bytes on disk under `p` (allocated blocks; symlinks not followed).
pub fn disk_usage(p: &Path) -> u64 {
    let Ok(m) = p.symlink_metadata() else {
        return 0;
    };
    let own = m.blocks() * 512;
    if !m.is_dir() {
        return own;
    }
    let Ok(rd) = std::fs::read_dir(p) else {
        return own;
    };
    own + rd.flatten().map(|e| disk_usage(&e.path())).sum::<u64>()
}

/// The latest use of `p` and, for a dir, of everything in it (to `depth`
/// levels): a file's access or change time, a dir's change time. A dir's
/// access time is left out: listing it (this scan, `ls`) bumps it.
fn last_use(p: &Path, depth: u8) -> Option<SystemTime> {
    let m = p.symlink_metadata().ok()?;
    let mut t = if m.is_dir() {
        m.modified().ok()
    } else {
        newest(m.accessed().ok(), m.modified().ok())
    };
    if m.is_dir() && depth > 0 {
        if let Ok(rd) = std::fs::read_dir(p) {
            for e in rd.flatten() {
                t = newest(t, last_use(&e.path(), depth - 1));
            }
        }
    }
    t
}

fn newest(a: Option<SystemTime>, b: Option<SystemTime>) -> Option<SystemTime> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, None) => a,
        (None, b) => b,
    }
}

/// A build unit to prune: the paths that make it up.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Unit {
    /// `<pkg>/<hash>` or `<pkg>-<hash>`, for the report.
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub bytes: u64,
}

fn dirs(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(p)
        .map(|r| {
            r.flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn file_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Profile dirs of a target dir (`debug`, `release`, `<triple>/debug`, …):
/// those holding cargo's lock file, `build/`, `.fingerprint/` or
/// `incremental/`.
pub fn profile_dirs(target: &Path) -> Vec<PathBuf> {
    let is_profile = |d: &Path| {
        [".cargo-lock", ".fingerprint", "incremental"]
            .iter()
            .any(|n| d.join(n).exists())
    };
    let mut out = Vec::new();
    for d in dirs(target) {
        if is_profile(&d) {
            out.push(d);
        } else {
            out.extend(dirs(&d).into_iter().filter(|s| is_profile(s)));
        }
    }
    out
}

/// The hash after the last `-` of a unit name, when it looks like one.
fn unit_hash(name: &str) -> Option<&str> {
    let h = name.rsplit_once('-')?.1;
    (h.len() >= 8 && h.chars().all(|c| c.is_ascii_alphanumeric())).then_some(h)
}

/// Whether `build/<d>` is a package dir of the newer layout: its subdirs
/// are units holding `fingerprint/`, `out/` or `run/`.
fn is_new_layout_pkg(d: &Path) -> bool {
    dirs(d).iter().any(|u| {
        ["fingerprint", "out", "run"]
            .iter()
            .any(|n| u.join(n).is_dir())
            && unit_hash(&format!("x-{}", file_name(u))).is_some()
    })
}

/// Units of `profile` last used before `cutoff`.
pub fn stale_units(profile: &Path, cutoff: SystemTime) -> Vec<Unit> {
    let old = |t: Option<SystemTime>| t.is_some_and(|t| t < cutoff);
    let mut out = Vec::new();
    // Newer layout: build/<pkg>/<hash>/{fingerprint,out,run}. Both
    // layouts can sit side by side (a cargo upgrade), so both are scanned.
    for pkg in dirs(&profile.join("build")) {
        // An older-layout `build/<pkg>-<hash>` is handled with its
        // fingerprint below.
        if unit_hash(&file_name(&pkg)).is_some() && !is_new_layout_pkg(&pkg) {
            continue;
        }
        for unit in dirs(&pkg) {
            let fp = unit.join("fingerprint");
            let t = if fp.is_dir() {
                last_use(&fp, 1)
            } else {
                last_use(&unit, 1)
            };
            if old(t) {
                out.push(Unit {
                    name: format!("{}/{}", file_name(&pkg), file_name(&unit)),
                    paths: vec![unit],
                    bytes: 0,
                });
            }
        }
    }
    let fp_dir = profile.join(".fingerprint");
    {
        // Older layout: .fingerprint/<pkg>-<hash>, build/<pkg>-<hash>,
        // deps/<crate>-<hash>* and lib<crate>-<hash>*.
        let deps: Vec<PathBuf> = ["deps", "examples"]
            .iter()
            .flat_map(|d| {
                std::fs::read_dir(profile.join(d))
                    .map(|r| r.flatten().map(|e| e.path()).collect::<Vec<_>>())
                    .unwrap_or_default()
            })
            .collect();
        for fp in dirs(&fp_dir) {
            let name = file_name(&fp);
            if !old(last_use(&fp, 1)) {
                continue;
            }
            let mut paths = vec![fp.clone()];
            let b = profile.join("build").join(&name);
            if b.exists() {
                paths.push(b);
            }
            if let Some(h) = unit_hash(&name) {
                let tag = format!("-{h}");
                for d in &deps {
                    let n = file_name(d);
                    if let Some(i) = n.find(&tag) {
                        let rest = &n[i + tag.len()..];
                        if rest.is_empty() || rest.starts_with('.') {
                            paths.push(d.clone());
                        }
                    }
                }
            }
            out.push(Unit {
                name,
                paths,
                bytes: 0,
            });
        }
    }
    // incremental/<crate>-<hash>/: one session dir per build.
    for inc in dirs(&profile.join("incremental")) {
        if old(last_use(&inc, 1)) {
            out.push(Unit {
                name: format!("incremental/{}", file_name(&inc)),
                paths: vec![inc],
                bytes: 0,
            });
        }
    }
    for u in &mut out {
        u.bytes = u.paths.iter().map(|p| disk_usage(p)).sum();
    }
    out
}

/// cargo / rustc processes (pid, name) working in `root` or `target`:
/// their cwd lies there, or their command line names either.
pub fn builds_running(root: &Path, target: &Path) -> Vec<(u32, String)> {
    const NAMES: &[&str] = &["cargo", "rustc", "rustdoc", "clippy-driver", "cargo-clippy"];
    let me = std::process::id();
    let canon = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let (root, target) = (canon(root), canon(target));
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return out;
    };
    for e in rd.flatten() {
        let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else {
            continue;
        };
        if pid == me {
            continue;
        }
        let Ok(comm) = std::fs::read_to_string(e.path().join("comm")) else {
            continue;
        };
        let comm = comm.trim().to_string();
        if !NAMES.contains(&comm.as_str()) {
            continue;
        }
        let here = std::fs::read_link(e.path().join("cwd"))
            .is_ok_and(|c| c.starts_with(&root) || c.starts_with(&target));
        let named = std::fs::read(e.path().join("cmdline")).is_ok_and(|c| {
            let c = String::from_utf8_lossy(&c);
            c.contains(&*root.to_string_lossy()) || c.contains(&*target.to_string_lossy())
        });
        if here || named {
            out.push((pid, comm));
        }
    }
    out.sort();
    out
}

#[derive(Debug, Serialize)]
struct GateOut {
    path: PathBuf,
    why: String,
    bytes: u64,
    removed: bool,
}

#[derive(Debug, Serialize)]
struct Report {
    dry_run: bool,
    target_dir: PathBuf,
    older_than: String,
    gates: Vec<GateOut>,
    units: usize,
    unit_bytes: u64,
    /// Set when the target dir was left alone, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    skipped_target: Option<String>,
    freed_bytes: u64,
}

/// `jonggrang clean`.
pub fn run(root: &Path, a: &CleanArgs, json: bool) -> anyhow::Result<i32> {
    let age = parse_age(&a.older_than)?;
    let target = target_dir(root, a.target_dir.as_deref());
    let mut report = Report {
        dry_run: a.dry_run,
        target_dir: target.clone(),
        older_than: a.older_than.clone(),
        gates: Vec::new(),
        units: 0,
        unit_bytes: 0,
        skipped_target: None,
        freed_bytes: 0,
    };
    // Gate dirs: only in a git repository.
    if let Ok(stale) = jg_core::gate::isolate::stale_gate_dirs(root) {
        for d in stale {
            let bytes = disk_usage(&d.path);
            let removed = !a.dry_run && jg_core::gate::isolate::remove_stale_gate_dir(root, &d);
            if removed {
                report.freed_bytes += bytes;
            }
            report.gates.push(GateOut {
                path: d.path,
                why: d.why,
                bytes,
                removed,
            });
        }
    }
    let mut busy = Vec::new();
    if a.gates_only {
        report.skipped_target = Some("--gates-only".into());
    } else if !target.is_dir() {
        report.skipped_target = Some("no target dir".into());
    } else {
        busy = if a.force {
            Vec::new()
        } else {
            builds_running(root, &target)
        };
        let cutoff = SystemTime::now()
            .checked_sub(age)
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let units: Vec<Unit> = profile_dirs(&target)
            .iter()
            .flat_map(|p| stale_units(p, cutoff))
            .collect();
        report.units = units.len();
        report.unit_bytes = units.iter().map(|u| u.bytes).sum();
        if !busy.is_empty() && !a.dry_run {
            let list: Vec<String> = busy.iter().map(|(p, n)| format!("{n} {p}")).collect();
            report.skipped_target = Some(format!(
                "a build is running ({}); retry when it is over, or pass --force",
                list.join(", ")
            ));
        } else if !a.dry_run {
            for u in &units {
                for p in &u.paths {
                    let r = if p.is_dir() {
                        std::fs::remove_dir_all(p)
                    } else {
                        std::fs::remove_file(p)
                    };
                    if let Err(e) = r {
                        if e.kind() != std::io::ErrorKind::NotFound {
                            eprintln!("warning: remove {}: {e}", p.display());
                        }
                    }
                }
            }
            report.freed_bytes += report.unit_bytes;
        }
    }
    let refused = !busy.is_empty() && !a.dry_run;
    if json {
        println!("{}", serde_json::to_string_pretty(&report)?);
    } else {
        print_report(&report);
    }
    Ok(if refused { 1 } else { 0 })
}

fn print_report(r: &Report) {
    let hb = crate::doctor::human_bytes;
    let verb = if r.dry_run { "would remove" } else { "removed" };
    if r.gates.is_empty() {
        println!("gate dirs: none stale");
    }
    for g in &r.gates {
        let v = if r.dry_run || g.removed {
            verb
        } else {
            "kept (in use)"
        };
        println!(
            "gate dir {v}: {} ({}, {})",
            g.path.display(),
            g.why,
            hb(g.bytes)
        );
    }
    match &r.skipped_target {
        Some(why) if r.units == 0 => {
            println!("target {}: left alone ({why})", r.target_dir.display())
        }
        Some(why) => println!(
            "target {}: {} unit(s) older than {}, {}, left alone: {why}",
            r.target_dir.display(),
            r.units,
            r.older_than,
            hb(r.unit_bytes)
        ),
        None => println!(
            "target {}: {verb} {} build unit(s) not used for {} ({})",
            r.target_dir.display(),
            r.units,
            r.older_than,
            hb(r.unit_bytes)
        ),
    }
    if !r.dry_run {
        println!("freed {}", hb(r.freed_bytes));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{File, FileTimes};

    fn touch(p: &Path, ago: Duration) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        if !p.exists() {
            std::fs::write(p, b"0123456789").unwrap();
        }
        let t = SystemTime::now() - ago;
        File::options()
            .write(true)
            .open(p)
            .unwrap()
            .set_times(FileTimes::new().set_accessed(t).set_modified(t))
            .unwrap();
    }

    fn set_dir_time(p: &Path, ago: Duration) {
        let t = SystemTime::now() - ago;
        File::open(p)
            .unwrap()
            .set_times(FileTimes::new().set_accessed(t).set_modified(t))
            .unwrap();
    }

    const DAY: Duration = Duration::from_secs(86_400);

    #[test]
    fn clean_parse_age() {
        assert_eq!(parse_age("3d").unwrap(), 3 * DAY);
        assert_eq!(parse_age("12h").unwrap(), Duration::from_secs(12 * 3600));
        assert_eq!(parse_age("2w").unwrap(), 14 * DAY);
        assert_eq!(parse_age("5").unwrap(), 5 * DAY);
        assert!(parse_age("3x").is_err());
        assert!(parse_age("d").is_err());
    }

    /// A unit of the newer layout, last used `ago`.
    fn new_unit(profile: &Path, pkg: &str, hash: &str, ago: Duration) -> PathBuf {
        let u = profile.join("build").join(pkg).join(hash);
        touch(&u.join("fingerprint/lib-x"), ago);
        touch(&u.join("out/libx.rlib"), ago);
        set_dir_time(&u.join("fingerprint"), ago);
        set_dir_time(&u.join("out"), ago);
        set_dir_time(&u, ago);
        u
    }

    #[test]
    fn clean_prunes_old_units_newer_layout() {
        let d = tempfile::tempdir().unwrap();
        let target = d.path().join("target");
        let p = target.join("debug");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join(".cargo-lock"), "").unwrap();
        let old = new_unit(&p, "jg-cli", "aaaaaaaaaaaaaaaa", 10 * DAY);
        let fresh = new_unit(&p, "jg-cli", "bbbbbbbbbbbbbbbb", DAY);
        // Built long ago, but a build read its fingerprint yesterday.
        let used = new_unit(&p, "serde", "cccccccccccccccc", 10 * DAY);
        let fp = used.join("fingerprint/lib-x");
        let t = SystemTime::now() - DAY;
        File::options()
            .write(true)
            .open(&fp)
            .unwrap()
            .set_times(FileTimes::new().set_accessed(t))
            .unwrap();
        let inc_old = p.join("incremental/jg_cli-1abcdefgh");
        touch(&inc_old.join("s-1/dep-graph.bin"), 10 * DAY);
        set_dir_time(&inc_old.join("s-1"), 10 * DAY);
        set_dir_time(&inc_old, 10 * DAY);
        assert_eq!(profile_dirs(&target), vec![p.clone()]);
        let units = stale_units(&p, SystemTime::now() - 3 * DAY);
        let names: Vec<_> = units.iter().map(|u| u.name.as_str()).collect();
        assert_eq!(
            names,
            vec!["jg-cli/aaaaaaaaaaaaaaaa", "incremental/jg_cli-1abcdefgh"]
        );
        assert!(units.iter().all(|u| u.bytes > 0));
        // Dry run: nothing goes.
        let args = |dry_run| CleanArgs {
            older_than: "3d".into(),
            dry_run,
            force: true,
            target_dir: Some(target.clone()),
            gates_only: false,
        };
        assert_eq!(run(d.path(), &args(true), true).unwrap(), 0);
        assert!(old.exists() && inc_old.exists());
        assert_eq!(run(d.path(), &args(false), true).unwrap(), 0);
        assert!(!old.exists() && !inc_old.exists());
        assert!(fresh.exists() && used.exists());
    }

    #[test]
    fn clean_prunes_old_units_older_layout() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("target/debug");
        let h = "0123456789abcdef";
        let fp = p.join(format!(".fingerprint/foo-{h}"));
        touch(&fp.join("lib-foo"), 10 * DAY);
        set_dir_time(&fp, 10 * DAY);
        touch(&p.join(format!("build/foo-{h}/out/x")), 10 * DAY);
        touch(&p.join(format!("deps/libfoo-{h}.rlib")), 10 * DAY);
        touch(&p.join(format!("deps/foo-{h}.d")), 10 * DAY);
        touch(&p.join(format!("deps/foo-{h}")), 10 * DAY);
        touch(&p.join(format!("deps/foo-{h}0.d")), 10 * DAY);
        let keep = p.join(".fingerprint/bar-fedcba9876543210");
        touch(&keep.join("lib-bar"), DAY);
        let units = stale_units(&p, SystemTime::now() - 3 * DAY);
        assert_eq!(units.len(), 1, "{units:?}");
        let mut got: Vec<String> = units[0]
            .paths
            .iter()
            .map(|x| x.strip_prefix(&p).unwrap().display().to_string())
            .collect();
        got.sort();
        assert_eq!(
            got,
            vec![
                format!(".fingerprint/foo-{h}"),
                format!("build/foo-{h}"),
                format!("deps/foo-{h}"),
                format!("deps/foo-{h}.d"),
                format!("deps/libfoo-{h}.rlib"),
            ]
        );
    }

    #[test]
    fn clean_refuses_while_a_build_runs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let p = root.join("target/debug");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join(".cargo-lock"), "").unwrap();
        let old = new_unit(&p, "x", "aaaaaaaaaaaaaaaa", 10 * DAY);
        // A process named `cargo` working in the project: a script's comm is
        // its file name (a copied binary may be a multicall one).
        let bin = root.join("bin/cargo");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "#!/bin/sh\nwhile :; do sleep 0.1; done\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut child = std::process::Command::new(&bin)
            .current_dir(root)
            .spawn()
            .unwrap();
        let mut seen = false;
        for _ in 0..50 {
            if builds_running(root, &root.join("target"))
                .iter()
                .any(|(pid, _)| *pid == child.id())
            {
                seen = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let args = CleanArgs {
            older_than: "3d".into(),
            dry_run: false,
            force: false,
            target_dir: None,
            gates_only: false,
        };
        let code = run(root, &args, true).unwrap();
        let _ = child.kill();
        let _ = child.wait();
        assert!(seen, "the cargo process was not found");
        assert_eq!(code, 1);
        assert!(old.exists(), "pruned during a build");
    }

    #[test]
    fn clean_removes_stale_gate_dirs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let git = |args: &[&str]| {
            let o = std::process::Command::new("git")
                .arg("-C")
                .arg(root)
                .args(["-c", "user.name=t", "-c", "user.email=t@invalid"])
                .args(args)
                .output()
                .unwrap();
            assert!(o.status.success(), "git {args:?}");
        };
        git(&["init", "-q"]);
        std::fs::write(root.join("a.txt"), "a\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "init"]);
        let dead = root.join(".git/jg-gate/t1-4000000000-5");
        git(&["worktree", "add", "-q", "--detach", dead.to_str().unwrap()]);
        let dry = CleanArgs {
            older_than: "3d".into(),
            dry_run: true,
            force: false,
            target_dir: None,
            gates_only: true,
        };
        assert_eq!(run(root, &dry, true).unwrap(), 0);
        assert!(dead.exists());
        let real = CleanArgs {
            dry_run: false,
            ..dry
        };
        assert_eq!(run(root, &real, true).unwrap(), 0);
        assert!(!dead.exists());
    }
}

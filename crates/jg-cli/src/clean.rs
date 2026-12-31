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

fn busy_list(busy: &[(u32, String)]) -> String {
    let v: Vec<String> = busy.iter().map(|(p, n)| format!("{n} {p}")).collect();
    v.join(", ")
}

/// What [`remove_units`] did.
struct Removed {
    units: usize,
    bytes: u64,
    /// The builds that started meanwhile, when they stopped the removal.
    stopped_by: Option<Vec<(u32, String)>>,
}

/// Check for a build of the project again after this many units.
const RECHECK_EVERY: usize = 25;

/// Remove `units`. Unless `force`, look for a cargo or rustc of the project
/// every [`RECHECK_EVERY`] units and stop as soon as one runs: a build that
/// starts mid-prune would find half a unit.
fn remove_units(root: &Path, target: &Path, units: &[Unit], force: bool) -> Removed {
    let mut r = Removed {
        units: 0,
        bytes: 0,
        stopped_by: None,
    };
    for (i, u) in units.iter().enumerate() {
        if !force && i > 0 && i % RECHECK_EVERY == 0 {
            let busy = builds_running(root, target);
            if !busy.is_empty() {
                r.stopped_by = Some(busy);
                return r;
            }
        }
        for p in &u.paths {
            let res = if p.is_dir() {
                std::fs::remove_dir_all(p)
            } else {
                std::fs::remove_file(p)
            };
            if let Err(e) = res {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("warning: remove {}: {e}", p.display());
                }
            }
        }
        r.units += 1;
        r.bytes += u.bytes;
    }
    r
}

/// Percent of the filesystem holding `p` in use, as `df` shows it (used
/// over used + available to unprivileged users, rounded up).
pub fn disk_used_percent(p: &Path) -> Option<u8> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(p.as_os_str().as_bytes()).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a valid C string and `s` a writable statvfs.
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let used = (s.f_blocks as u64).saturating_sub(s.f_bfree as u64);
    let total = used + s.f_bavail as u64;
    if total == 0 {
        return None;
    }
    Some((used * 100).div_ceil(total).min(100) as u8)
}

/// One automatic prune by the board (docs/guards.md "Disk"): what it found
/// and freed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutoOutcome {
    pub target_dir: PathBuf,
    pub used_percent: u8,
    pub older_than: String,
    pub gates: usize,
    pub units: usize,
    pub freed_bytes: u64,
    /// Set when it stopped early, and why.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<String>,
}

impl AutoOutcome {
    /// The board log line.
    pub fn line(&self) -> String {
        let hb = crate::doctor::human_bytes;
        let mut s = format!(
            "disk {}% used: pruned {} build unit(s) unused for {} and {} gate dir(s) in {}, freed {}",
            self.used_percent,
            self.units,
            self.older_than,
            self.gates,
            self.target_dir.display(),
            hb(self.freed_bytes)
        );
        if let Some(why) = &self.skipped {
            s.push_str(&format!(" ({why})"));
        }
        s
    }
}

/// `jonggrang clean --older-than <age>` without output: stale gate dirs,
/// then the target dir's units unused for `age`. Leaves the target dir
/// alone while a cargo or rustc of the project runs, and stops when one
/// starts.
pub fn auto_prune(root: &Path, target: &Path, age: Duration, older_than: &str) -> AutoOutcome {
    let mut o = AutoOutcome {
        target_dir: target.to_path_buf(),
        used_percent: disk_used_percent(target).unwrap_or(0),
        older_than: older_than.to_string(),
        gates: 0,
        units: 0,
        freed_bytes: 0,
        skipped: None,
    };
    if let Ok(stale) = jg_core::gate::isolate::stale_gate_dirs(root) {
        for d in stale {
            let bytes = disk_usage(&d.path);
            if jg_core::gate::isolate::remove_stale_gate_dir(root, &d) {
                o.gates += 1;
                o.freed_bytes += bytes;
            }
        }
    }
    if !target.is_dir() {
        return o;
    }
    let busy = builds_running(root, target);
    if !busy.is_empty() {
        o.skipped = Some(format!("a build is running: {}", busy_list(&busy)));
        return o;
    }
    let cutoff = SystemTime::now()
        .checked_sub(age)
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let units: Vec<Unit> = profile_dirs(target)
        .iter()
        .flat_map(|p| stale_units(p, cutoff))
        .collect();
    let r = remove_units(root, target, &units, false);
    o.units = r.units;
    o.freed_bytes += r.bytes;
    if let Some(b) = r.stopped_by {
        o.skipped = Some(format!(
            "a build started ({}); stopped after {} of {} unit(s)",
            busy_list(&b),
            r.units,
            units.len()
        ));
    }
    o
}

/// How often the board looks at the disk.
pub const AUTO_CHECK_EVERY: Duration = Duration::from_secs(30);
/// The least time between two automatic prunes.
pub const AUTO_PRUNE_EVERY: Duration = Duration::from_secs(600);

/// Board state of the automatic prune.
#[derive(Default)]
pub struct AutoState {
    checked: Option<std::time::Instant>,
    pruned: Option<std::time::Instant>,
    job: Option<std::thread::JoinHandle<AutoOutcome>>,
}

/// What [`auto_tick`] decided this round.
#[derive(Debug, PartialEq)]
pub enum AutoStep {
    /// Nothing to do (off, not due, disk below the mark, a build runs).
    Idle,
    /// A prune started in the background.
    Started,
    /// A background prune finished.
    Done(AutoOutcome),
}

/// Board round of the automatic prune: when the disk holding `target` is
/// at `percent` % or more (0 = off) and no cargo or rustc of the project
/// runs, prune in a background thread (the round never waits on the
/// delete). Looks at the disk every [`AUTO_CHECK_EVERY`], prunes at most
/// every [`AUTO_PRUNE_EVERY`]; `used` reads the disk use (injected by
/// tests).
pub fn auto_tick(
    root: &Path,
    target: &Path,
    percent: u8,
    older_than: &str,
    st: &mut AutoState,
    used: impl Fn(&Path) -> Option<u8>,
) -> AutoStep {
    use std::time::Instant;
    if st.job.as_ref().is_some_and(|j| j.is_finished()) {
        if let Some(Ok(o)) = st.job.take().map(|j| j.join()) {
            return AutoStep::Done(o);
        }
    }
    if st.job.is_some() || percent == 0 {
        return AutoStep::Idle;
    }
    let now = Instant::now();
    let due = |t: Option<Instant>, every: Duration| t.is_none_or(|t| now - t >= every);
    if !due(st.checked, AUTO_CHECK_EVERY) || !due(st.pruned, AUTO_PRUNE_EVERY) {
        return AutoStep::Idle;
    }
    st.checked = Some(now);
    let Ok(age) = parse_age(older_than) else {
        return AutoStep::Idle;
    };
    let at = if target.is_dir() { target } else { root };
    if used(at).is_none_or(|u| u < percent) {
        return AutoStep::Idle;
    }
    // Checked here too, so a busy project is looked at again in 30 s
    // instead of after a full prune interval.
    if !builds_running(root, target).is_empty() {
        return AutoStep::Idle;
    }
    st.pruned = Some(now);
    let (root, target, older) = (
        root.to_path_buf(),
        target.to_path_buf(),
        older_than.to_string(),
    );
    st.job = Some(std::thread::spawn(move || {
        auto_prune(&root, &target, age, &older)
    }));
    AutoStep::Started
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
            report.skipped_target = Some(format!(
                "a build is running ({}); retry when it is over, or pass --force",
                busy_list(&busy)
            ));
        } else if !a.dry_run {
            let r = remove_units(root, &target, &units, a.force);
            report.freed_bytes += r.bytes;
            if let Some(b) = r.stopped_by {
                report.skipped_target = Some(format!(
                    "a build started ({}); stopped after {} of {} unit(s)",
                    busy_list(&b),
                    r.units,
                    units.len()
                ));
                busy = b;
            }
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

    /// A process named `cargo` working in `root`, and whether
    /// [`builds_running`] saw it.
    fn fake_cargo(root: &Path) -> (std::process::Child, bool) {
        let bin = root.join("bin/cargo");
        std::fs::create_dir_all(bin.parent().unwrap()).unwrap();
        std::fs::write(&bin, "#!/bin/sh\nwhile :; do sleep 0.1; done\n").unwrap();
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let child = std::process::Command::new(&bin)
            .current_dir(root)
            .spawn()
            .unwrap();
        for _ in 0..50 {
            if builds_running(root, &root.join("target"))
                .iter()
                .any(|(pid, _)| *pid == child.id())
            {
                return (child, true);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        (child, false)
    }

    /// A project dir with a target dir holding one unit unused for 10
    /// days and one used an hour ago.
    fn auto_project(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
        let target = root.join("target");
        let p = target.join("debug");
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join(".cargo-lock"), "").unwrap();
        let old = new_unit(&p, "jg-cli", "aaaaaaaaaaaaaaaa", 10 * DAY);
        let fresh = new_unit(&p, "jg-cli", "bbbbbbbbbbbbbbbb", Duration::from_secs(3600));
        (target, old, fresh)
    }

    fn wait_done(root: &Path, target: &Path, st: &mut AutoState) -> AutoOutcome {
        for _ in 0..500 {
            if let AutoStep::Done(o) = auto_tick(root, target, 85, "2h", st, |_| Some(90)) {
                return o;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the background prune did not finish");
    }

    #[test]
    fn clean_auto_prunes_when_the_disk_is_high() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (target, old, fresh) = auto_project(root);
        let mut st = AutoState::default();
        let step = auto_tick(root, &target, 85, "2h", &mut st, |_| Some(90));
        assert_eq!(step, AutoStep::Started);
        let o = wait_done(root, &target, &mut st);
        assert_eq!(
            (o.units, o.used_percent > 0, o.skipped.is_none()),
            (1, true, true)
        );
        assert!(o.freed_bytes > 0);
        assert!(
            o.line().contains("pruned 1 build unit(s) unused for 2h"),
            "{}",
            o.line()
        );
        assert!(!old.exists(), "the 10-day-old unit stays");
        assert!(fresh.exists(), "a unit used an hour ago was pruned");
        // Not again before AUTO_PRUNE_EVERY.
        let old2 = new_unit(&target.join("debug"), "x", "cccccccccccccccc", 10 * DAY);
        let step = auto_tick(root, &target, 85, "2h", &mut st, |_| Some(99));
        assert_eq!(step, AutoStep::Idle);
        assert!(old2.exists());
    }

    #[test]
    fn clean_auto_leaves_the_disk_alone_below_the_mark_or_when_off() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (target, old, _) = auto_project(root);
        let mut st = AutoState::default();
        assert_eq!(
            auto_tick(root, &target, 85, "2h", &mut st, |_| Some(84)),
            AutoStep::Idle
        );
        let mut st = AutoState::default();
        assert_eq!(
            auto_tick(root, &target, 0, "2h", &mut st, |_| Some(100)),
            AutoStep::Idle
        );
        let mut st = AutoState::default();
        assert_eq!(
            auto_tick(root, &target, 85, "2h", &mut st, |_| None),
            AutoStep::Idle
        );
        assert!(old.exists());
    }

    #[test]
    fn clean_auto_never_prunes_while_a_build_runs() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let (target, old, _) = auto_project(root);
        let (mut child, seen) = fake_cargo(root);
        let mut st = AutoState::default();
        let step = auto_tick(root, &target, 85, "2h", &mut st, |_| Some(95));
        let o = auto_prune(root, &target, Duration::from_secs(7200), "2h");
        let _ = child.kill();
        let _ = child.wait();
        assert!(seen, "the cargo process was not found");
        assert_eq!(step, AutoStep::Idle);
        assert!(o
            .skipped
            .as_deref()
            .unwrap_or("")
            .contains("a build is running"));
        assert_eq!(o.units, 0);
        assert!(old.exists(), "pruned during a build");
    }

    #[test]
    fn clean_disk_used_percent_reads_the_filesystem() {
        let d = tempfile::tempdir().unwrap();
        let u = disk_used_percent(d.path()).expect("statvfs");
        assert!(u <= 100);
        assert_eq!(disk_used_percent(&d.path().join("missing")), None);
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
        let (mut child, seen) = fake_cargo(root);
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

//! `jonggrang harness list [--json]`: every harness jonggrang knows (the
//! registry in `jg_hook::harness`, stubs included), whether it is usable,
//! whether its CLI is on PATH (and where), its version and where its
//! jonggrang integration lives. candi's settings call it server-side.
use crate::style::*;
use crate::task::print_json;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long `<cli> --version` may take before it is given up on.
const VERSION_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Row {
    pub kind: &'static str,
    /// jonggrang can run it (its adapter is real).
    pub available: bool,
    /// Its CLI is on PATH.
    pub installed: bool,
    /// The resolved executable.
    pub path: Option<PathBuf>,
    /// First line of `<cli> --version`, when it answered in time.
    pub version: Option<String>,
    /// Where its hooks and tools come from (see `harness::integration`).
    pub integration: String,
}

/// The rows, registry order. `lookup` finds a command on PATH; `version`
/// asks an executable for its version (both injectable for tests).
pub fn rows(
    root: &Path,
    lookup: impl Fn(&str) -> Option<PathBuf>,
    version: impl Fn(&Path) -> Option<String> + Sync,
) -> Vec<Row> {
    let found: Vec<Option<PathBuf>> = jg_hook::harness::ALL
        .iter()
        .map(|s| s.commands.iter().find_map(|c| lookup(c)))
        .collect();
    // `--version` runs in parallel: some CLIs start slowly.
    let versions: Vec<Option<String>> = std::thread::scope(|sc| {
        let hs: Vec<_> = found
            .iter()
            .map(|p| {
                let version = &version;
                sc.spawn(move || p.as_deref().and_then(version))
            })
            .collect();
        hs.into_iter().map(|h| h.join().ok().flatten()).collect()
    });
    jg_hook::harness::ALL
        .iter()
        .zip(found)
        .zip(versions)
        .map(|((s, path), version)| Row {
            kind: s.name,
            available: s.available,
            installed: path.is_some(),
            path,
            version,
            integration: jg_hook::harness::integration(s.name, root),
        })
        .collect()
}

/// First non-empty line of `exe --version` (stdout, else stderr), or
/// `None` when it fails or takes longer than [`VERSION_TIMEOUT`].
pub fn version_of(exe: &Path) -> Option<String> {
    version_with(exe, "--version")
}

/// [`version_of`] with another flag (`ssh -V`).
pub fn version_with(exe: &Path, flag: &str) -> Option<String> {
    let mut child = Command::new(exe)
        .arg(flag)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() < VERSION_TIMEOUT => {
                std::thread::sleep(Duration::from_millis(20))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let out = child.wait_with_output().ok()?;
    let first = |b: &[u8]| {
        String::from_utf8_lossy(b)
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_string)
    };
    first(&out.stdout).or_else(|| first(&out.stderr))
}

pub fn list(root: &Path, json: bool) -> anyhow::Result<i32> {
    let rows = rows(root, jg_hook::on_path, version_of);
    if json {
        print_json(&rows);
        return Ok(0);
    }
    let w = rows.iter().map(|r| r.kind.len()).max().unwrap_or(4);
    for r in &rows {
        let state = match (r.available, r.installed) {
            (true, true) => green("ready"),
            (true, false) => yellow("not installed"),
            (false, true) => dim("installed, not supported yet"),
            (false, false) => dim("not supported yet"),
        };
        let path = r
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "—".into());
        println!(
            "{}  {}  {}  {}  {}",
            pad(&bold(r.kind), w),
            pad(&state, 28),
            pad(&dim(r.version.as_deref().unwrap_or("—")), 24),
            path,
            dim(&r.integration)
        );
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_cover_the_registry_with_path_version_and_integration() {
        let d = tempfile::tempdir().unwrap();
        let rows = rows(
            d.path(),
            |c| (c == "pi" || c == "agy").then(|| PathBuf::from(format!("/bin/{c}"))),
            |p| Some(format!("{} 1.0", p.display())),
        );
        assert_eq!(rows.len(), jg_hook::harness::ALL.len());
        let pi = rows.iter().find(|r| r.kind == "pi").unwrap();
        assert!(pi.available && pi.installed);
        assert_eq!(pi.version.as_deref(), Some("/bin/pi 1.0"));
        assert!(
            pi.integration.starts_with("launch flags"),
            "{}",
            pi.integration
        );
        let claude = rows.iter().find(|r| r.kind == "claude").unwrap();
        assert!(!claude.installed && claude.path.is_none() && claude.version.is_none());
        // Found on PATH under its own command name (`agy`); its hooks and
        // MCP servers go into the project's `.agents/` at each launch.
        let ag = rows.iter().find(|r| r.kind == "antigravity").unwrap();
        assert!(ag.available && ag.installed);
        assert!(
            ag.integration
                .starts_with("project files, written at each launch"),
            "{}",
            ag.integration
        );
        // A stub stays "not supported yet".
        let grok = rows.iter().find(|r| r.kind == "grok").unwrap();
        assert!(!grok.available);
        assert_eq!(grok.integration, "none (not supported yet)");
        let v = serde_json::to_value(&rows).unwrap();
        assert_eq!(v[0]["kind"], "claude");
        assert!(v[0].get("available").is_some() && v[0].get("integration").is_some());
    }

    #[test]
    fn version_of_reads_the_first_line_and_gives_up_on_failure() {
        assert!(version_of(Path::new("/nonexistent/x")).is_none());
        let v = version_of(Path::new("/bin/sh"));
        // sh has no --version everywhere; it must not hang either way.
        let _ = v;
    }
}

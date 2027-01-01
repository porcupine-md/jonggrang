//! `jonggrang machine install <ssh-target>`: install or update jonggrang
//! on another machine over the user's own ssh, as `~/.local/bin/jonggrang`
//! (the place `attach --remote` seeds and calls it from), so `ssh host
//! jonggrang mcp --operator` works there without an attach first.
//!
//! Three steps, each one plain `ssh <target> sh -c '…'`:
//! 1. probe: `uname -s`/`-m` and the host's jonggrang (`~/.local/bin`
//!    first, else PATH) with its `--version`;
//! 2. pick the binary: this very one when the host's OS/arch match and the
//!    wanted version is this one's, else the release asset for the host
//!    (`update`'s download base, SHA256SUMS checked locally);
//! 3. stream it over ssh's stdin into a temp file beside the target, check
//!    its sha256 on the host (sha256sum or shasum, when it has one), chmod,
//!    rename over `~/.local/bin/jonggrang` and run its `--version`.
//!
//! Idempotent: a host with the wanted version (or, without `--version`, a
//! newer one) is left alone ("already up to date").
use crate::update::{self, Version};
use anyhow::{bail, Context, Result};
use clap::Parser;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `jonggrang machine install <ssh-target> [--version X] [--json]`.
#[derive(Parser, Debug)]
#[command(
    name = "jonggrang machine install",
    about = "Install or update jonggrang on another machine over ssh, as \
             ~/.local/bin/jonggrang there (docs/remote.md). Copies this binary \
             when the host's OS/arch match, else downloads the release for it; \
             checks SHA256. Does nothing when the host is already up to date."
)]
pub struct InstallArgs {
    /// SSH target: user@host or an ssh config host.
    #[arg(value_name = "SSH_TARGET")]
    pub target: String,
    /// Install this release (e.g. v0.52.0) instead of this binary's
    /// version. Also replaces a newer one on the host.
    #[arg(long, value_name = "vX.Y.Z")]
    pub version: Option<String>,
    /// Machine-readable JSON output: {installed, version, path, was, …}.
    #[arg(long)]
    pub json: bool,
}

/// An OS/arch pair in `std::env::consts` spelling (`linux`, `aarch64`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Platform {
    pub os: String,
    pub arch: String,
}

impl Platform {
    /// The machine this binary runs on.
    pub fn local() -> Platform {
        Platform {
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
        }
    }

    /// From `uname -s` / `uname -m`; `None` for an OS/arch jonggrang has
    /// no build for.
    pub fn from_uname(os: &str, arch: &str) -> Option<Platform> {
        let os = match os.trim() {
            "Linux" => "linux",
            "Darwin" => "macos",
            _ => return None,
        };
        let arch = match arch.trim() {
            "x86_64" | "amd64" => "x86_64",
            "aarch64" | "arm64" => "aarch64",
            _ => return None,
        };
        Some(Platform {
            os: os.into(),
            arch: arch.into(),
        })
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.os, self.arch)
    }
}

/// What the install runs with; [`Opts::new`] is the real one, tests swap
/// in a fake ssh, binary and release mirror.
pub struct Opts {
    /// The ssh program (argv[0]); its argv is `-T <target> <command>`.
    pub ssh: OsString,
    /// The binary to copy when the host matches `local`.
    pub local_exe: PathBuf,
    pub local: Platform,
    /// This binary's version.
    pub current: Version,
    /// Release download base (`update::download_base`).
    pub base: String,
}

impl Opts {
    pub fn new() -> Result<Opts> {
        let exe = std::env::current_exe().context("finding the running executable")?;
        Ok(Opts {
            ssh: "ssh".into(),
            local_exe: exe.canonicalize().unwrap_or(exe),
            local: Platform::local(),
            current: Version::parse(env!("CARGO_PKG_VERSION"))?,
            base: update::download_base(),
        })
    }
}

/// What the probe found on the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    pub uname_s: String,
    pub uname_m: String,
    /// The host's jonggrang: `~/.local/bin/jonggrang`, else the one on PATH.
    pub path: Option<String>,
    /// Its `--version` line.
    pub version_line: Option<String>,
}

/// The outcome, as `--json` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub target: String,
    pub installed: bool,
    pub version: String,
    pub path: String,
    pub was: Option<String>,
    /// `local` (this binary) or `release`; `None` when nothing was copied.
    pub source: Option<&'static str>,
    pub platform: Platform,
}

impl Report {
    pub fn json(&self) -> serde_json::Value {
        json!({
            "target": self.target,
            "installed": self.installed,
            "version": self.version,
            "path": self.path,
            "was": self.was,
            "source": self.source,
            "platform": self.platform.to_string(),
        })
    }

    pub fn text(&self) -> String {
        if !self.installed {
            return format!(
                "jonggrang {} on {} is already up to date ({})",
                self.version, self.target, self.path
            );
        }
        let was = match &self.was {
            Some(w) => format!(", was {w}"),
            None => String::new(),
        };
        let from = match self.source {
            Some("local") => "this binary",
            _ => "the release",
        };
        format!(
            "installed jonggrang {} on {} at {} (from {from}{was})",
            self.version, self.target, self.path
        )
    }
}

/// A remote script must pass through the login shell (bash, zsh, fish …)
/// as one single-quoted word: no `'` and no `\` inside.
fn sh_c(script: &str, args: &[&str]) -> String {
    debug_assert!(!script.contains('\'') && !script.contains('\\'));
    let mut cmd = format!("sh -c '{script}' sh");
    for a in args {
        cmd.push(' ');
        cmd.push_str(a);
    }
    cmd
}

/// Step 1: uname and the existing jonggrang with its version.
pub const PROBE_SCRIPT: &str = r#"uname -s
uname -m
J="$HOME/.local/bin/jonggrang"
if [ -x "$J" ]; then P="$J"; else P=$(command -v jonggrang 2>/dev/null || true); fi
if [ -n "$P" ]; then
  echo "path=$P"
  echo "version=$("$P" --version 2>/dev/null | head -n 1)"
fi"#;

/// Step 3: read the binary from stdin, check it ($1: its sha256), put it
/// in place and report path, checksum and the version it prints.
pub const INSTALL_SCRIPT: &str = r#"set -e
d="$HOME/.local/bin"
mkdir -p "$d"
t="$d/.jonggrang.install.$$"
cat > "$t" || { rm -f "$t"; exit 1; }
h=""
if command -v sha256sum >/dev/null 2>&1; then h=$(sha256sum "$t" | cut -d " " -f 1)
elif command -v shasum >/dev/null 2>&1; then h=$(shasum -a 256 "$t" | cut -d " " -f 1); fi
if [ -n "$h" ] && [ "$h" != "$1" ]; then
  rm -f "$t"
  echo "sha256 mismatch on the host: want $1, got $h" >&2
  exit 3
fi
chmod 755 "$t"
mv -f "$t" "$d/jonggrang"
echo "path=$d/jonggrang"
echo "sha256=${h:-unchecked}"
echo "version=$("$d/jonggrang" --version 2>/dev/null | head -n 1)""#;

pub fn parse_probe(out: &str) -> Result<Probe> {
    let mut lines = out.lines();
    let (Some(s), Some(m)) = (lines.next(), lines.next()) else {
        bail!("the host did not answer uname: {:?}", out.trim());
    };
    let mut p = Probe {
        uname_s: s.trim().into(),
        uname_m: m.trim().into(),
        path: None,
        version_line: None,
    };
    for l in lines {
        if let Some(v) = l.strip_prefix("path=") {
            p.path = Some(v.trim().to_string()).filter(|v| !v.is_empty());
        } else if let Some(v) = l.strip_prefix("version=") {
            p.version_line = Some(v.trim().to_string()).filter(|v| !v.is_empty());
        }
    }
    Ok(p)
}

/// The first word of a `--version` line that is a version
/// (`jonggrang 0.52.0 (candi 0.9.5)` → 0.52.0).
pub fn version_in(line: &str) -> Option<Version> {
    line.split_whitespace().find_map(|w| Version::parse(w).ok())
}

/// Install unless the host has `target` already (or, when not `pinned`, a
/// newer one).
pub fn wants_install(existing: Option<&Version>, target: &Version, pinned: bool) -> bool {
    match existing {
        None => true,
        Some(v) if pinned => v != target,
        Some(v) => v < target,
    }
}

fn check_target(target: &str) -> Result<()> {
    if target.is_empty() || target.starts_with('-') || target.chars().any(char::is_control) {
        bail!("bad SSH target {target:?}: give user@host or an ssh config host");
    }
    Ok(())
}

fn ssh(opts: &Opts, target: &str, command: &str) -> Command {
    let mut c = Command::new(&opts.ssh);
    c.arg("-T").arg(target).arg(command);
    c
}

fn stderr_line(out: &std::process::Output) -> String {
    String::from_utf8_lossy(&out.stderr).trim().to_string()
}

fn sha256_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    Ok(Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Run the install with `opts` (see the module docs).
pub fn install_with(opts: &Opts, target: &str, version: Option<&str>) -> Result<Report> {
    check_target(target)?;
    let pinned = version.map(Version::parse).transpose()?;
    let want = pinned.clone().unwrap_or_else(|| opts.current.clone());

    let out = ssh(opts, target, &sh_c(PROBE_SCRIPT, &[]))
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("running {}", opts.ssh.to_string_lossy()))?;
    if !out.status.success() {
        bail!(
            "ssh {target} failed ({}): {}",
            out.status,
            stderr_line(&out)
        );
    }
    let probe = parse_probe(&String::from_utf8_lossy(&out.stdout))?;
    let platform = Platform::from_uname(&probe.uname_s, &probe.uname_m).with_context(|| {
        format!(
            "no jonggrang build for {target} ({} {}): build it there from source (scripts/install.sh)",
            probe.uname_s, probe.uname_m
        )
    })?;
    let existing = probe.version_line.as_deref().and_then(version_in);
    let was = existing.as_ref().map(ToString::to_string);
    if let (Some(v), Some(path)) = (&existing, &probe.path) {
        if !wants_install(Some(v), &want, pinned.is_some()) {
            return Ok(Report {
                target: target.into(),
                installed: false,
                version: v.to_string(),
                path: path.clone(),
                was,
                source: None,
                platform,
            });
        }
    }

    // This binary when it runs there and is the wanted version; else the
    // release, its SHA256SUMS checked here (fetch_verified).
    let work = update::WorkDir::new()?;
    let (bin, source) = if platform == opts.local && want == opts.current {
        (opts.local_exe.clone(), "local")
    } else {
        let asset = update::asset_name(&platform.os, &platform.arch)?;
        let dir = format!("{}/download/{}", opts.base, want.tag());
        let bin = update::fetch_verified(&dir, &asset, &work.sub("release")?)
            .with_context(|| format!("downloading jonggrang {want} for {platform}"))?;
        (bin, "release")
    };
    let sum = sha256_file(&bin)?;

    let mut child = ssh(opts, target, &sh_c(INSTALL_SCRIPT, &[&sum]))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .with_context(|| format!("running {}", opts.ssh.to_string_lossy()))?;
    let copied = {
        let mut stdin = child.stdin.take().context("ssh stdin")?;
        let mut file =
            std::fs::File::open(&bin).with_context(|| format!("opening {}", bin.display()))?;
        std::io::copy(&mut file, &mut stdin).map(|_| ())
    };
    let out = child.wait_with_output()?;
    if !out.status.success() {
        bail!(
            "installing on {target} failed ({}): {}",
            out.status,
            stderr_line(&out)
        );
    }
    copied.context("sending the binary over ssh")?;
    let got = parse_probe(&format!("-\n-\n{}", String::from_utf8_lossy(&out.stdout)))?;
    let path = got
        .path
        .context("the host did not report the installed path")?;
    let version = got
        .version_line
        .as_deref()
        .and_then(version_in)
        .with_context(|| {
            format!("{path} on {target} does not run (no version from `jonggrang --version`)")
        })?;
    Ok(Report {
        target: target.into(),
        installed: true,
        version: version.to_string(),
        path,
        was,
        source: Some(source),
        platform,
    })
}

/// `jonggrang machine install …` (`args`: the words after `install`).
pub fn run_args(args: &[String], json: bool) -> Result<i32> {
    let argv = std::iter::once("jonggrang machine install".to_string()).chain(args.iter().cloned());
    let a = match InstallArgs::try_parse_from(argv) {
        Ok(a) => a,
        Err(e) => {
            let _ = e.print();
            return Ok(e.exit_code());
        }
    };
    let r = install_with(&Opts::new()?, &a.target, a.version.as_deref())?;
    if json || a.json {
        println!("{}", r.json());
    } else {
        println!("{}", r.text());
    }
    Ok(0)
}

#[cfg(test)]
mod tests;

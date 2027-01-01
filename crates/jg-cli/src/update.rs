//! `jonggrang update`: replace this binary with a GitHub release.
//!
//! Release contract (shared with install.sh and the release workflow):
//! `<base>/latest/download/<asset>` and `<base>/download/vX.Y.Z/<asset>`,
//! base `https://github.com/porcupine-md/jonggrang/releases` (overridden by
//! `JONGGRANG_DOWNLOAD_BASE`); assets `jonggrang-<os>-<arch>.tar.gz`, each
//! holding one `jonggrang` at its root, plus `SHA256SUMS` over them.
//!
//! Channels: `stable` (the default) takes the latest release. `beta` takes
//! the newest release in the GitHub release list, prereleases included
//! (`JONGGRANG_RELEASES_URL` replaces that list's URL). `--channel` is saved
//! in `$XDG_CONFIG_HOME/jonggrang/update-channel` for later runs.
//!
//! The stable latest version comes from the GitHub API (default base), the
//! `/latest` redirect (an http mirror), or else from the downloaded latest
//! binary's own `--version` (a `file://` mirror). Downloads go through
//! `curl` (no HTTP client in the dependency tree); the checksum is checked
//! with sha2 and fails closed; the new file is written next to the resolved
//! executable and renamed over it, so a running copy keeps going.
use anyhow::{bail, Context, Result};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::fmt;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_BASE: &str = "https://github.com/porcupine-md/jonggrang/releases";
const API_LATEST: &str = "https://api.github.com/repos/porcupine-md/jonggrang/releases/latest";
const API_RELEASES: &str =
    "https://api.github.com/repos/porcupine-md/jonggrang/releases?per_page=50";
const INSTALLER: &str = "https://jonggrang.dev/install.sh";
/// What a Homebrew install runs instead of `jonggrang update`.
pub const BREW_UPGRADE: &str = "brew upgrade jonggrang";
/// `--check` exit code when a newer release exists.
pub const EXIT_UPDATE_AVAILABLE: i32 = 10;

#[derive(clap::Args, Debug, Default, Clone)]
pub struct UpdateArgs {
    /// Only report whether an update exists: exit 0 when up to date, 10
    /// when one is available.
    #[arg(long)]
    pub check: bool,
    /// Install this release (e.g. v0.30.0) instead of the latest. An older
    /// one rolls back: it asks first unless --yes.
    #[arg(long, value_name = "vX.Y.Z")]
    pub version: Option<String>,
    /// Release channel: stable (default) or beta (prereleases too). Saved
    /// in your user config, so later runs keep using it.
    #[arg(long, value_enum)]
    pub channel: Option<Channel>,
    /// Replace the binary without asking.
    #[arg(long, short = 'y')]
    pub yes: bool,
    /// Replace even a cargo build (a binary under a cargo target dir).
    #[arg(long)]
    pub force: bool,
}

/// Which releases `update` follows.
#[derive(clap::ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Channel {
    /// Full releases only.
    #[default]
    Stable,
    /// The newest release, prereleases included.
    Beta,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Channel::Stable => "stable",
            Channel::Beta => "beta",
        }
    }

    fn parse(s: &str) -> Option<Channel> {
        match s.trim() {
            "stable" => Some(Channel::Stable),
            "beta" => Some(Channel::Beta),
            _ => None,
        }
    }
}

/// The saved channel file: `$XDG_CONFIG_HOME/jonggrang/update-channel`,
/// else `~/.config/jonggrang/update-channel`.
pub fn channel_file() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang").join("update-channel"))
}

/// The saved channel, `stable` when none is saved or the file is unreadable.
pub fn saved_channel(file: Option<&Path>) -> Channel {
    file.and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|s| Channel::parse(&s))
        .unwrap_or_default()
}

fn save_channel(file: &Path, c: Channel) -> Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).with_context(|| format!("creating {}", d.display()))?;
    }
    std::fs::write(file, format!("{}\n", c.as_str()))
        .with_context(|| format!("writing {}", file.display()))
}

/// The newest non-draft release tag in a GitHub release list (JSON array of
/// `{tag_name, draft, prerelease}`). Tags that are not versions are skipped.
pub fn newest_release(list: &[u8]) -> Result<Version> {
    let v: serde_json::Value = serde_json::from_slice(list).context("reading the release list")?;
    let arr = v
        .as_array()
        .context("the release list is not a JSON array")?;
    arr.iter()
        .filter(|r| !r["draft"].as_bool().unwrap_or(false))
        .filter_map(|r| r["tag_name"].as_str())
        .filter_map(|t| Version::parse(t).ok())
        .max()
        .context("the release list has no release")
}

/// The question `update` asks before replacing the binary.
pub fn confirm_question(exe: &Path, current: &Version, target: &Version) -> String {
    if target < current {
        format!("Downgrade {} from {current} to {target}?", exe.display())
    } else {
        format!("Replace {} ({current}) with {target}?", exe.display())
    }
}

/// A release version: `X.Y.Z[-pre]` (a leading `v` and `+build` ignored).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Option<String>,
}

impl Version {
    pub fn parse(s: &str) -> Result<Version> {
        let t = s.trim();
        let t = t.strip_prefix('v').unwrap_or(t);
        let t = t.split('+').next().unwrap_or(t);
        let (core, pre) = match t.split_once('-') {
            Some((c, p)) if !p.is_empty() => (c, Some(p.to_string())),
            Some(_) => bail!("not a version: {s:?}"),
            None => (t, None),
        };
        let nums: Vec<&str> = core.split('.').collect();
        if nums.len() != 3 {
            bail!("not a version (want X.Y.Z): {s:?}");
        }
        let n = |i: usize| -> Result<u64> {
            nums[i]
                .parse()
                .with_context(|| format!("not a version (want X.Y.Z): {s:?}"))
        };
        Ok(Version {
            major: n(0)?,
            minor: n(1)?,
            patch: n(2)?,
            pre,
        })
    }

    pub fn tag(&self) -> String {
        format!("v{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(p) = &self.pre {
            write!(f, "-{p}")?;
        }
        Ok(())
    }
}

impl Ord for Version {
    fn cmp(&self, o: &Self) -> Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(o.major, o.minor, o.patch))
            .then_with(|| match (&self.pre, &o.pre) {
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Greater,
                (Some(_), None) => Ordering::Less,
                (Some(a), Some(b)) => pre_cmp(a, b),
            })
    }
}

/// Semver prerelease order: dot-separated, numeric parts compared as numbers
/// and lower than text parts, a shorter list first when equal so far.
fn pre_cmp(a: &str, b: &str) -> Ordering {
    let mut x = a.split('.');
    let mut y = b.split('.');
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(p), Some(q)) => {
                let o = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    (Ok(_), Err(_)) => Ordering::Less,
                    (Err(_), Ok(_)) => Ordering::Greater,
                    (Err(_), Err(_)) => p.cmp(q),
                };
                if o != Ordering::Equal {
                    return o;
                }
            }
        }
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// The release asset for `os`/`arch` (`std::env::consts` spelling).
pub fn asset_name(os: &str, arch: &str) -> Result<String> {
    let target = match (os, arch) {
        ("linux", "x86_64") => "linux-x86_64",
        ("linux", "aarch64") => "linux-aarch64",
        ("macos", "x86_64") => "macos-x86_64",
        ("macos", "aarch64") => "macos-arm64",
        _ => bail!(
            "no jonggrang release build for {os}/{arch}: build from source (scripts/install.sh)"
        ),
    };
    Ok(format!("jonggrang-{target}.tar.gz"))
}

/// `sha256sum` output: `(lowercase hex, file name)` per line.
pub fn parse_sums(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|l| {
            let mut w = l.split_whitespace();
            let hex = w.next()?;
            let name = w.next()?.trim_start_matches('*');
            (hex.len() == 64 && hex.chars().all(|c| c.is_ascii_hexdigit()))
                .then(|| (hex.to_ascii_lowercase(), name.to_string()))
        })
        .collect()
}

/// Fails unless `file`'s sha256 is the one `sums` lists for `asset`.
pub fn verify(file: &Path, asset: &str, sums: &str) -> Result<()> {
    let Some((want, _)) = parse_sums(sums).into_iter().find(|(_, n)| n == asset) else {
        bail!("SHA256SUMS has no entry for {asset}: refusing to install");
    };
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let got = hex(&Sha256::digest(&bytes));
    if got != want {
        bail!("checksum mismatch for {asset} (want {want}, got {got}): refusing to install");
    }
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Where releases come from and what to replace.
pub struct Ctx {
    pub current: Version,
    pub base: String,
    /// `JONGGRANG_DOWNLOAD_BASE` is set: no GitHub API.
    pub mirror: bool,
    pub asset: String,
    pub exe: PathBuf,
    /// The GitHub release list the beta channel reads.
    pub releases_url: String,
    /// Where the channel is saved; `None`: not saved, `stable` assumed.
    pub channel_file: Option<PathBuf>,
}

impl Ctx {
    fn dir_url(&self, pinned: Option<&Version>) -> String {
        match pinned {
            Some(v) => format!("{}/download/{}", self.base, v.tag()),
            None => format!("{}/latest/download", self.base),
        }
    }
}

/// `JONGGRANG_DOWNLOAD_BASE` when set (a mirror), else `None`.
fn mirror_base() -> Option<String> {
    std::env::var("JONGGRANG_DOWNLOAD_BASE")
        .ok()
        .filter(|s| !s.trim().is_empty())
}

/// Where releases are downloaded from: `JONGGRANG_DOWNLOAD_BASE`, else
/// GitHub (no trailing `/`). `<base>/download/vX.Y.Z/<asset>` is a release.
pub(crate) fn download_base() -> String {
    mirror_base()
        .unwrap_or_else(|| DEFAULT_BASE.into())
        .trim_end_matches('/')
        .to_string()
}

pub fn run(args: UpdateArgs, json: bool) -> Result<i32> {
    let exe = std::env::current_exe().context("finding the running executable")?;
    let exe = exe.canonicalize().unwrap_or(exe);
    let ctx = Ctx {
        current: Version::parse(env!("CARGO_PKG_VERSION"))?,
        mirror: mirror_base().is_some(),
        base: download_base(),
        asset: asset_name(std::env::consts::OS, std::env::consts::ARCH)?,
        exe,
        releases_url: std::env::var("JONGGRANG_RELEASES_URL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| API_RELEASES.into()),
        channel_file: channel_file(),
    };
    run_with(&ctx, &args, json)
}

pub fn run_with(ctx: &Ctx, args: &UpdateArgs, json: bool) -> Result<i32> {
    if is_homebrew_install(&ctx.exe) {
        if json {
            println!(
                "{}",
                json!({"current": ctx.current.to_string(), "installed_by": "homebrew", "updated": false, "run": BREW_UPGRADE})
            );
        } else {
            println!(
                "jonggrang {} was installed by Homebrew ({}). Run `{BREW_UPGRADE}` to update it.",
                ctx.current,
                ctx.exe.display()
            );
        }
        return Ok(0);
    }
    let channel = match args.channel {
        Some(c) => {
            if !args.check {
                if let Some(f) = &ctx.channel_file {
                    save_channel(f, c)?;
                }
            }
            c
        }
        None => saved_channel(ctx.channel_file.as_deref()),
    };
    let work = WorkDir::new()?;
    let pinned = args.version.as_deref().map(Version::parse).transpose()?;
    let (target, mut fetched) = match (&pinned, channel) {
        (Some(v), _) => (v.clone(), None),
        (None, Channel::Beta) => (
            newest_release(&curl(&[
                "-fsSL",
                "-H",
                "Accept: application/vnd.github+json",
                &ctx.releases_url,
            ])?)?,
            None,
        ),
        (None, Channel::Stable) => latest(ctx, &work)?,
    };
    let ch = channel.as_str();
    let current = &ctx.current;
    let wanted = match &pinned {
        Some(v) => v != current,
        None => &target > current,
    };
    if args.check {
        if json {
            println!(
                "{}",
                json!({"current": current.to_string(), "latest": target.to_string(), "update_available": wanted, "channel": ch})
            );
        } else if wanted {
            println!("update available: jonggrang {current} → {target} (run `jonggrang update`)");
        } else {
            println!("jonggrang {current} is up to date (latest {ch} release: {target})");
        }
        return Ok(if wanted { EXIT_UPDATE_AVAILABLE } else { 0 });
    }
    if !wanted {
        if json {
            println!(
                "{}",
                json!({"current": current.to_string(), "updated": false, "channel": ch})
            );
        } else if pinned.is_some() {
            println!("jonggrang {current} is already installed");
        } else {
            println!("jonggrang {current} is up to date (latest {ch} release: {target})");
        }
        return Ok(0);
    }
    if !args.force && is_dev_build(&ctx.exe) {
        bail!(
            "{} is a cargo build (under a cargo target dir): refusing to replace it; \
             rebuild with cargo, or pass --force",
            ctx.exe.display()
        );
    }
    probe_writable(&ctx.exe)?;
    if !args.yes && !confirm(&confirm_question(&ctx.exe, current, &target))? {
        println!("not updated");
        return Ok(1);
    }
    let bin = match fetched.take() {
        Some(b) => b,
        // A pinned or beta release is fetched by its tag; stable by `latest`.
        None => fetch_verified(
            &ctx.dir_url((pinned.is_some() || channel == Channel::Beta).then_some(&target)),
            &ctx.asset,
            &work.sub("release")?,
        )?,
    };
    let got = binary_version(&bin)?;
    if pinned.is_none() && &got <= current {
        bail!("the downloaded release reports {got}, not newer than {current}: not replacing");
    }
    replace_exe(&bin, &ctx.exe)?;
    if json {
        println!(
            "{}",
            json!({"from": current.to_string(), "to": got.to_string(), "path": ctx.exe, "updated": true, "channel": ch})
        );
    } else {
        println!(
            "updated jonggrang {current} → {got} ({})",
            ctx.exe.display()
        );
        println!(
            "Running agents restart onto the new binary when idle (the board does it; a busy one \
             waits for its task to leave its hands, the lead is told how to reconnect). \
             A running session upgrades in place on the next `jonggrang up` / attach."
        );
    }
    Ok(0)
}

/// The latest release version, and the verified binary when finding it
/// meant downloading it.
fn latest(ctx: &Ctx, work: &WorkDir) -> Result<(Version, Option<PathBuf>)> {
    if !ctx.mirror {
        if let Ok(v) = api_latest() {
            return Ok((v, None));
        }
    }
    if ctx.base.starts_with("http://") || ctx.base.starts_with("https://") {
        if let Ok(v) = redirect_latest(&ctx.base) {
            return Ok((v, None));
        }
    }
    let bin = fetch_verified(&ctx.dir_url(None), &ctx.asset, &work.sub("latest")?)
        .context("finding the latest release")?;
    Ok((binary_version(&bin)?, Some(bin)))
}

fn api_latest() -> Result<Version> {
    let out = curl(&[
        "-fsSL",
        "-H",
        "Accept: application/vnd.github+json",
        API_LATEST,
    ])?;
    let v: serde_json::Value = serde_json::from_slice(&out)?;
    let tag = v["tag_name"]
        .as_str()
        .context("no tag_name in the GitHub reply")?;
    Version::parse(tag)
}

fn redirect_latest(base: &str) -> Result<Version> {
    let url = format!("{base}/latest");
    let out = curl(&["-fsSLI", "-o", "/dev/null", "-w", "%{url_effective}", &url])?;
    let effective = String::from_utf8_lossy(&out);
    let Some((_, tag)) = effective.trim().rsplit_once("/tag/") else {
        bail!("{url} did not redirect to a release tag");
    };
    Version::parse(tag)
}

fn curl(args: &[&str]) -> Result<Vec<u8>> {
    let out = Command::new("curl")
        .args(["--retry", "2", "--connect-timeout", "20"])
        .args(args)
        .output()
        .context("running curl (needed by `jonggrang update`)")?;
    if !out.status.success() {
        bail!(
            "curl {} failed: {}",
            args.last().unwrap_or(&""),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

/// Download `<dir>/<asset>` and `<dir>/SHA256SUMS` into `into`, verify,
/// extract; returns the extracted `jonggrang`.
pub(crate) fn fetch_verified(dir: &str, asset: &str, into: &Path) -> Result<PathBuf> {
    let tarball = into.join(asset);
    let sums = into.join("SHA256SUMS");
    for (name, dest) in [(asset, &tarball), ("SHA256SUMS", &sums)] {
        let url = format!("{dir}/{name}");
        curl(&["-fsSL", "-o", &dest.to_string_lossy(), &url])
            .with_context(|| format!("downloading {url}"))?;
    }
    verify(&tarball, asset, &std::fs::read_to_string(&sums)?)?;
    let x = into.join("x");
    std::fs::create_dir_all(&x)?;
    let st = Command::new("tar")
        .arg("-xzf")
        .arg(&tarball)
        .arg("-C")
        .arg(&x)
        .arg("jonggrang")
        .status()
        .context("running tar")?;
    let bin = x.join("jonggrang");
    if !st.success() || !bin.is_file() {
        bail!("{asset} does not hold a `jonggrang` file at its root");
    }
    Ok(bin)
}

/// The version a binary reports with `--version`.
fn binary_version(bin: &Path) -> Result<Version> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(bin, std::fs::Permissions::from_mode(0o755))?;
    let out = Command::new(bin)
        .arg("--version")
        .output()
        .with_context(|| format!("running the downloaded {}", bin.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.split_whitespace()
        .find_map(|w| Version::parse(w).ok())
        .with_context(|| {
            format!(
                "the downloaded binary reports no version ({:?})",
                text.trim()
            )
        })
}

/// Inside a Homebrew Cellar: a `Cellar/jonggrang/` pair of path components,
/// under any prefix (`/opt/homebrew`, `/usr/local`,
/// `/home/linuxbrew/.linuxbrew`, a custom one). `exe` must be canonical:
/// the `bin/jonggrang` symlink brew puts on PATH points into the Cellar.
pub fn is_homebrew_install(exe: &Path) -> bool {
    let parts: Vec<_> = exe.components().map(|c| c.as_os_str()).collect();
    parts
        .windows(2)
        .any(|w| w[0] == "Cellar" && w[1] == "jonggrang")
}

/// Under a cargo target dir (an ancestor `target/` holding CACHEDIR.TAG).
pub fn is_dev_build(exe: &Path) -> bool {
    exe.ancestors()
        .any(|a| a.file_name().is_some_and(|n| n == "target") && a.join("CACHEDIR.TAG").is_file())
}

fn not_writable(exe: &Path) -> anyhow::Error {
    let dir = exe.parent().unwrap_or(Path::new("/"));
    anyhow::anyhow!(
        "cannot replace {}: {} is not writable by you (jonggrang never uses sudo). \
         Reinstall into a directory you own instead:\n  \
         curl -fsSL {INSTALLER} | JONGGRANG_INSTALL_DIR=\"$HOME/.local/bin\" sh",
        exe.display(),
        dir.display()
    )
}

fn temp_beside(exe: &Path, what: &str) -> PathBuf {
    let name = exe
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    exe.with_file_name(format!(".{name}.{what}-{}", std::process::id()))
}

fn probe_writable(exe: &Path) -> Result<()> {
    let probe = temp_beside(exe, "probe");
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Err(not_writable(exe)),
        Err(e) => Err(e).with_context(|| format!("writing next to {}", exe.display())),
    }
}

/// Copy `new` next to `exe`, chmod 0755, rename over `exe`.
pub fn replace_exe(new: &Path, exe: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let tmp = temp_beside(exe, "update");
    let res = (|| -> Result<()> {
        std::fs::copy(new, &tmp).map_err(|e| match e.kind() {
            std::io::ErrorKind::PermissionDenied => not_writable(exe),
            _ => anyhow::Error::new(e).context(format!("writing {}", tmp.display())),
        })?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))?;
        std::fs::rename(&tmp, exe).with_context(|| format!("replacing {}", exe.display()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        bail!("{question} Not asking: stdin is not a terminal; pass --yes to replace it");
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim(), "y" | "Y" | "yes" | "Yes"))
}

/// A temp dir removed on drop.
pub(crate) struct WorkDir(PathBuf);

impl WorkDir {
    pub(crate) fn new() -> Result<WorkDir> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let p =
            std::env::temp_dir().join(format!("jonggrang-update-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&p).with_context(|| format!("creating {}", p.display()))?;
        Ok(WorkDir(p))
    }

    pub(crate) fn sub(&self, name: &str) -> Result<PathBuf> {
        let p = self.0.join(name);
        std::fs::create_dir_all(&p)?;
        Ok(p)
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;

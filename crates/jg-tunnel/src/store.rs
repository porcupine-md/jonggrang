//! The tunnel's files under `<config>/jonggrang/tunnel/` (dir `0700`, every
//! file `0600`): the host and device keys, the devices allowlist, the saved
//! hosts (machines), the event log and the daemon's control socket.
//! Transport-agnostic. Agents may not read this dir (jg-hook's credential
//! store guard).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};

use crate::mode::Mode;

/// The tunnel dir and the files in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TunnelDir {
    pub path: PathBuf,
}

impl TunnelDir {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        TunnelDir { path: path.into() }
    }

    /// `$XDG_CONFIG_HOME/jonggrang/tunnel`, else `$HOME/.config/jonggrang/tunnel`.
    pub fn default_dir() -> Result<Self> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".config"))
            })
            .ok_or_else(|| {
                anyhow!("neither $XDG_CONFIG_HOME nor $HOME is set: no place for the tunnel keys")
            })?;
        Ok(TunnelDir::new(base.join("jonggrang").join("tunnel")))
    }

    /// Creates the dir if needed and makes it `0700`.
    pub fn ensure(&self) -> Result<()> {
        std::fs::create_dir_all(&self.path)
            .with_context(|| format!("creating {}", self.path.display()))?;
        set_mode(&self.path, 0o700)
    }

    /// The daemon's secret key.
    pub fn host_key(&self) -> PathBuf {
        self.path.join("host.key")
    }
    /// This machine's key as a client device.
    pub fn device_key(&self) -> PathBuf {
        self.path.join("device.key")
    }
    /// The allowlist of paired devices (host side).
    pub fn devices(&self) -> PathBuf {
        self.path.join("devices.json")
    }
    /// Hosts this machine joined (client side).
    pub fn machines(&self) -> PathBuf {
        self.path.join("machines.json")
    }
    /// The event log: one JSON object per line.
    pub fn log(&self) -> PathBuf {
        self.path.join("tunnel.log")
    }
    /// The UDP ports the daemon bound last ([`Ports`]), bound again on
    /// restart so clients with only a direct address still find it.
    pub fn ports(&self) -> PathBuf {
        self.path.join("ports.json")
    }
    /// The daemon's control socket.
    pub fn ctl_socket(&self) -> PathBuf {
        self.path.join("ctl.sock")
    }
}

/// The daemon's UDP ports (`ports.json`): `0` means none saved (random).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ports {
    #[serde(default)]
    pub v4: u16,
    #[serde(default)]
    pub v6: u16,
}

impl Ports {
    /// Missing or unreadable file: none saved (a bad file must not keep
    /// the daemon from starting).
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_atomic(path, &serde_json::to_vec(self)?)
    }

    pub fn is_zero(&self) -> bool {
        self.v4 == 0 && self.v6 == 0
    }

    /// The ports of bound sockets (the first of each family).
    pub fn of(addrs: &[std::net::SocketAddr]) -> Self {
        let first = |v4: bool| {
            addrs
                .iter()
                .find(|a| a.is_ipv4() == v4)
                .map_or(0, |a| a.port())
        };
        Ports {
            v4: first(true),
            v6: first(false),
        }
    }
}

/// Seconds since the epoch.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `30d`, `12h`, `90m`, `45s` or `2w` as seconds; `never` (or empty) is `None`.
pub fn parse_duration(text: &str) -> Result<Option<u64>> {
    let t = text.trim();
    if t.is_empty() || t == "never" {
        return Ok(None);
    }
    let (num, unit) = t.split_at(t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len()));
    let n: u64 = num
        .parse()
        .map_err(|_| anyhow!("bad duration {t:?} (e.g. 30d, 12h, 90m, never)"))?;
    let mult = match unit {
        "s" => 1,
        "m" => 60,
        "h" | "" => 3600,
        "d" => 86_400,
        "w" => 7 * 86_400,
        _ => bail!("bad duration unit in {t:?} (s, m, h, d or w)"),
    };
    if n == 0 {
        bail!("duration {t:?} is zero");
    }
    Ok(Some(n.saturating_mul(mult)))
}

/// One paired device on the host's allowlist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    /// Its endpoint id (the ed25519 public key).
    pub id: String,
    /// The name it gave when pairing.
    pub name: String,
    pub mode: Mode,
    /// When it was paired (unix seconds).
    pub added: u64,
    /// When it stops being accepted (unix seconds); `None`: never.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
}

impl Device {
    pub fn expired(&self, now: u64) -> bool {
        self.expires.is_some_and(|e| e <= now)
    }
}

/// The allowlist, `devices.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Devices {
    #[serde(default)]
    pub devices: Vec<Device>,
}

impl Devices {
    /// Missing file: empty.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("reading the devices allowlist {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Devices::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// A device by its exact id.
    pub fn get(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    /// A device by id, unique id prefix (6+ characters) or name.
    pub fn find(&self, query: &str) -> Result<&Device> {
        let q = query.trim();
        if let Some(d) = self.get(q) {
            return Ok(d);
        }
        let hits: Vec<&Device> = self
            .devices
            .iter()
            .filter(|d| d.name == q || (q.len() >= 6 && d.id.starts_with(q)))
            .collect();
        match hits.as_slice() {
            [d] => Ok(d),
            [] => bail!("no paired device {q:?} (see `jonggrang tunnel devices`)"),
            _ => bail!("{q:?} matches {} devices; give more of its id", hits.len()),
        }
    }

    /// Adds `d`, replacing a device with the same id.
    pub fn upsert(&mut self, d: Device) {
        self.devices.retain(|x| x.id != d.id);
        self.devices.push(d);
    }

    pub fn remove(&mut self, id: &str) -> Option<Device> {
        let i = self.devices.iter().position(|d| d.id == id)?;
        Some(self.devices.remove(i))
    }
}

/// A host this machine joined (client side).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// Its label here (`--name`, else the start of its id).
    pub name: String,
    /// The host's endpoint id.
    pub id: String,
    /// The ticket it was joined with (how to dial it).
    pub ticket: String,
    /// The mode the host granted.
    pub mode: Mode,
    pub added: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// How it is reached: `iroh`, or `lite` (paired over the lite
    /// transport, e.g. by the SDK; `ticket` then holds its lite address).
    /// ssh machines live in `jonggrang machine`'s own store.
    #[serde(default = "iroh_transport")]
    pub transport: String,
    /// Lite addresses of the same host (`HOST:PORT` or
    /// `ws://HOST:PORT/jonggrang-lite/1`), tried when iroh is unreachable
    /// or for a client without iroh. Empty (and left out of the file) when
    /// the host offered none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
}

fn iroh_transport() -> String {
    "iroh".into()
}

impl Machine {
    /// True when it is reached only over the lite transport.
    pub fn is_lite(&self) -> bool {
        self.transport == "lite"
    }

    /// Every lite address to try, in order: a `lite` machine's own address
    /// first, then [`Machine::lite`].
    pub fn lite_addrs(&self) -> Vec<String> {
        let mut v = Vec::new();
        if self.is_lite() {
            v.push(self.ticket.clone());
        }
        for a in &self.lite {
            if !v.contains(a) {
                v.push(a.clone());
            }
        }
        v
    }
}

/// Saved hosts, `machines.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machines {
    #[serde(default)]
    pub machines: Vec<Machine>,
}

impl Machines {
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text)
                .with_context(|| format!("reading saved tunnel machines {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Machines::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_private_atomic(path, &serde_json::to_vec_pretty(self)?)
    }

    /// Adds `m`, replacing one with the same host id or name.
    pub fn upsert(&mut self, m: Machine) {
        self.machines.retain(|x| x.id != m.id && x.name != m.name);
        self.machines.push(m);
    }
}

/// One line of the event log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub ts: u64,
    /// `pair`, `connect`, `disconnect`, `refuse`, `revoke`, `mode`, `up`, `down`,
    /// `port` (the saved UDP port was taken).
    pub event: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Event {
    pub fn new(event: &str) -> Self {
        Event {
            ts: now(),
            event: event.into(),
            device: None,
            name: None,
            kind: None,
            mode: None,
            reason: None,
        }
    }
    pub fn device(mut self, id: impl Into<String>) -> Self {
        self.device = Some(id.into());
        self
    }
    pub fn name(mut self, n: impl Into<String>) -> Self {
        self.name = Some(n.into());
        self
    }
    pub fn kind(mut self, k: impl ToString) -> Self {
        self.kind = Some(k.to_string());
        self
    }
    pub fn mode(mut self, m: Mode) -> Self {
        self.mode = Some(m.as_str().into());
        self
    }
    pub fn reason(mut self, r: impl Into<String>) -> Self {
        self.reason = Some(r.into());
        self
    }
}

/// Appends `e` to the log at `path` (created `0600`). Best effort for the
/// daemon: a full disk must not stop it, so callers may ignore the error.
pub fn log_event(path: &Path, e: &Event) -> Result<()> {
    let mut f = open_private_append(path)?;
    let mut line = serde_json::to_vec(e)?;
    line.push(b'\n');
    f.write_all(&line)?;
    Ok(())
}

/// The last `limit` events of the log (all with `None`); unreadable lines
/// are skipped.
pub fn read_log(path: &Path, limit: Option<usize>) -> Result<Vec<Event>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let all: Vec<Event> = text
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let skip = limit.map_or(0, |n| all.len().saturating_sub(n));
    Ok(all.into_iter().skip(skip).collect())
}

#[cfg(unix)]
fn open_private_append(path: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

#[cfg(not(unix))]
fn open_private_append(path: &Path) -> Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

/// Writes `bytes` to `path` through a `0600` temp file in the same dir and
/// a rename, so a reader never sees half a file. The temp name is unique
/// per call (pid, a process-wide counter and the clock), so concurrent
/// writers, even threads of one process such as the CLI and an in-process
/// daemon, never share (and steal) each other's temp file. A missing dir
/// is created (`0700`).
pub fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure_private_dir(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_nanos());
    let tmp = dir.join(format!(
        ".{name}.{}.{}.{nanos:08x}.tmp",
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let res = (|| {
        let mut f = create_private(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Creates `dir` (`0700`) when it is missing; an existing dir is left as is.
fn ensure_private_dir(dir: &Path) -> Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    set_mode(dir, 0o700)
}

/// Holds an exclusive lock on `<dir>/.<name>.lock` (a `0600` file next to
/// `path`) until the guard drops: wrap a read-modify-write of `path` in it
/// so writers in other processes or threads don't lose each other's
/// changes. The lock file is never removed (removing it would let two
/// writers lock different inodes).
pub fn lock_beside(path: &Path) -> Result<std::fs::File> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    ensure_private_dir(dir)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lock = dir.join(format!(".{name}.lock"));
    let f = open_private_lock(&lock)?;
    f.lock()
        .with_context(|| format!("locking {}", lock.display()))?;
    Ok(f)
}

#[cfg(unix)]
fn open_private_lock(path: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

#[cfg(not(unix))]
fn open_private_lock(path: &Path) -> Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))
}

#[cfg(unix)]
fn create_private(path: &Path) -> Result<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("creating {}", path.display()))
}

#[cfg(not(unix))]
fn create_private(path: &Path) -> Result<std::fs::File> {
    std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))
}

#[cfg(unix)]
pub(crate) fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("chmod {:o} {}", mode, path.display()))
}

#[cfg(not(unix))]
pub(crate) fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30d").unwrap(), Some(30 * 86_400));
        assert_eq!(parse_duration("12h").unwrap(), Some(43_200));
        assert_eq!(parse_duration("90m").unwrap(), Some(5_400));
        assert_eq!(parse_duration("2w").unwrap(), Some(14 * 86_400));
        assert_eq!(parse_duration("never").unwrap(), None);
        assert!(parse_duration("0d").is_err());
        assert!(parse_duration("3y").is_err());
        assert!(parse_duration("d").is_err());
    }

    #[test]
    fn devices_find_by_id_prefix_or_name() {
        let d = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
            mode: Mode::Control,
            added: 1,
            expires: None,
        };
        let mut ds = Devices::default();
        ds.upsert(d("abcdef0123", "laptop"));
        ds.upsert(d("abcdef9999", "phone"));
        assert_eq!(ds.find("laptop").unwrap().id, "abcdef0123");
        assert_eq!(ds.find("abcdef01").unwrap().name, "laptop");
        assert!(ds.find("abcdef").is_err(), "ambiguous");
        assert!(ds.find("abc").is_err(), "too short");
        assert!(ds.find("tablet").is_err());
        ds.upsert(d("abcdef0123", "laptop2"));
        assert_eq!(ds.devices.len(), 2);
        assert!(ds.remove("abcdef9999").is_some());
        let e = Device {
            expires: Some(10),
            ..d("x", "y")
        };
        assert!(e.expired(10) && !e.expired(9));
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let dir = TunnelDir::new(t.path().join("tunnel"));
        dir.ensure().unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir.path), 0o700);
        let mut ds = Devices::default();
        ds.upsert(Device {
            id: "a".into(),
            name: "n".into(),
            mode: Mode::Full,
            added: 1,
            expires: Some(2),
        });
        ds.save(&dir.devices()).unwrap();
        assert_eq!(mode(&dir.devices()), 0o600);
        assert_eq!(Devices::load(&dir.devices()).unwrap(), ds);
        Machines::default().save(&dir.machines()).unwrap();
        assert_eq!(mode(&dir.machines()), 0o600);
        log_event(&dir.log(), &Event::new("up")).unwrap();
        log_event(&dir.log(), &Event::new("down").reason("x")).unwrap();
        assert_eq!(mode(&dir.log()), 0o600);
        let ev = read_log(&dir.log(), Some(1)).unwrap();
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0].event, "down");
        // No temp file left behind.
        let names: Vec<_> = std::fs::read_dir(&dir.path)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    /// Threads of one process (the CLI and an in-process daemon) writing
    /// the same file at once: a temp name shared between them let one
    /// rename steal the other's temp file (`writing …: No such file`).
    #[test]
    fn atomic_writes_from_many_threads_never_collide() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("missing").join("x.json");
        let hs: Vec<_> = (0..8)
            .map(|t| {
                let path = path.clone();
                std::thread::spawn(move || {
                    for i in 0..50 {
                        write_private_atomic(&path, format!("{t}-{i}").as_bytes()).unwrap();
                    }
                })
            })
            .collect();
        for h in hs {
            h.join().unwrap();
        }
        let names: Vec<_> = std::fs::read_dir(path.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["x.json".to_string()], "{names:?}");
    }
}

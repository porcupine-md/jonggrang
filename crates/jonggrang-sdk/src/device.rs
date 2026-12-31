//! Device identity: the ticket that names a host, this device's key, the
//! mode a host granted, and a file store for both.

use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use iroh_base::{EndpointAddr, SecretKey};
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// Prefix of an encoded [`Ticket`].
pub const TICKET_PREFIX: &str = "jgt1";

/// How to dial a host: its endpoint id plus a relay URL and/or direct
/// addresses. Text form (what `jonggrang tunnel pair` prints): `jgt1` +
/// lower-case unpadded base32 of the JSON-serialised iroh `EndpointAddr`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    addr: EndpointAddr,
}

impl Ticket {
    /// A ticket for `addr`.
    pub fn new(addr: EndpointAddr) -> Self {
        Ticket { addr }
    }

    /// The host's endpoint address.
    pub fn addr(&self) -> &EndpointAddr {
        &self.addr
    }

    /// The host's id (its endpoint id, as text).
    pub fn host_id(&self) -> String {
        self.addr.id.to_string()
    }

    /// The text form.
    pub fn encode(&self) -> String {
        let json = serde_json::to_vec(&self.addr).expect("EndpointAddr serializes");
        format!(
            "{TICKET_PREFIX}{}",
            data_encoding::BASE32_NOPAD
                .encode(&json)
                .to_ascii_lowercase()
        )
    }

    /// Parses the text form (surrounding whitespace is ignored).
    pub fn decode(text: &str) -> Result<Self> {
        let body = text.trim().strip_prefix(TICKET_PREFIX).ok_or_else(|| {
            Error::Invalid(format!("not a jonggrang ticket (want {TICKET_PREFIX}…)"))
        })?;
        let json = data_encoding::BASE32_NOPAD
            .decode(body.to_ascii_uppercase().as_bytes())
            .map_err(|e| Error::Invalid(format!("bad ticket encoding: {e}")))?;
        let addr: EndpointAddr = serde_json::from_slice(&json)
            .map_err(|e| Error::Invalid(format!("bad ticket contents: {e}")))?;
        Ok(Ticket { addr })
    }
}

impl fmt::Display for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.encode())
    }
}

impl FromStr for Ticket {
    type Err = Error;
    fn from_str(s: &str) -> Result<Self> {
        Ticket::decode(s)
    }
}

/// This device's ed25519 secret key. Its public half is the device id the
/// host allowlists, so keep it private and reuse it: a new key is a new,
/// unpaired device. Where it lives is up to you ([`DeviceKey::to_bytes`],
/// [`DeviceKey::from_bytes`]); [`FileStore`] keeps it in a 0600 file.
#[derive(Clone)]
pub struct DeviceKey(SecretKey);

impl DeviceKey {
    /// A new random key.
    pub fn generate() -> Self {
        DeviceKey(SecretKey::generate())
    }

    /// A key from its 32 secret bytes.
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        DeviceKey(SecretKey::from_bytes(&bytes))
    }

    /// The 32 secret bytes (store them privately).
    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    /// The device id: the public key, as the host lists it.
    pub fn device_id(&self) -> String {
        self.0.public().to_string()
    }

    #[cfg(feature = "iroh")]
    pub(crate) fn secret(&self) -> SecretKey {
        self.0.clone()
    }
}

impl fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DeviceKey").field(&self.device_id()).finish()
    }
}

/// What a paired device may do on a host (the operator MCP's words):
/// `read-only`, `control` or `full`.
pub use jonggrang_sdk_core::Mode;

/// A host this device is paired with: how to dial it and what it granted.
/// Serialises like an entry of jonggrang's own `machines.json`, so a
/// [`FileStore`] on jonggrang's tunnel dir sees the hosts `jonggrang tunnel
/// join` paired, and the CLI sees the ones this SDK paired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Machine {
    /// Its label on this device (defaults to the start of its id).
    pub name: String,
    /// The host's endpoint id.
    pub id: String,
    /// The ticket it was paired with (text form); for a `lite` machine,
    /// its lite address ([`crate::LiteAddr`]).
    pub ticket: String,
    /// The mode the host granted.
    pub mode: Mode,
    /// When it was paired (seconds since the epoch).
    pub added: u64,
    /// When the pairing expires (seconds since the epoch), if it does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<u64>,
    /// How it is reached: `iroh`, or `lite` ([`crate::Client::pair_lite`]).
    #[serde(default = "iroh_transport")]
    pub transport: String,
    /// Lite addresses of the same host ([`crate::LiteAddr`] text), for an
    /// iroh host that also listens on the lite transport: from a pairing
    /// URI's `addr`/`ws`. [`crate::Client::connect`] falls back to them
    /// when iroh is unreachable or this crate has no `iroh` feature. Left
    /// out of the file when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lite: Vec<String>,
}

fn iroh_transport() -> String {
    "iroh".into()
}

impl Machine {
    /// The parsed ticket (an error for a `lite` machine: it has an address).
    pub fn ticket(&self) -> Result<Ticket> {
        if self.is_lite() {
            return Err(Error::Invalid(format!(
                "{} is reached over lite ({}): it has no ticket",
                self.name, self.ticket
            )));
        }
        Ticket::decode(&self.ticket)
    }

    /// True when it is reached over the lite transport.
    pub fn is_lite(&self) -> bool {
        self.transport == "lite"
    }

    /// Its lite address (an error unless it is a `lite` machine).
    pub fn lite_addr(&self) -> Result<crate::LiteAddr> {
        if !self.is_lite() {
            return Err(Error::Invalid(format!(
                "{} is reached over {}, not lite",
                self.name, self.transport
            )));
        }
        self.ticket.parse()
    }

    /// Every lite address to try, in order: a `lite` machine's own address
    /// first, then [`Machine::lite`]; duplicates and entries that do not
    /// parse are skipped.
    pub fn lite_addrs(&self) -> Vec<crate::LiteAddr> {
        let own = self.is_lite().then_some(&self.ticket);
        let mut v: Vec<crate::LiteAddr> = Vec::new();
        for a in own.into_iter().chain(self.lite.iter()) {
            if let Ok(a) = a.parse::<crate::LiteAddr>() {
                if !v.contains(&a) {
                    v.push(a);
                }
            }
        }
        v
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Machines {
    #[serde(default)]
    machines: Vec<Machine>,
}

/// Keeps a device key (`device.key`, hex, 0600) and the paired hosts
/// (`machines.json`, 0600) in one directory (0700). The layout is
/// jonggrang's tunnel dir, so [`FileStore::jonggrang_default`] shares the
/// CLI's device identity; any other directory keeps a separate one.
#[derive(Debug, Clone)]
pub struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    /// A store in `dir` (created on first write).
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        FileStore { dir: dir.into() }
    }

    /// jonggrang's own tunnel dir: `$XDG_CONFIG_HOME/jonggrang/tunnel`, else
    /// `$HOME/.config/jonggrang/tunnel`. Shares the device identity and the
    /// saved machines with `jonggrang tunnel join`.
    pub fn jonggrang_default() -> Result<Self> {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|v| !v.is_empty())
                    .map(|h| PathBuf::from(h).join(".config"))
            })
            .ok_or_else(|| Error::Invalid("neither $XDG_CONFIG_HOME nor $HOME is set".into()))?;
        Ok(FileStore::new(base.join("jonggrang").join("tunnel")))
    }

    /// The directory.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn key_path(&self) -> PathBuf {
        self.dir.join("device.key")
    }

    fn machines_path(&self) -> PathBuf {
        self.dir.join("machines.json")
    }

    /// Loads the device key, or creates and saves a new one. Refuses a key
    /// file that group or others can read, as ssh does.
    pub fn load_or_create_key(&self) -> Result<DeviceKey> {
        let path = self.key_path();
        if path.exists() {
            check_private(&path)?;
            let text = std::fs::read_to_string(&path)?;
            let bytes = data_encoding::HEXLOWER_PERMISSIVE
                .decode(text.trim().as_bytes())
                .map_err(|e| Error::Invalid(format!("{} is not hex: {e}", path.display())))?;
            let bytes: [u8; 32] = bytes
                .try_into()
                .map_err(|_| Error::Invalid(format!("{} is not 32 bytes", path.display())))?;
            return Ok(DeviceKey::from_bytes(bytes));
        }
        let key = DeviceKey::generate();
        self.ensure_dir()?;
        let mut text = data_encoding::HEXLOWER.encode(&key.to_bytes());
        text.push('\n');
        write_private(&path, text.as_bytes(), true)?;
        Ok(key)
    }

    /// The saved hosts.
    pub fn machines(&self) -> Result<Vec<Machine>> {
        match std::fs::read_to_string(self.machines_path()) {
            Ok(text) => {
                let m: Machines = serde_json::from_str(&text).map_err(|e| {
                    Error::Invalid(format!("{}: {e}", self.machines_path().display()))
                })?;
                Ok(m.machines)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(e) => Err(e.into()),
        }
    }

    /// One saved host, by name, full id, id prefix (6+ characters) or ticket.
    pub fn machine(&self, query: &str) -> Result<Machine> {
        let all = self.machines()?;
        if let Some(m) = all
            .iter()
            .find(|m| m.name == query || m.id == query || m.ticket == query)
        {
            return Ok(m.clone());
        }
        if query.len() >= 6 {
            let hits: Vec<&Machine> = all.iter().filter(|m| m.id.starts_with(query)).collect();
            if hits.len() == 1 {
                return Ok(hits[0].clone());
            }
        }
        Err(Error::Invalid(format!(
            "{query:?} is not a saved machine in {}",
            self.dir.display()
        )))
    }

    /// Saves `m`, replacing a host with the same id or name.
    pub fn save_machine(&self, m: &Machine) -> Result<()> {
        let mut all = self.machines()?;
        all.retain(|x| x.id != m.id && x.name != m.name);
        all.push(m.clone());
        self.ensure_dir()?;
        let text = serde_json::to_vec_pretty(&Machines { machines: all })
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let tmp = self.dir.join(".machines.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        write_private(&tmp, &text, true)?;
        std::fs::rename(&tmp, self.machines_path())?;
        Ok(())
    }

    /// Forgets the host named `query` (as [`FileStore::machine`]). The host
    /// still lists this device until it is revoked there.
    pub fn remove_machine(&self, query: &str) -> Result<Machine> {
        let m = self.machine(query)?;
        let mut all = self.machines()?;
        all.retain(|x| x.id != m.id);
        let text = serde_json::to_vec_pretty(&Machines { machines: all })
            .map_err(|e| Error::Invalid(e.to_string()))?;
        let tmp = self.dir.join(".machines.json.tmp");
        let _ = std::fs::remove_file(&tmp);
        write_private(&tmp, &text, true)?;
        std::fs::rename(&tmp, self.machines_path())?;
        Ok(m)
    }

    fn ensure_dir(&self) -> Result<()> {
        if !self.dir.exists() {
            std::fs::create_dir_all(&self.dir)?;
            set_mode(&self.dir, 0o700)?;
        }
        Ok(())
    }
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8], new: bool) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(new)
        .mode(0o600)
        .open(path)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8], _new: bool) -> Result<()> {
    std::fs::write(path, bytes)?;
    Ok(())
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

#[cfg(unix)]
fn check_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(Error::Invalid(format!(
            "device key {} is readable by others (mode {:o}); chmod 600 it",
            path.display(),
            mode & 0o777
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_path: &Path) -> Result<()> {
    Ok(())
}

/// Seconds since the epoch.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lite transport derives the device id from the same seed bytes.
    #[test]
    fn lite_keys_match_iroh_ids() {
        let seed = [9u8; 32];
        let key = SecretKey::from_bytes(&seed);
        assert_eq!(
            &jonggrang_sdk_core::lite::ed25519_public(&seed),
            key.public().as_bytes()
        );
    }

    #[test]
    fn ticket_round_trip() {
        let key = SecretKey::generate();
        let addr = EndpointAddr::new(key.public()).with_ip_addr("192.0.2.7:4433".parse().unwrap());
        let t = Ticket::new(addr);
        let text = t.encode();
        assert!(text.starts_with(TICKET_PREFIX));
        assert_eq!(Ticket::decode(&format!(" {text}\n")).unwrap(), t);
        assert_eq!(t.host_id(), key.public().to_string());
        assert!(matches!(Ticket::decode("nope"), Err(Error::Invalid(_))));
        assert!(Ticket::decode("jgt1!!").is_err());
    }

    #[test]
    fn machines_keep_lite_addresses_and_old_files_parse() {
        let old = r#"{"name":"a","id":"x","ticket":"jgt1x","mode":"control","added":1}"#;
        let m: Machine = serde_json::from_str(old).unwrap();
        assert!(m.lite.is_empty() && !m.is_lite());
        assert!(m.lite_addrs().is_empty());
        let text = serde_json::to_string(&m).unwrap();
        assert!(!text.contains("lite"), "{text}");
        let mut m2 = m.clone();
        m2.lite = vec![
            "192.168.1.5:7394".into(),
            "ws://192.168.1.5:7394/jonggrang-lite/1".into(),
            "192.168.1.5:7394".into(),
        ];
        let back: Machine = serde_json::from_str(&serde_json::to_string(&m2).unwrap()).unwrap();
        assert_eq!(back, m2);
        assert_eq!(m2.lite_addrs().len(), 2);
        m2.transport = "lite".into();
        m2.ticket = "10.0.0.2:7394".into();
        assert_eq!(m2.lite_addrs()[0].to_string(), "10.0.0.2:7394");
    }

    #[test]
    fn mode_words() {
        for (m, s) in [
            (Mode::ReadOnly, "\"read-only\""),
            (Mode::Control, "\"control\""),
            (Mode::Full, "\"full\""),
        ] {
            assert_eq!(serde_json::to_string(&m).unwrap(), s);
            assert_eq!(format!("\"{m}\""), s);
        }
    }
}

//! Device and host keys: an ed25519 secret key, 32 bytes, stored as hex in a
//! private file. Transport-agnostic: iroh uses it as the endpoint key, and a
//! later embedded transport authenticates with the same key.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};

/// Loads the endpoint secret key from `path`, or creates one there (file
/// 0600, parent dir 0700 when it creates it). The file holds the key as hex.
pub fn load_or_create_key_bytes(path: &Path) -> Result<[u8; 32]> {
    if path.exists() {
        check_private(path)?;
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading tunnel key {}", path.display()))?;
        let bytes = data_encoding::HEXLOWER_PERMISSIVE
            .decode(text.trim().as_bytes())
            .map_err(|e| anyhow!("tunnel key {} is not hex: {e}", path.display()))?;
        let bytes: [u8; 32] = bytes
            .try_into()
            .map_err(|_| anyhow!("tunnel key {} is not 32 bytes", path.display()))?;
        return Ok(bytes);
    }
    let key = generate();
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() && !dir.exists() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
            set_mode(dir, 0o700)?;
        }
    }
    write_private(path, data_encoding::HEXLOWER.encode(&key).as_bytes())?;
    Ok(key)
}

#[cfg(unix)]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("creating tunnel key {}", path.display()))?;
    f.write_all(bytes)?;
    f.write_all(b"\n")?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    std::fs::write(path, bytes).with_context(|| format!("creating {}", path.display()))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
        .with_context(|| format!("chmod {:o} {}", mode, path.display()))
}

#[cfg(not(unix))]
fn set_mode(_path: &Path, _mode: u32) -> Result<()> {
    Ok(())
}

/// Refuses a key file that group or others can read (like ssh does).
#[cfg(unix)]
fn check_private(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(path)?.permissions().mode();
    if mode & 0o077 != 0 {
        bail!(
            "tunnel key {} is readable by others (mode {:o}); chmod 600 it",
            path.display(),
            mode & 0o777
        );
    }
    Ok(())
}

#[cfg(not(unix))]
fn check_private(_path: &Path) -> Result<()> {
    Ok(())
}

/// 32 random bytes for a new ed25519 secret key.
fn generate() -> [u8; 32] {
    iroh::SecretKey::generate().to_bytes()
}

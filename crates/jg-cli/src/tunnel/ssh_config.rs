//! The ssh config for tunnel machines (`tunnel join [--ssh-config]`).
//!
//! jonggrang owns one file, `~/.ssh/jonggrang.conf`: one
//! `Host <name>` / `ProxyCommand jonggrang tunnel connect <name> --ssh`
//! block per machine joined with `--ssh-config`, rewritten whole on each
//! change. The user's `~/.ssh/config` gets a single `Include jonggrang.conf`
//! line at its top (ssh reads an Include before the first `Host` for every
//! host), and only after the user said yes on a terminal; the rest of the
//! file is kept byte for byte.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// The file jonggrang owns, relative to `~/.ssh` (how the Include names it).
pub const OWNED_FILE: &str = "jonggrang.conf";

const HEADER: &str =
    "# Written by `jonggrang tunnel join --ssh-config`: one block per tunnel machine.\n\
# jonggrang rewrites this file; put your own settings in ~/.ssh/config.\n";

/// A machine name usable as an ssh `Host` and a ProxyCommand word:
/// letters, digits, `.`, `-`, `_`, not starting with `-`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

/// The `Host` block for `name`.
pub fn snippet(name: &str) -> String {
    format!("Host {name}\n    ProxyCommand jonggrang tunnel connect {name} --ssh\n")
}

/// The blocks of an owned file, as (host, block text) in file order.
fn blocks(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split_inclusive('\n') {
        let t = line.trim();
        let mut words = t.split_whitespace();
        if words.next().is_some_and(|w| w.eq_ignore_ascii_case("host")) {
            let host = words.collect::<Vec<_>>().join(" ");
            out.push((host, line.to_string()));
        } else if let Some(last) = out.last_mut() {
            if !t.is_empty() && !t.starts_with('#') {
                last.1.push_str(line);
            }
        }
    }
    out
}

/// The owned file with `name`'s block added or replaced; others kept.
pub fn upsert(owned: &str, name: &str) -> String {
    let mut bs = blocks(owned);
    let new = snippet(name);
    match bs.iter_mut().find(|(h, _)| h == name) {
        Some(b) => b.1 = new,
        None => bs.push((name.to_string(), new)),
    }
    let mut s = HEADER.to_string();
    for (_, b) in bs {
        s.push('\n');
        s.push_str(&b);
        if !b.ends_with('\n') {
            s.push('\n');
        }
    }
    s
}

/// The Include line for the owned file.
pub fn include_line() -> String {
    format!("Include {OWNED_FILE}\n")
}

/// Does `config` already include the owned file (any `Include` naming it)?
pub fn has_include(config: &str) -> bool {
    config.lines().any(|l| {
        let mut w = l.split_whitespace();
        w.next().is_some_and(|k| k.eq_ignore_ascii_case("include"))
            && w.any(|p| p == OWNED_FILE || p.ends_with(&format!("/{OWNED_FILE}")))
    })
}

/// `config` with the Include line on top; `None` when it is already there.
/// Everything after it is the user's file, byte for byte.
pub fn with_include(config: &str) -> Option<String> {
    if has_include(config) {
        return None;
    }
    Some(format!("{}{config}", include_line()))
}

/// Where the files go.
#[derive(Debug, Clone)]
pub struct SshDir {
    pub dir: PathBuf,
}

impl SshDir {
    pub fn home() -> Result<Self> {
        let home = std::env::var_os("HOME").context("HOME is not set")?;
        Ok(SshDir {
            dir: PathBuf::from(home).join(".ssh"),
        })
    }
    pub fn owned(&self) -> PathBuf {
        self.dir.join(OWNED_FILE)
    }
    pub fn config(&self) -> PathBuf {
        self.dir.join("config")
    }
}

/// What [`install`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub owned: PathBuf,
    pub config: PathBuf,
    /// The Include line is in `config` (now or already).
    pub included: bool,
    /// This call added the Include line.
    pub added_include: bool,
}

fn read_or_empty(p: &Path) -> Result<String> {
    match std::fs::read_to_string(p) {
        Ok(s) => Ok(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
    }
}

/// Writes `text` to `p` through a temp file and a rename, keeping an
/// existing file's permissions (new files: 0600). A symlinked `p` (a
/// dotfiles manager) is written at its target, so the link stays.
fn write_atomic(p: &Path, text: &str) -> Result<()> {
    let target = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let dir = target.parent().context("no parent dir")?;
    let tmp = dir.join(format!(
        ".{}.jonggrang-tmp",
        target.file_name().and_then(|n| n.to_str()).unwrap_or("f")
    ));
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perm = std::fs::metadata(&target)
            .map(|m| m.permissions())
            .unwrap_or_else(|_| std::fs::Permissions::from_mode(0o600));
        std::fs::set_permissions(&tmp, perm)?;
    }
    std::fs::rename(&tmp, &target).with_context(|| format!("writing {}", target.display()))?;
    Ok(())
}

/// Adds `name` to the owned file, then adds the Include line to the user's
/// config only if it is missing and `ask()` says yes.
pub fn install(d: &SshDir, name: &str, ask: impl FnOnce(&Path) -> bool) -> Result<Installed> {
    if !d.dir.exists() {
        std::fs::create_dir_all(&d.dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&d.dir, std::fs::Permissions::from_mode(0o700))?;
        }
    }
    let owned = d.owned();
    write_atomic(&owned, &upsert(&read_or_empty(&owned)?, name))?;
    let config = d.config();
    let current = read_or_empty(&config)?;
    let (included, added_include) = match with_include(&current) {
        None => (true, false),
        Some(new) if ask(&config) => {
            write_atomic(&config, &new)?;
            (true, true)
        }
        Some(_) => (false, false),
    };
    Ok(Installed {
        owned,
        config,
        included,
        added_include,
    })
}

/// Asks on the terminal whether to add the Include line; `false` without a
/// terminal (never edit the user's config silently).
pub fn ask_on_terminal(config: &Path) -> bool {
    use std::io::{BufRead, IsTerminal, Write};
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return false;
    }
    eprint!(
        "Add `{}` at the top of {}? [y/N] ",
        include_line().trim_end(),
        config.display()
    );
    std::io::stderr().flush().ok();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_ssh_snippet_and_owned_file_upsert() {
        assert_eq!(
            snippet("box"),
            "Host box\n    ProxyCommand jonggrang tunnel connect box --ssh\n"
        );
        let one = upsert("", "box");
        assert!(one.starts_with("# Written by"));
        assert!(one.contains(&snippet("box")));
        // Idempotent; a second machine is appended; old blocks kept.
        assert_eq!(upsert(&one, "box"), one);
        let two = upsert(&one, "lab");
        assert!(two.contains(&snippet("box")) && two.contains(&snippet("lab")));
        assert_eq!(upsert(&two, "lab"), two);
        assert_eq!(two.matches("Host ").count(), 2);
        // A hand-edited block for the machine is replaced.
        let edited = two.replace("connect box --ssh", "connect old --ssh");
        assert_eq!(upsert(&edited, "box"), two);
        assert!(valid_name("my-box.lan_1"));
        for bad in ["", "-x", "a b", "a*", "a;b", "a\nb"] {
            assert!(!valid_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn tunnel_ssh_include_keeps_user_content() {
        let user = "Host *\n  ServerAliveInterval 30\n\n# mine\nHost x\r\n  User me";
        let new = with_include(user).unwrap();
        assert_eq!(new, format!("Include jonggrang.conf\n{user}"));
        assert_eq!(with_include(&new), None);
        assert_eq!(with_include(""), Some("Include jonggrang.conf\n".into()));
        assert!(has_include("  include ~/.ssh/jonggrang.conf\n"));
        assert!(!has_include(
            "Include other.conf\n# Include jonggrang.conf\n"
        ));
    }

    #[test]
    fn tunnel_ssh_install_asks_before_touching_the_user_config() {
        let t = tempfile::tempdir().unwrap();
        let d = SshDir {
            dir: t.path().join(".ssh"),
        };
        // No terminal answer: owned file written, user config untouched.
        let r = install(&d, "box", |_| false).unwrap();
        assert!(!r.included && !r.added_include);
        assert!(!d.config().exists());
        assert!(std::fs::read_to_string(d.owned())
            .unwrap()
            .contains(&snippet("box")));

        let user = "Host gh\n  HostName github.com\n";
        std::fs::write(d.config(), user).unwrap();
        let r = install(&d, "box", |_| true).unwrap();
        assert!(r.included && r.added_include);
        assert_eq!(
            std::fs::read_to_string(d.config()).unwrap(),
            format!("Include jonggrang.conf\n{user}")
        );
        // Again: nothing asked, nothing changed.
        let r = install(&d, "lab", |_| panic!("must not ask")).unwrap();
        assert!(r.included && !r.added_include);
        assert_eq!(
            std::fs::read_to_string(d.config()).unwrap(),
            format!("Include jonggrang.conf\n{user}")
        );
        let owned = std::fs::read_to_string(d.owned()).unwrap();
        assert!(owned.contains(&snippet("box")) && owned.contains(&snippet("lab")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(d.owned()).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[cfg(unix)]
    #[test]
    fn tunnel_ssh_install_writes_through_a_symlinked_config() {
        let t = tempfile::tempdir().unwrap();
        let d = SshDir {
            dir: t.path().join(".ssh"),
        };
        std::fs::create_dir_all(&d.dir).unwrap();
        let real = t.path().join("dotfiles-ssh-config");
        std::fs::write(&real, "Host a\n").unwrap();
        std::os::unix::fs::symlink(&real, d.config()).unwrap();
        install(&d, "box", |_| true).unwrap();
        assert!(std::fs::symlink_metadata(d.config())
            .unwrap()
            .file_type()
            .is_symlink());
        assert_eq!(
            std::fs::read_to_string(&real).unwrap(),
            "Include jonggrang.conf\nHost a\n"
        );
    }
}

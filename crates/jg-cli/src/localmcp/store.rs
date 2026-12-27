//! The local MCP registry: `~/.config/jonggrang/local-mcp.toml`
//! (`$XDG_CONFIG_HOME` aware), only ever on the user's own machine.
//!
//! The file holds commands, env values, URLs and headers (tokens): it is
//! written atomically with mode 0600 in a 0700 directory, and nothing in it
//! is ever sent to a server. A remote team only learns an entry's name and
//! its allowed tool names ([`Entry::forwarded_view`]).
use anyhow::{bail, Context};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The registry file name under the jonggrang config dir.
pub const FILE: &str = "local-mcp.toml";

/// `$XDG_CONFIG_HOME/jonggrang/local-mcp.toml`, else
/// `~/.config/jonggrang/local-mcp.toml`.
pub fn default_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("jonggrang").join(FILE))
}

/// The whole registry.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Registry {
    #[serde(default, rename = "server", skip_serializing_if = "Vec::is_empty")]
    pub servers: Vec<Entry>,
}

/// One registered MCP server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// `[a-z0-9-]`, unique: the agents see it as `local-<name>`.
    pub name: String,
    /// Off: never forwarded.
    #[serde(default)]
    pub enabled: bool,
    /// Ask the user before each call (used by a later task).
    #[serde(default)]
    pub confirm: bool,
    /// Allowed tool names; empty = every tool.
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default)]
    pub scope: Scope,
    pub transport: Transport,
}

/// Where an entry is forwarded: every machine and session, or only the
/// listed machine labels and remote session names.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scope {
    #[serde(default)]
    pub all: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sessions: Vec<String>,
}

impl Scope {
    pub fn everywhere() -> Self {
        Scope {
            all: true,
            ..Scope::default()
        }
    }

    /// Does an attach to `session` on the machine labelled `machine` (None:
    /// an unsaved ssh target) get this entry?
    // Read by the attach bridge (task local-mcp-bridge).
    #[allow(dead_code)]
    pub fn allows(&self, machine: Option<&str>, session: &str) -> bool {
        self.all
            || machine.is_some_and(|m| self.machines.iter().any(|x| x == m))
            || self.sessions.iter().any(|s| s == session)
    }

    /// `all`, `none`, or `machine:a, session:b`.
    pub fn describe(&self) -> String {
        if self.all {
            return "all".into();
        }
        let parts: Vec<String> = self
            .machines
            .iter()
            .map(|m| format!("machine:{m}"))
            .chain(self.sessions.iter().map(|s| format!("session:{s}")))
            .collect();
        if parts.is_empty() {
            "none".into()
        } else {
            parts.join(", ")
        }
    }
}

/// How the local jonggrang reaches the server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Transport {
    /// A process spawned on this machine, JSON-RPC over stdin/stdout.
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    /// A streamable-HTTP MCP endpoint, called from this machine.
    Http {
        url: String,
        #[serde(default)]
        headers: BTreeMap<String, String>,
    },
}

impl Transport {
    pub fn kind(&self) -> &'static str {
        match self {
            Transport::Stdio { .. } => "stdio",
            Transport::Http { .. } => "http",
        }
    }

    /// The command line or URL (no env or header values).
    pub fn target(&self) -> String {
        match self {
            Transport::Stdio { command, args, .. } => std::iter::once(command.as_str())
                .chain(args.iter().map(String::as_str))
                .map(crate::files::sh_quote)
                .collect::<Vec<_>>()
                .join(" "),
            Transport::Http { url, .. } => url.clone(),
        }
    }

    /// The env or header keys, never their values.
    pub fn secret_keys(&self) -> Vec<String> {
        match self {
            Transport::Stdio { env, .. } => env.keys().cloned().collect(),
            Transport::Http { headers, .. } => headers.keys().cloned().collect(),
        }
    }
}

/// What a server may learn about an entry: its name and allowed tools.
// Sent to the server by the attach bridge (task local-mcp-bridge).
#[allow(dead_code)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Forwarded {
    pub name: String,
    /// Empty = every tool.
    pub tools: Vec<String>,
}

impl Entry {
    /// May an agent call `tool`?
    pub fn allows_tool(&self, tool: &str) -> bool {
        self.tools.is_empty() || self.tools.iter().any(|t| t == tool)
    }

    /// Enabled and in scope for `session` on `machine`.
    // Read by the attach bridge (task local-mcp-bridge).
    #[allow(dead_code)]
    pub fn is_forwarded(&self, machine: Option<&str>, session: &str) -> bool {
        self.enabled && self.scope.allows(machine, session)
    }

    // Read by the attach bridge (task local-mcp-bridge).
    #[allow(dead_code)]
    pub fn forwarded_view(&self) -> Forwarded {
        Forwarded {
            name: self.name.clone(),
            tools: self.tools.clone(),
        }
    }
}

/// `[a-z0-9-]`, 1 to 48 characters, starting with a letter or digit.
pub fn check_name(name: &str) -> anyhow::Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 48
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !ok {
        bail!("bad MCP server name {name:?}: use 1-48 of a-z, 0-9 and '-', not starting with '-'");
    }
    Ok(())
}

/// A name made valid: lowercase, other characters become '-'.
pub fn sanitize_name(raw: &str) -> String {
    let mut s: String = raw
        .chars()
        .map(|c| {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                c
            } else {
                '-'
            }
        })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    s.chars()
        .take(48)
        .collect::<String>()
        .trim_end_matches('-')
        .to_string()
}

impl Registry {
    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.servers.iter().find(|e| e.name == name)
    }

    pub fn get_mut(&mut self, name: &str) -> anyhow::Result<&mut Entry> {
        self.servers
            .iter_mut()
            .find(|e| e.name == name)
            .with_context(|| {
                format!("no local MCP server named {name:?} (see `jonggrang machine mcp list`)")
            })
    }

    /// Add `entry`; an existing name is refused unless `replace`.
    pub fn add(&mut self, entry: Entry, replace: bool) -> anyhow::Result<()> {
        check_name(&entry.name)?;
        match self.servers.iter_mut().find(|e| e.name == entry.name) {
            Some(_) if !replace => bail!(
                "a local MCP server named {:?} exists already (rm it first, or add --force)",
                entry.name
            ),
            Some(old) => *old = entry,
            None => self.servers.push(entry),
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> anyhow::Result<Entry> {
        let i = self
            .servers
            .iter()
            .position(|e| e.name == name)
            .with_context(|| format!("no local MCP server named {name:?}"))?;
        Ok(self.servers.remove(i))
    }

    /// The entries an attach to `session` on `machine` forwards.
    // Read by the attach bridge (task local-mcp-bridge).
    #[allow(dead_code)]
    pub fn forwarded<'a>(
        &'a self,
        machine: Option<&'a str>,
        session: &'a str,
    ) -> impl Iterator<Item = &'a Entry> + 'a {
        self.servers
            .iter()
            .filter(move |e| e.is_forwarded(machine, session))
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let reg: Registry = toml::from_str(text)?;
        let mut seen = std::collections::BTreeSet::new();
        for e in &reg.servers {
            check_name(&e.name)?;
            if !seen.insert(e.name.as_str()) {
                bail!("local MCP server {:?} is listed twice", e.name);
            }
        }
        Ok(reg)
    }

    pub fn render(&self) -> anyhow::Result<String> {
        Ok(format!(
            "# jonggrang local MCP servers (`jonggrang machine mcp --help`).\n\
             # Kept only on this machine: never copied to a server.\n{}",
            toml::to_string(self)?
        ))
    }

    /// Read `path`; a missing file is an empty registry.
    pub fn load(path: &Path) -> anyhow::Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    /// Write `path` atomically: a 0600 temp file in the same 0700
    /// directory, fsynced, then renamed over the old one.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        let text = self.render()?;
        let dir = path.parent().context("registry path has no directory")?;
        private_dir(dir)?;
        let tmp = dir.join(format!(".{FILE}.{}.tmp", std::process::id()));
        let write = || -> anyhow::Result<()> {
            let mut f = open_private(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)?;
            Ok(())
        };
        let r = write().with_context(|| format!("writing {}", path.display()));
        if r.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        r
    }
}

/// Create `dir` (and parents) and make it 0700.
fn private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("chmod 0700 {}", dir.display()))?;
    }
    Ok(())
}

fn open_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let f = o.open(path)?;
    #[cfg(unix)]
    {
        // An old temp file keeps its mode through `open`: force it.
        use std::os::unix::fs::PermissionsExt;
        f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stdio(name: &str) -> Entry {
        Entry {
            name: name.into(),
            enabled: true,
            confirm: false,
            tools: vec![],
            scope: Scope::everywhere(),
            transport: Transport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "server x".into()],
                cwd: None,
                env: [("TOKEN".to_string(), "s3cret".to_string())].into(),
            },
        }
    }

    #[test]
    fn names_are_checked_and_sanitized() {
        for ok in ["a", "github", "my-server-2"] {
            check_name(ok).unwrap();
        }
        for bad in ["", "-x", "A", "a_b", "a.b", &"x".repeat(49)] {
            assert!(check_name(bad).is_err(), "{bad:?}");
        }
        assert_eq!(sanitize_name("My_Server.v2"), "my-server-v2");
        assert_eq!(sanitize_name("__x__"), "x");
        assert_eq!(sanitize_name("@scope/pkg"), "scope-pkg");
    }

    #[test]
    fn round_trip_and_atomic_private_save() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("cfg/jonggrang").join(FILE);
        assert_eq!(Registry::load(&path).unwrap(), Registry::default());
        let mut reg = Registry::default();
        reg.add(stdio("gh"), false).unwrap();
        reg.add(
            Entry {
                name: "web".into(),
                enabled: false,
                confirm: true,
                tools: vec!["search".into()],
                scope: Scope {
                    all: false,
                    machines: vec!["box".into()],
                    sessions: vec!["proj".into()],
                },
                transport: Transport::Http {
                    url: "https://example.com/mcp".into(),
                    headers: [("Authorization".to_string(), "Bearer t".to_string())].into(),
                },
            },
            false,
        )
        .unwrap();
        assert!(reg.add(stdio("gh"), false).is_err());
        reg.add(stdio("gh"), true).unwrap();
        reg.save(&path).unwrap();
        assert_eq!(Registry::load(&path).unwrap(), reg);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(path.parent().unwrap()), 0o700);
        }
        let left: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
        assert_eq!(left.len(), 1, "no temp file left behind");
    }

    #[test]
    fn duplicate_and_bad_names_in_the_file_are_refused() {
        let twice = "[[server]]\nname='a'\n[server.transport]\ntype='http'\nurl='u'\n\
                     [[server]]\nname='a'\n[server.transport]\ntype='http'\nurl='u'\n";
        assert!(Registry::parse(twice).is_err());
        let bad = "[[server]]\nname='A'\n[server.transport]\ntype='http'\nurl='u'\n";
        assert!(Registry::parse(bad).is_err());
    }

    #[test]
    fn scope_tools_and_forwarding() {
        let mut e = stdio("gh");
        e.scope = Scope {
            all: false,
            machines: vec!["box".into()],
            sessions: vec!["proj".into()],
        };
        assert!(e.is_forwarded(Some("box"), "other"));
        assert!(e.is_forwarded(None, "proj"));
        assert!(!e.is_forwarded(Some("x"), "other"));
        assert_eq!(e.scope.describe(), "machine:box, session:proj");
        assert_eq!(Scope::default().describe(), "none");
        assert!(!Scope::default().allows(Some("box"), "proj"));
        e.enabled = false;
        assert!(!e.is_forwarded(Some("box"), "proj"));
        assert!(e.allows_tool("anything"));
        e.tools = vec!["read".into()];
        assert!(e.allows_tool("read") && !e.allows_tool("write"));
        let v = serde_json::to_string(&e.forwarded_view()).unwrap();
        assert!(!v.contains("s3cret") && !v.contains("npx"), "{v}");
    }
}

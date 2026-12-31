//! File copy over the tunnel (`jonggrang tunnel cp`), both ways, on exec
//! streams: the requests [`ExecRequest::CopyGet`] (host -> here) and
//! [`ExecRequest::CopyPut`] (here -> host), answered by the daemon itself
//! (no shell).
//!
//! Frames (`[tag u8][len u32 BE][payload]`, as exec streams):
//!
//! - [`TAG_CP_ENTRY`]: an [`Entry`] JSON (`path` relative to the copied
//!   root, `""` for the root itself, `/`-separated; dirs come before what
//!   they hold), then for a file [`wire::TAG_DATA`] chunks and
//!   [`TAG_CP_EOF`];
//! - get: the host sends the tree, warnings as [`wire::TAG_STDERR`], then
//!   [`wire::TAG_EXIT`] 0, or [`wire::TAG_ERROR`] (refusal or failure);
//! - put: the host answers [`TAG_CP_READY`] (a [`Ready`] JSON naming the
//!   target) or [`wire::TAG_ERROR`]; then the client sends the tree and
//!   finishes the stream; the host ends with [`wire::TAG_EXIT`] 0 or
//!   [`wire::TAG_ERROR`].
//!
//! Files are written to a temp file next to the target and renamed into
//! place; mode bits are kept (not the owner); an existing target is
//! refused unless `force`. Symlinks inside a recursive copy are skipped.
//!
//! Host policy ([`HostPolicy`]): `control` devices reach only the project
//! roots the daemon serves and its drop dir, never a protected file (env
//! files, credentials, the bot store, local-mcp.toml, the tunnel dir; also
//! through a symlink); `full` devices any path of the host's user;
//! `read-only` none.

use std::path::{Component, Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::mode::{ExecRequest, Mode};
use crate::wire::{self, TAG_DATA, TAG_ERROR, TAG_EXIT, TAG_STDERR};

/// An entry of the copied tree.
pub const TAG_CP_ENTRY: u8 = 0x20;
/// The host accepted a put.
pub const TAG_CP_READY: u8 = 0x21;
/// The end of a file's data.
pub const TAG_CP_EOF: u8 = 0x22;

const CHUNK: usize = 64 * 1024;

/// One file or dir of a copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub path: String,
    pub dir: bool,
    pub mode: u32,
    #[serde(default)]
    pub size: u64,
}

/// The host's yes to a put.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    pub target: String,
}

/// What a copy did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Summary {
    pub target: String,
    pub files: u64,
    pub bytes: u64,
    pub warnings: Vec<String>,
}

#[cfg(unix)]
fn mode_of(m: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    m.permissions().mode() & 0o777
}

#[cfg(not(unix))]
fn mode_of(m: &std::fs::Metadata) -> u32 {
    if m.permissions().readonly() {
        0o444
    } else {
        0o644
    }
}

fn set_mode(p: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode & 0o777))
    }
    #[cfg(not(unix))]
    {
        let _ = (p, mode);
        Ok(())
    }
}

/// `rel` as safe path components (no `..`, no root), `""` for none.
fn safe_rel(rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    if rel.is_empty() {
        return Ok(PathBuf::new());
    }
    if p.components().all(|c| matches!(c, Component::Normal(_))) {
        Ok(p.to_path_buf())
    } else {
        Err(format!(
            "refused: entry {rel:?} is not a plain relative path"
        ))
    }
}

/// Who may copy what on this host.
#[derive(Debug, Clone)]
pub struct HostPolicy {
    pub mode: Mode,
    /// Where `control` devices may copy (canonical project roots and the
    /// drop dir).
    pub roots: Vec<PathBuf>,
    /// The tunnel's own dir: never.
    pub tunnel_dir: PathBuf,
    /// Relative host paths start here.
    pub home: PathBuf,
}

impl HostPolicy {
    /// A host path as asked: `~`, `~/x` and relative paths are under home.
    pub fn resolve(&self, path: &str) -> PathBuf {
        if path == "~" || path.is_empty() {
            return self.home.clone();
        }
        if let Some(rest) = path.strip_prefix("~/") {
            return self.home.join(rest);
        }
        let p = Path::new(path);
        if p.is_absolute() {
            p.to_path_buf()
        } else {
            self.home.join(p)
        }
    }

    /// Why a device in this mode may not touch `p` (an absolute path whose
    /// parent exists), if it may not. `Ok(real)`: the path with its parent
    /// (and the path itself, when it exists) resolved.
    pub fn check(&self, p: &Path) -> Result<PathBuf, String> {
        if self.mode == Mode::ReadOnly {
            return Err("read-only devices cannot copy files".into());
        }
        if p.components().any(|c| c == Component::ParentDir) {
            return Err(format!("refused: {} has `..` in it", p.display()));
        }
        let real = match std::fs::canonicalize(p) {
            Ok(r) => r,
            Err(_) => {
                let (Some(parent), Some(name)) = (p.parent(), p.file_name()) else {
                    return Err(format!("{} has no file name", p.display()));
                };
                std::fs::canonicalize(parent)
                    .map_err(|_| format!("no dir {} on the host", parent.display()))?
                    .join(name)
            }
        };
        if self.mode == Mode::Full {
            return Ok(real);
        }
        let tunnel = std::fs::canonicalize(&self.tunnel_dir).unwrap_or(self.tunnel_dir.clone());
        if real.starts_with(&tunnel) || p.starts_with(&self.tunnel_dir) {
            return Err("refused: the tunnel's key store is never copied".into());
        }
        let Some(root) = self.roots.iter().find(|r| real.starts_with(r)) else {
            return Err(format!(
                "refused: {} is outside the projects this host shares and its drop dir \
                 (control devices; mode full reaches any path)",
                p.display()
            ));
        };
        let rel = real
            .strip_prefix(root)
            .unwrap_or(Path::new(""))
            .to_string_lossy()
            .into_owned();
        if let Some(why) = protected(root, &rel) {
            return Err(why);
        }
        // The path as given too: a symlink named like a secret.
        if let Ok(lit) = p.strip_prefix(root) {
            let lit = lit.to_string_lossy();
            if !lit.is_empty() {
                if let Some(why) = protected(root, &lit) {
                    return Err(why);
                }
            }
        }
        Ok(real)
    }
}

/// Why `rel` in `root` is a protected file (the same rules as the operator's
/// `files_read`), if it is.
pub fn protected(root: &Path, rel: &str) -> Option<String> {
    if rel.is_empty() {
        return None;
    }
    let secret = jg_hook::security::check_sensitive_file_for(Some(rel), None, root, true)
        .or_else(|| jg_hook::protected::check_path(Some(rel), None, root, false));
    if let Some(why) = secret {
        return Some(format!("refused: {why}"));
    }
    if rel.split('/').any(|c| c == "local-mcp.toml") {
        return Some("refused: the local MCP registry is never copied".into());
    }
    let shown = root.join(rel);
    let shown = shown.to_string_lossy();
    jg_hook::security::check_sensitive_file_for(Some(&shown), None, root, true)
        .map(|why| format!("refused: {why}"))
}

/// Sends `abs` (a file, or with `recursive` a dir) as a tree. `skip`: why
/// to leave out an entry (`abs`, `rel`). Warnings go into `warn`.
async fn send_tree<W: AsyncWrite + Unpin>(
    w: &mut W,
    abs: &Path,
    recursive: bool,
    skip: &(dyn Fn(&Path, &str) -> Option<String> + Send + Sync),
    warn: &mut Vec<String>,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<(u64, u64)> {
    let meta = std::fs::metadata(abs).map_err(|e| anyhow!("{}: {e}", abs.display()))?;
    if meta.is_dir() && !recursive {
        bail!("{} is a directory (use -r)", abs.display());
    }
    if !meta.is_dir() && !meta.is_file() {
        bail!("{} is not a regular file or dir", abs.display());
    }
    let (mut files, mut bytes) = (0u64, 0u64);
    let mut stack = vec![(abs.to_path_buf(), String::new(), meta)];
    while let Some((p, rel, m)) = stack.pop() {
        if m.is_dir() {
            let e = Entry {
                path: rel.clone(),
                dir: true,
                mode: mode_of(&m),
                size: 0,
            };
            wire::write_frame(w, TAG_CP_ENTRY, &serde_json::to_vec(&e)?).await?;
            let mut kids: Vec<_> = std::fs::read_dir(&p)
                .map_err(|e| anyhow!("{}: {e}", p.display()))?
                .flatten()
                .collect();
            kids.sort_by_key(|k| std::cmp::Reverse(k.file_name()));
            for k in kids {
                let name = k.file_name().to_string_lossy().into_owned();
                let krel = if rel.is_empty() {
                    name
                } else {
                    format!("{rel}/{name}")
                };
                let kp = k.path();
                let Ok(km) = std::fs::symlink_metadata(&kp) else {
                    continue;
                };
                if km.file_type().is_symlink() {
                    warn.push(format!("skipped symlink {krel}"));
                } else if !km.is_dir() && !km.is_file() {
                    warn.push(format!("skipped {krel}: not a regular file"));
                } else if let Some(why) = skip(&kp, &krel) {
                    warn.push(format!("skipped {krel}: {why}"));
                } else {
                    stack.push((kp, krel, km));
                }
            }
            continue;
        }
        let mut f = match tokio::fs::File::open(&p).await {
            Ok(f) => f,
            Err(e) if !rel.is_empty() => {
                warn.push(format!("skipped {rel}: {e}"));
                continue;
            }
            Err(e) => bail!("{}: {e}", p.display()),
        };
        let e = Entry {
            path: rel,
            dir: false,
            mode: mode_of(&m),
            size: m.len(),
        };
        wire::write_frame(w, TAG_CP_ENTRY, &serde_json::to_vec(&e)?).await?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            let n = f.read(&mut buf).await?;
            if n == 0 {
                break;
            }
            wire::write_frame(w, TAG_DATA, &buf[..n]).await?;
            bytes += n as u64;
            progress(n as u64);
        }
        wire::write_frame(w, TAG_CP_EOF, &[]).await?;
        files += 1;
    }
    Ok((files, bytes))
}

/// Writes a received tree under `target`.
struct TreeWriter<'a> {
    target: PathBuf,
    force: bool,
    root_dir: Option<bool>,
    check: &'a (dyn Fn(&Path) -> Result<(), String> + Send + Sync),
    current: Option<(tokio::fs::File, PathBuf, PathBuf, u32)>,
    skipping: bool,
    dirs: Vec<(PathBuf, u32)>,
    files: u64,
    bytes: u64,
    warnings: Vec<String>,
}

impl<'a> TreeWriter<'a> {
    fn new(
        target: PathBuf,
        force: bool,
        check: &'a (dyn Fn(&Path) -> Result<(), String> + Send + Sync),
    ) -> Self {
        TreeWriter {
            target,
            force,
            root_dir: None,
            check,
            current: None,
            skipping: false,
            dirs: Vec::new(),
            files: 0,
            bytes: 0,
            warnings: Vec::new(),
        }
    }

    async fn entry(&mut self, e: Entry) -> Result<(), String> {
        if self.current.is_some() {
            return Err("an entry started before the last file ended".into());
        }
        let rel = safe_rel(&e.path)?;
        let dest = match self.root_dir {
            None if rel.as_os_str().is_empty() => {
                self.root_dir = Some(e.dir);
                self.target.clone()
            }
            None => return Err("the copy did not start with its root".into()),
            Some(false) => return Err("a file copy has more than one entry".into()),
            Some(true) if rel.as_os_str().is_empty() => {
                return Err("the root came twice".into());
            }
            Some(true) => self.target.join(&rel),
        };
        let shown = if e.path.is_empty() {
            dest.display().to_string()
        } else {
            e.path.clone()
        };
        if let Err(why) = (self.check)(&dest) {
            if e.path.is_empty() {
                return Err(why);
            }
            self.warnings.push(format!("skipped {shown}: {why}"));
            self.skipping = !e.dir;
            return Ok(());
        }
        let existing = std::fs::symlink_metadata(&dest).ok();
        if let Some(m) = &existing {
            if m.is_dir() != e.dir || (m.file_type().is_symlink() && e.dir) {
                let what = if m.is_dir() { "a dir" } else { "not a dir" };
                return Err(format!("{} exists and is {what}", dest.display()));
            }
            if !self.force && (!e.dir || e.path.is_empty()) {
                return Err(format!(
                    "{} exists (use --force to overwrite)",
                    dest.display()
                ));
            }
        }
        if e.dir {
            if existing.is_none() {
                std::fs::create_dir(&dest)
                    .map_err(|err| format!("creating {}: {err}", dest.display()))?;
                set_mode(&dest, 0o700).map_err(|err| err.to_string())?;
            }
            self.dirs.push((dest, e.mode));
            return Ok(());
        }
        let parent = dest.parent().ok_or("no parent dir")?;
        let name = dest
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = parent.join(format!(
            ".{name}.jg-cp-{}.tmp",
            data_encoding::HEXLOWER.encode(&crate::daemon::random_bytes()[..6])
        ));
        let mut o = std::fs::OpenOptions::new();
        o.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
        let f = o
            .open(&tmp)
            .map_err(|err| format!("creating {}: {err}", tmp.display()))?;
        self.current = Some((tokio::fs::File::from_std(f), tmp, dest, e.mode));
        Ok(())
    }

    async fn data(&mut self, d: &[u8]) -> Result<u64, String> {
        if self.skipping {
            return Ok(0);
        }
        let (f, tmp, ..) = self.current.as_mut().ok_or("data outside a file")?;
        f.write_all(d)
            .await
            .map_err(|e| format!("writing {}: {e}", tmp.display()))?;
        self.bytes += d.len() as u64;
        Ok(d.len() as u64)
    }

    async fn eof(&mut self) -> Result<(), String> {
        if std::mem::take(&mut self.skipping) {
            return Ok(());
        }
        let (mut f, tmp, dest, mode) = self.current.take().ok_or("end outside a file")?;
        let done: Result<(), String> = async {
            f.flush().await.map_err(|e| e.to_string())?;
            f.sync_all().await.map_err(|e| e.to_string())?;
            drop(f);
            set_mode(&tmp, mode).map_err(|e| e.to_string())?;
            std::fs::rename(&tmp, &dest).map_err(|e| format!("renaming into place: {e}"))
        }
        .await;
        if let Err(e) = done {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("{}: {e}", dest.display()));
        }
        self.files += 1;
        Ok(())
    }

    /// Applies the dirs' modes (last: a read-only dir would block writes).
    fn finish(&mut self) -> Result<(), String> {
        if self.current.is_some() {
            return Err("the copy ended inside a file".into());
        }
        if self.root_dir.is_none() {
            return Err("the copy sent nothing".into());
        }
        for (d, m) in self.dirs.iter().rev() {
            let _ = set_mode(d, *m);
        }
        Ok(())
    }

    fn abort(&mut self) {
        if let Some((_, tmp, ..)) = self.current.take() {
            let _ = std::fs::remove_file(tmp);
        }
    }

    /// Reads tree frames from `r` until the end of the stream (put, on the
    /// host) or [`TAG_EXIT`] (get, on the client).
    async fn read_all<R: AsyncRead + Unpin>(
        &mut self,
        r: &mut R,
        progress: &mut (dyn FnMut(u64) + Send),
    ) -> Result<(), String> {
        loop {
            let frame = wire::read_frame(r)
                .await
                .map_err(|e| format!("the copy broke off: {e:#}"))?;
            match frame {
                None => return self.finish(),
                Some((TAG_CP_ENTRY, j)) => {
                    let e: Entry = serde_json::from_slice(&j).map_err(|e| e.to_string())?;
                    self.entry(e).await?
                }
                Some((TAG_DATA, d)) => progress(self.data(&d).await?),
                Some((TAG_CP_EOF, _)) => self.eof().await?,
                Some((TAG_STDERR, w)) => self
                    .warnings
                    .push(String::from_utf8_lossy(&w).trim_end().to_string()),
                Some((TAG_EXIT, _)) => return self.finish(),
                Some((TAG_ERROR, w)) => return Err(String::from_utf8_lossy(&w).into_owned()),
                Some((t, _)) => return Err(format!("unknown copy frame {t}")),
            }
        }
    }
}

// ---- host side ---------------------------------------------------------

async fn fail<W: AsyncWrite + Unpin>(w: &mut W, why: String) -> Result<()> {
    wire::write_frame(w, TAG_ERROR, why.as_bytes()).await
}

/// Answers a [`ExecRequest::CopyGet`] or [`ExecRequest::CopyPut`] on an
/// exec stream. `log` gets `Ok(what)` for a copy that starts and
/// `Err(why)` for a refusal.
pub async fn serve<R, W>(
    policy: &HostPolicy,
    req: ExecRequest,
    r: &mut R,
    w: &mut W,
    log: &(dyn Fn(Result<String, String>) + Send + Sync),
) -> Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    match req {
        ExecRequest::CopyGet { path, recursive } => {
            let p = policy.resolve(&path);
            let real = match policy.check(&p) {
                Ok(r) if r.exists() => r,
                Ok(_) => return fail(w, format!("no file {} on the host", p.display())).await,
                Err(why) => {
                    log(Err(why.clone()));
                    return fail(w, why).await;
                }
            };
            log(Ok(format!("cp from {}", real.display())));
            let skip = |abs: &Path, _: &str| policy.check(abs).err();
            let mut warn = Vec::new();
            match send_tree(w, &real, recursive, &skip, &mut warn, &mut |_| {}).await {
                Ok(_) => {
                    for m in warn {
                        wire::write_frame(w, TAG_STDERR, m.as_bytes()).await?;
                    }
                    wire::write_frame(w, TAG_EXIT, &0i32.to_be_bytes()).await
                }
                Err(e) => fail(w, format!("{e:#}")).await,
            }
        }
        ExecRequest::CopyPut {
            path,
            name,
            dir,
            force,
        } => {
            let p = policy.resolve(&path);
            let target = if p.is_dir() {
                match safe_rel(&name) {
                    Ok(n) if n.components().count() == 1 => p.join(n),
                    _ => return fail(w, format!("refused: bad file name {name:?}")).await,
                }
            } else {
                p
            };
            if let Err(why) = policy.check(&target) {
                log(Err(why.clone()));
                return fail(w, why).await;
            }
            if let Ok(m) = std::fs::symlink_metadata(&target) {
                if !force {
                    let why = format!("{} exists (use --force to overwrite)", target.display());
                    return fail(w, why).await;
                }
                if m.is_dir() != dir {
                    let what = if m.is_dir() { "a dir" } else { "not a dir" };
                    return fail(w, format!("{} exists and is {what}", target.display())).await;
                }
            }
            log(Ok(format!("cp to {}", target.display())));
            let ready = Ready {
                target: target.display().to_string(),
            };
            wire::write_frame(w, TAG_CP_READY, &serde_json::to_vec(&ready)?).await?;
            let check = |d: &Path| policy.check(d).map(|_| ());
            let mut tw = TreeWriter::new(target, force, &check);
            match tw.read_all(r, &mut |_| {}).await {
                Ok(()) => {
                    for m in &tw.warnings {
                        wire::write_frame(w, TAG_STDERR, m.as_bytes()).await?;
                    }
                    wire::write_frame(w, TAG_EXIT, &0i32.to_be_bytes()).await
                }
                Err(why) => {
                    tw.abort();
                    fail(w, why).await
                }
            }
        }
        _ => fail(w, "not a copy request".into()).await,
    }
}

// ---- client side -------------------------------------------------------

/// One side of `tunnel cp`: a local path or `machine:path`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Side {
    Local(PathBuf),
    Remote { machine: String, path: String },
}

impl Side {
    /// `machine:path` when a `:` comes before any `/` (as scp); a local
    /// path with a colon is written `./a:b`.
    pub fn parse(s: &str) -> Side {
        match s.split_once(':') {
            Some((m, p)) if !m.is_empty() && !m.contains('/') => Side::Remote {
                machine: m.to_string(),
                path: p.to_string(),
            },
            _ => Side::Local(PathBuf::from(s)),
        }
    }
}

fn base_name(path: &str) -> Option<String> {
    Path::new(path.trim_end_matches('/'))
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| n != "~")
}

fn host_error(conn: &iroh::endpoint::Connection, e: anyhow::Error) -> anyhow::Error {
    match conn.close_reason() {
        Some(c) => anyhow!("{}", crate::client::describe_close(&c)),
        None => e,
    }
}

/// Copies the host's `remote` to the local `dst` (into it when it is a
/// dir).
pub async fn get(
    conn: iroh::endpoint::Connection,
    remote: &str,
    dst: &Path,
    recursive: bool,
    force: bool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<Summary> {
    let mut s = crate::Tunnel::open_on(conn.clone(), crate::StreamKind::Exec)
        .await
        .map_err(|e| host_error(&conn, e))?;
    let req = ExecRequest::CopyGet {
        path: remote.to_string(),
        recursive,
    };
    wire::write_json(&mut s.send, &req).await?;
    s.send.finish()?;
    let mut r = tokio::io::BufReader::new(s.recv);
    let target = if dst.is_dir() {
        let name = base_name(remote)
            .ok_or_else(|| anyhow!("{remote:?} has no file name: give the target's name"))?;
        dst.join(name)
    } else {
        dst.to_path_buf()
    };
    let no_check = |_: &Path| Ok(());
    let mut tw = TreeWriter::new(target.clone(), force, &no_check);
    // The first frame says whether the host knows copies at all.
    let first = wire::read_frame(&mut r)
        .await
        .map_err(|e| host_error(&conn, e))?;
    let res = match first {
        None => Err(crate::portfwd::TOO_OLD.to_string()),
        Some((TAG_ERROR, w)) => Err(String::from_utf8_lossy(&w).into_owned()),
        Some((TAG_CP_ENTRY, j)) => match serde_json::from_slice::<Entry>(&j) {
            Ok(e) => match tw.entry(e).await {
                Ok(()) => tw.read_all(&mut r, progress).await,
                Err(why) => Err(why),
            },
            Err(e) => Err(e.to_string()),
        },
        Some((t, _)) => Err(format!("unexpected frame {t} from the host")),
    };
    if let Err(why) = res {
        tw.abort();
        bail!("{why}");
    }
    Ok(Summary {
        target: target.display().to_string(),
        files: tw.files,
        bytes: tw.bytes,
        warnings: tw.warnings,
    })
}

/// Copies the local `src` to the host's `remote` (into it when it is a
/// dir there).
pub async fn put(
    conn: iroh::endpoint::Connection,
    src: &Path,
    remote: &str,
    recursive: bool,
    force: bool,
    progress: &mut (dyn FnMut(u64) + Send),
) -> Result<Summary> {
    let meta = std::fs::metadata(src).map_err(|e| anyhow!("{}: {e}", src.display()))?;
    if meta.is_dir() && !recursive {
        bail!("{} is a directory (use -r)", src.display());
    }
    let name = std::fs::canonicalize(src)
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .ok_or_else(|| anyhow!("{} has no file name", src.display()))?;
    let mut s = crate::Tunnel::open_on(conn.clone(), crate::StreamKind::Exec)
        .await
        .map_err(|e| host_error(&conn, e))?;
    let req = ExecRequest::CopyPut {
        path: remote.to_string(),
        name,
        dir: meta.is_dir(),
        force,
    };
    wire::write_json(&mut s.send, &req).await?;
    let mut r = tokio::io::BufReader::new(s.recv);
    let target = match wire::read_frame(&mut r)
        .await
        .map_err(|e| host_error(&conn, e))?
    {
        None => bail!("{}", crate::portfwd::TOO_OLD),
        Some((TAG_ERROR, w)) => bail!("{}", String::from_utf8_lossy(&w)),
        Some((TAG_CP_READY, j)) => serde_json::from_slice::<Ready>(&j)?.target,
        Some((t, _)) => bail!("unexpected frame {t} from the host"),
    };
    let mut warnings = Vec::new();
    let none = |_: &Path, _: &str| None;
    let sent = send_tree(&mut s.send, src, recursive, &none, &mut warnings, progress).await;
    let _ = s.send.finish();
    // The host's verdict, also when sending broke (it stopped reading).
    let mut code = None;
    loop {
        match wire::read_frame(&mut r).await {
            Ok(Some((TAG_STDERR, w))) => {
                warnings.push(String::from_utf8_lossy(&w).trim_end().to_string())
            }
            Ok(Some((TAG_EXIT, _))) => {
                code = Some(Ok(()));
                break;
            }
            Ok(Some((TAG_ERROR, w))) => {
                code = Some(Err(String::from_utf8_lossy(&w).into_owned()));
                break;
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(e) => {
                code = Some(Err(format!("{:#}", host_error(&conn, e))));
                break;
            }
        }
    }
    match (code, sent) {
        (Some(Err(why)), _) => bail!("{why}"),
        (_, Err(e)) => Err(e),
        (None, Ok(_)) => bail!("the host did not confirm the copy"),
        (Some(Ok(())), Ok((files, bytes))) => Ok(Summary {
            target,
            files,
            bytes,
            warnings,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sides_parse_like_scp() {
        assert_eq!(
            Side::parse("box:/etc/x"),
            Side::Remote {
                machine: "box".into(),
                path: "/etc/x".into()
            }
        );
        assert_eq!(
            Side::parse("box:"),
            Side::Remote {
                machine: "box".into(),
                path: "".into()
            }
        );
        assert_eq!(Side::parse("./a:b"), Side::Local("./a:b".into()));
        assert_eq!(Side::parse("/tmp/a:b"), Side::Local("/tmp/a:b".into()));
        assert_eq!(Side::parse("plain"), Side::Local("plain".into()));
        assert!(safe_rel("a/../b").is_err());
        assert!(safe_rel("/abs").is_err());
        assert!(safe_rel("a/b").is_ok());
    }
}

//! `attach --remote`: files dropped onto a pane.
//!
//! In remote attach the client runs on this machine and the panes run on the
//! server. A terminal turns a file drop into a bracketed paste of the LOCAL
//! path, which means nothing to a program on the server. When one complete
//! bracketed paste names nothing but existing local files, each file is
//! uploaded over the attach's SSH transport (managed options and control
//! master) into a private server directory, and the paste is rewritten to the
//! server paths, quoted in the style the terminal used. Anything else, and any
//! failure, forwards the original bytes unchanged: user input is never dropped.
//!
//! The rewrite runs on the stdin reader thread, so bytes typed after the drop
//! stay queued behind it and reach the pane after the rewritten paste, while
//! the client loop keeps drawing.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const PASTE_START: &[u8] = b"\x1b[200~";
const PASTE_END: &[u8] = b"\x1b[201~";
/// Largest file uploaded; a bigger one leaves the paste unchanged.
pub(crate) const MAX_DROP_FILE_BYTES: u64 = 50 * 1024 * 1024;
/// Most files one drop uploads.
const MAX_DROP_FILES: usize = 32;
/// Time allowed for the whole drop (directory setup and every upload).
const DROP_UPLOAD_TIMEOUT: Duration = Duration::from_secs(30);
/// Longest server file name kept from the local base name.
const MAX_REMOTE_BASENAME: usize = 80;

/// How the terminal wrote one dropped path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DropQuote {
    /// `/tmp/x.png`
    Plain,
    /// `/tmp/my\ file.png`
    Escaped,
    /// `'/tmp/my file.png'`
    Single,
    /// `"/tmp/my file.png"`
    Double,
    /// `file:///tmp/my%20file.png`
    Uri,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DropPath {
    pub(crate) quote: DropQuote,
    pub(crate) path: PathBuf,
}

/// A paste that reads as a list of absolute paths, with the whitespace
/// around them kept verbatim: `separators` has one more entry than `paths`
/// (leading, between each pair, trailing).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DropPayload {
    pub(crate) paths: Vec<DropPath>,
    pub(crate) separators: Vec<String>,
}

fn is_separator(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\r')
}

/// Parse a paste as dropped paths. `None` when any part is not an absolute
/// path in one of the forms terminals send.
pub(crate) fn parse_drop_payload(text: &str) -> Option<DropPayload> {
    let mut paths = Vec::new();
    let mut separators = Vec::new();
    let mut rest = text;
    loop {
        let token_start = rest
            .find(|ch: char| !is_separator(ch))
            .unwrap_or(rest.len());
        separators.push(rest[..token_start].to_owned());
        rest = &rest[token_start..];
        if rest.is_empty() {
            break;
        }
        let (path, consumed) = parse_token(rest)?;
        if !path.path.is_absolute() {
            return None;
        }
        paths.push(path);
        rest = &rest[consumed..];
        if paths.len() > MAX_DROP_FILES {
            return None;
        }
    }
    (!paths.is_empty()).then_some(DropPayload { paths, separators })
}

/// One path at the start of `text`; returns it and the bytes it used. The
/// token must end at a separator or the end of the text.
fn parse_token(text: &str) -> Option<(DropPath, usize)> {
    let ends_cleanly = |end: usize| text[end..].chars().next().is_none_or(is_separator);
    if let Some(body) = text.strip_prefix('\'') {
        let close = body.find('\'')?;
        let end = 1 + close + 1;
        ends_cleanly(end).then(|| {
            (
                DropPath {
                    quote: DropQuote::Single,
                    path: PathBuf::from(&body[..close]),
                },
                end,
            )
        })
    } else if let Some(body) = text.strip_prefix('"') {
        let mut path = String::new();
        let mut chars = body.char_indices();
        while let Some((index, ch)) = chars.next() {
            match ch {
                '"' => {
                    let end = 1 + index + 1;
                    return ends_cleanly(end).then(|| {
                        (
                            DropPath {
                                quote: DropQuote::Double,
                                path: PathBuf::from(path),
                            },
                            end,
                        )
                    });
                }
                '\\' => {
                    let (_, next) = chars.next()?;
                    if !matches!(next, '"' | '\\' | '$' | '`') {
                        path.push('\\');
                    }
                    path.push(next);
                }
                other => path.push(other),
            }
        }
        None
    } else {
        let end = text.find(unescaped_separator()).unwrap_or(text.len());
        let raw = &text[..end];
        if let Some(uri) = raw.strip_prefix("file://") {
            return Some((
                DropPath {
                    quote: DropQuote::Uri,
                    path: file_uri_path(uri)?,
                },
                end,
            ));
        }
        let (path, escaped) = unescape_plain(raw)?;
        Some((
            DropPath {
                quote: if escaped {
                    DropQuote::Escaped
                } else {
                    DropQuote::Plain
                },
                path: PathBuf::from(path),
            },
            end,
        ))
    }
}

/// `find` pattern: the first separator not escaped by a backslash.
fn unescaped_separator() -> impl FnMut(char) -> bool {
    let mut escaped = false;
    move |ch: char| {
        if escaped {
            escaped = false;
            return false;
        }
        if ch == '\\' {
            escaped = true;
            return false;
        }
        is_separator(ch)
    }
}

/// A backslash-escaped word; `None` when it holds an unescaped quote (then
/// it is shell text, not a dropped path). The flag says whether it had escapes.
fn unescape_plain(raw: &str) -> Option<(String, bool)> {
    let mut path = String::with_capacity(raw.len());
    let mut escaped = false;
    let mut chars = raw.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                escaped = true;
                match chars.next() {
                    Some(next) => path.push(next),
                    None => path.push(ch),
                }
            }
            '\'' | '"' => return None,
            other => path.push(other),
        }
    }
    Some((path, escaped))
}

/// Path of a `file://` URI after the scheme: an empty host, `localhost` or
/// this machine's name, then a %-encoded absolute path.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let slash = uri.find('/')?;
    let host = &uri[..slash];
    if !(host.is_empty() || host.eq_ignore_ascii_case("localhost") || is_local_hostname(host)) {
        return None;
    }
    let bytes = percent_decode(&uri[slash..])?;
    use std::os::unix::ffi::OsStrExt;
    Some(PathBuf::from(std::ffi::OsStr::from_bytes(&bytes)))
}

fn is_local_hostname(host: &str) -> bool {
    let mut buffer = [0u8; 256];
    // SAFETY: the buffer is valid for its whole length; gethostname writes at
    // most that many bytes.
    let status = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if status != 0 {
        return false;
    }
    let len = buffer
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(buffer.len());
    std::str::from_utf8(&buffer[..len]).is_ok_and(|name| name.eq_ignore_ascii_case(host))
}

fn percent_decode(text: &str) -> Option<Vec<u8>> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = text.get(index + 1..index + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    Some(out)
}

/// Write `remote` (a path of safe characters) the way `quote` wrote the
/// original.
fn render_path(quote: DropQuote, remote: &str) -> String {
    match quote {
        DropQuote::Plain | DropQuote::Escaped => remote.to_owned(),
        DropQuote::Single => format!("'{remote}'"),
        DropQuote::Double => format!("\"{remote}\""),
        DropQuote::Uri => format!("file://{remote}"),
    }
}

/// The paste text with each path replaced by its server path.
pub(crate) fn render_payload(payload: &DropPayload, remote_paths: &[String]) -> String {
    let mut text = payload.separators[0].clone();
    for ((path, remote), separator) in payload
        .paths
        .iter()
        .zip(remote_paths)
        .zip(&payload.separators[1..])
    {
        text.push_str(&render_path(path.quote, remote));
        text.push_str(separator);
    }
    text
}

/// A server file name from a local base name: only `[A-Za-z0-9._-]`, never
/// hidden, at most `MAX_REMOTE_BASENAME` characters. Keeping the name free of
/// shell and quoting characters keeps every rewrite style trivially valid.
pub(crate) fn safe_basename(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut safe: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-') {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if safe.starts_with('.') {
        safe.replace_range(..1, "_");
    }
    if safe.is_empty() {
        safe.push_str("file");
    }
    if safe.len() > MAX_REMOTE_BASENAME {
        // Keep the extension: it tells the server program what the file is.
        let cut = safe.len() - MAX_REMOTE_BASENAME;
        safe.replace_range(..cut, "");
    }
    safe
}

/// Whether `dir` (from the server) is an absolute path of safe characters.
fn safe_remote_dir(dir: &str) -> bool {
    dir.starts_with('/')
        && !dir.contains("..")
        && dir
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '/' | '.' | '_' | '-'))
}

/// Moves dropped files to the server.
pub(crate) trait DropUploader {
    /// Create (mode 0700) and clean the server drop directory; return it.
    fn prepare(&mut self, deadline: Instant) -> io::Result<String>;
    /// Copy `local` to `remote` on the server.
    fn upload(&mut self, local: &Path, remote: &str, deadline: Instant) -> io::Result<()>;
}

/// What the client shell is told about a drop upload. The stdin reader sends
/// these on the client loop's event queue, so the shell can show a toast
/// while the upload blocks the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DropUploadEvent {
    /// Uploading began; the shell shows progress only if it is still going
    /// after a moment. `label` names the file (or "3 files").
    Started { label: String },
    /// The upload finished and the paste was rewritten.
    Finished,
    /// Nothing was uploaded; the local paste was forwarded. `reason` reads
    /// as a short sentence fragment, e.g. "x.png is 73 MB (max 50 MB)".
    Failed { reason: String },
}

/// Base name of `path` for user-facing text.
fn display_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// What became of a paste.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum DropRewrite {
    /// Not a drop of local files: forward it unchanged.
    NotADrop,
    /// The uploaded files' paste.
    Rewritten(Vec<u8>),
    /// A drop that could not be uploaded: forward it unchanged, report why.
    Failed(String),
}

fn unique_prefix() -> String {
    use std::io::Read as _;
    let mut bytes = [0u8; 6];
    if std::fs::File::open("/dev/urandom")
        .and_then(|mut file| file.read_exact(&mut bytes))
        .is_err()
    {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        bytes.copy_from_slice(&nanos.to_le_bytes()[..6]);
    }
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Rewrite `data` when it is one bracketed paste of existing local files.
#[cfg(test)]
fn rewrite_drop(data: &[u8], uploader: &mut dyn DropUploader) -> DropRewrite {
    rewrite_drop_with(data, uploader, &mut |_| {})
}

/// Rewrite `data` when it is one bracketed paste of existing local files,
/// reporting `Started` to `notify` once an upload begins.
fn rewrite_drop_with(
    data: &[u8],
    uploader: &mut dyn DropUploader,
    notify: &mut dyn FnMut(DropUploadEvent),
) -> DropRewrite {
    let Some(text) = crate::raw_input::complete_text_bracketed_paste(data) else {
        return DropRewrite::NotADrop;
    };
    let Some(payload) = parse_drop_payload(text) else {
        return DropRewrite::NotADrop;
    };
    let mut sizes = Vec::with_capacity(payload.paths.len());
    for dropped in &payload.paths {
        match std::fs::metadata(&dropped.path) {
            Ok(metadata) if metadata.is_file() => sizes.push(metadata.len()),
            _ => return DropRewrite::NotADrop,
        }
    }
    if let Some((dropped, size)) = payload
        .paths
        .iter()
        .zip(&sizes)
        .find(|(_, size)| **size > MAX_DROP_FILE_BYTES)
    {
        return DropRewrite::Failed(format!(
            "{} is {} MB (max {} MB)",
            display_name(&dropped.path),
            size.div_ceil(1024 * 1024),
            MAX_DROP_FILE_BYTES / (1024 * 1024)
        ));
    }
    notify(DropUploadEvent::Started {
        label: match payload.paths.as_slice() {
            [only] => display_name(&only.path),
            many => format!("{} files", many.len()),
        },
    });
    let deadline = Instant::now() + DROP_UPLOAD_TIMEOUT;
    let dir = match uploader.prepare(deadline) {
        Ok(dir) if safe_remote_dir(&dir) => dir,
        Ok(dir) => return DropRewrite::Failed(format!("unusable server directory {dir:?}")),
        Err(err) => return DropRewrite::Failed(format!("server drop directory: {err}")),
    };
    let mut remote_paths = Vec::with_capacity(payload.paths.len());
    for dropped in &payload.paths {
        if Instant::now() >= deadline {
            return DropRewrite::Failed("upload timed out".into());
        }
        let remote = format!("{dir}/{}-{}", unique_prefix(), safe_basename(&dropped.path));
        if let Err(err) = uploader.upload(&dropped.path, &remote, deadline) {
            return DropRewrite::Failed(format!("{}: {err}", display_name(&dropped.path)));
        }
        remote_paths.push(remote);
    }
    let mut out = PASTE_START.to_vec();
    out.extend_from_slice(render_payload(&payload, &remote_paths).as_bytes());
    out.extend_from_slice(PASTE_END);
    DropRewrite::Rewritten(out)
}

/// Server script: make the private drop directory, delete files older than
/// a day, print the directory.
pub(super) const PREPARE_DROP_DIR_SCRIPT: &str = r#"d="${XDG_RUNTIME_DIR:-/tmp}/jonggrang-drop-$(id -u)"
mkdir -p "$d" && chmod 700 "$d" && [ -O "$d" ] && [ ! -L "$d" ] || exit 1
find "$d" -type f -mmin +1440 -exec rm -f {} + 2>/dev/null
printf '%s\n' "$d"
"#;

/// The uploader for the running remote attach: the attach's SSH target over
/// its managed options (so the control master is reused).
struct SshDropUploader {
    ssh: super::attach::RemoteSsh,
}

impl DropUploader for SshDropUploader {
    fn prepare(&mut self, deadline: Instant) -> io::Result<String> {
        let output = self
            .ssh
            .drop_dir_output(PREPARE_DROP_DIR_SCRIPT, deadline)?;
        if !output.status.success() {
            return Err(io::Error::other(format!(
                "server could not create the drop directory ({})",
                output.status
            )));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        stdout
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other("server printed no drop directory"))
    }

    fn upload(&mut self, local: &Path, remote: &str, deadline: Instant) -> io::Result<()> {
        self.ssh.upload_file(local, remote, deadline)
    }
}

/// Env var the `attach --remote` parent sets for its client child when the
/// attach goes over jonggrang's tunnel: the ssh-compatible program (argv
/// as JSON). Drops then go through it as daemon requests (no host shell),
/// so a `control` device may drop files.
pub(crate) const REMOTE_TUNNEL_PROGRAM_ENV_VAR: &str = "CANDI_REMOTE_TUNNEL_PROGRAM";

/// The pseudo-command the tunnel shim maps to the daemon's drop requests.
const TUNNEL_DROP_COMMAND: &str = "jonggrang-drop";

/// The uploader for a remote attach over the tunnel: `<shim> -T <target>
/// 'jonggrang-drop dir'` and `'jonggrang-drop put <path>'`, which the host
/// daemon handles itself (0700 dir, 0600 new files, nothing outside it).
pub(crate) struct TunnelDropUploader {
    pub(crate) program: Vec<String>,
    pub(crate) target: String,
}

impl TunnelDropUploader {
    fn command(&self, remote: &str) -> std::process::Command {
        let mut c = std::process::Command::new(&self.program[0]);
        c.args(&self.program[1..])
            .arg("-T")
            .arg(&self.target)
            .arg(remote)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        c
    }

    fn run(
        &self,
        remote: &str,
        stdin: std::process::Stdio,
        deadline: Instant,
    ) -> io::Result<std::process::Output> {
        let child = self.command(remote).stdin(stdin).spawn()?;
        super::process::wait_with_output_timeout(
            child,
            None,
            deadline.saturating_duration_since(Instant::now()),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }
}

fn tunnel_failure(context: &str, output: &std::process::Output) -> io::Error {
    let err = String::from_utf8_lossy(&output.stderr);
    let line = err
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("");
    io::Error::other(format!("{context} ({}): {line}", output.status))
}

impl DropUploader for TunnelDropUploader {
    fn prepare(&mut self, deadline: Instant) -> io::Result<String> {
        let output = self.run(
            &format!("{TUNNEL_DROP_COMMAND} dir"),
            std::process::Stdio::null(),
            deadline,
        )?;
        if !output.status.success() {
            return Err(tunnel_failure(
                "server could not create the drop directory",
                &output,
            ));
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .rev()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| io::Error::other("server printed no drop directory"))
    }

    fn upload(&mut self, local: &Path, remote: &str, deadline: Instant) -> io::Result<()> {
        let file = std::fs::File::open(local)?;
        let output = self.run(
            &format!("{TUNNEL_DROP_COMMAND} put '{remote}'"),
            std::process::Stdio::from(file),
            deadline,
        )?;
        if output.status.success() {
            Ok(())
        } else {
            Err(tunnel_failure("upload failed", &output))
        }
    }
}

/// The tunnel program from [`REMOTE_TUNNEL_PROGRAM_ENV_VAR`], if any.
fn tunnel_program() -> Option<Vec<String>> {
    let raw = std::env::var(REMOTE_TUNNEL_PROGRAM_ENV_VAR).ok()?;
    serde_json::from_str::<Vec<String>>(&raw)
        .ok()
        .filter(|p| !p.is_empty())
}

/// `(target, session)` of the remote attach this client process serves.
fn remote_identity() -> Option<&'static (String, String)> {
    static IDENTITY: OnceLock<Option<(String, String)>> = OnceLock::new();
    IDENTITY
        .get_or_init(|| {
            let raw = std::env::var(super::REMOTE_PREFERENCES_ENV_VAR).ok()?;
            serde_json::from_str::<(String, String)>(&raw).ok()
        })
        .as_ref()
}

/// Whether this client process uploads dropped files itself: an
/// `attach --remote` client. The client loop then keeps its image file-drop
/// bridge off, so a dropped image is not sent a second time.
pub(crate) fn drop_upload_active() -> bool {
    remote_identity().is_some()
}

/// Upload a drop through `uploader` and return the bytes to forward: the
/// rewritten paste, or `data` unchanged. Every upload that starts ends with
/// `Finished` or `Failed` sent to `notify`; a drop refused before uploading
/// (file too big) sends only `Failed`.
pub(crate) fn upload_drop(
    data: Vec<u8>,
    uploader: &mut dyn DropUploader,
    notify: &mut dyn FnMut(DropUploadEvent),
) -> Vec<u8> {
    match rewrite_drop_with(&data, uploader, notify) {
        DropRewrite::NotADrop => data,
        DropRewrite::Rewritten(rewritten) => {
            tracing::info!("uploaded dropped files to the remote server");
            notify(DropUploadEvent::Finished);
            rewritten
        }
        DropRewrite::Failed(reason) => {
            tracing::warn!(%reason, "dropped files were not uploaded; pasting the local paths");
            notify(DropUploadEvent::Failed { reason });
            data
        }
    }
}

/// Stdin reader hook: in a remote attach client, upload a drop of local
/// files and return the rewritten paste; otherwise (or on failure) return
/// `data` unchanged. Progress and failures go to `notify` for the shell.
pub(crate) fn rewrite_remote_drop(
    data: Vec<u8>,
    notify: &mut dyn FnMut(DropUploadEvent),
) -> Vec<u8> {
    if !data.starts_with(PASTE_START) {
        return data;
    }
    let Some((target, session)) = remote_identity() else {
        return data;
    };
    type Shared = Arc<Mutex<Box<dyn DropUploader + Send>>>;
    static UPLOADER: OnceLock<Shared> = OnceLock::new();
    let uploader = UPLOADER.get_or_init(|| {
        let up: Box<dyn DropUploader + Send> = match tunnel_program() {
            Some(program) => Box::new(TunnelDropUploader {
                program,
                target: target.clone(),
            }),
            None => Box::new(SshDropUploader {
                ssh: super::attach::RemoteSsh::for_drop_upload(target.clone(), session.clone()),
            }),
        };
        Arc::new(Mutex::new(up))
    });
    let Ok(mut uploader) = uploader.lock() else {
        return data;
    };
    upload_drop(data, &mut **uploader, notify)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paste(text: &str) -> Vec<u8> {
        [PASTE_START, text.as_bytes(), PASTE_END].concat()
    }

    fn paths(payload: &DropPayload) -> Vec<(DropQuote, String)> {
        payload
            .paths
            .iter()
            .map(|path| (path.quote, path.path.display().to_string()))
            .collect()
    }

    #[test]
    fn parses_every_form_terminals_send() {
        for (text, quote, path) in [
            ("/tmp/x.png", DropQuote::Plain, "/tmp/x.png"),
            ("'/tmp/my file.png'", DropQuote::Single, "/tmp/my file.png"),
            (
                "\"/tmp/my file.png\"",
                DropQuote::Double,
                "/tmp/my file.png",
            ),
            (
                "\"/tmp/a \\\"b\\\".png\"",
                DropQuote::Double,
                "/tmp/a \"b\".png",
            ),
            ("/tmp/my\\ file.png", DropQuote::Escaped, "/tmp/my file.png"),
            (
                "/tmp/it\\'s\\ here.png",
                DropQuote::Escaped,
                "/tmp/it's here.png",
            ),
            (
                "file:///tmp/my%20file.png",
                DropQuote::Uri,
                "/tmp/my file.png",
            ),
            (
                "file://localhost/tmp/x%2Ey.png",
                DropQuote::Uri,
                "/tmp/x.y.png",
            ),
        ] {
            let payload = parse_drop_payload(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(paths(&payload), vec![(quote, path.to_owned())], "{text}");
        }
    }

    #[test]
    fn parses_several_paths_and_keeps_separators() {
        let payload = parse_drop_payload("'/a b.png' /c\\ d.txt\nfile:///e.pdf ").unwrap();
        assert_eq!(
            paths(&payload),
            vec![
                (DropQuote::Single, "/a b.png".into()),
                (DropQuote::Escaped, "/c d.txt".into()),
                (DropQuote::Uri, "/e.pdf".into()),
            ]
        );
        assert_eq!(payload.separators, ["", " ", "\n", " "]);
    }

    #[test]
    fn ordinary_text_is_not_a_drop() {
        for text in [
            "",
            "   ",
            "hello world",
            "relative/path.png",
            "/tmp/x.png and some words",
            "'/tmp/unterminated",
            "\"/tmp/unterminated",
            "'/tmp/a'b",
            "it's /tmp/x",
            "file://otherhost.invalid/tmp/x.png",
            "file:///tmp/bad%zz.png",
            "https://example.com/x.png",
        ] {
            assert_eq!(parse_drop_payload(text), None, "{text:?}");
        }
    }

    #[test]
    fn rewrite_keeps_each_quote_style() {
        let payload =
            parse_drop_payload("'/a b.png' \"/c.png\" /d\\ e.png /f.png file:///g%20h.png\n")
                .unwrap();
        let remote: Vec<String> = (1..=5).map(|n| format!("/run/user/1/d/{n}.png")).collect();
        assert_eq!(
            render_payload(&payload, &remote),
            "'/run/user/1/d/1.png' \"/run/user/1/d/2.png\" /run/user/1/d/3.png \
             /run/user/1/d/4.png file:///run/user/1/d/5.png\n"
        );
    }

    #[test]
    fn safe_basenames() {
        assert_eq!(
            safe_basename(Path::new("/tmp/my file (1).png")),
            "my_file__1_.png"
        );
        assert_eq!(safe_basename(Path::new("/tmp/.hidden")), "_hidden");
        assert_eq!(safe_basename(Path::new("/tmp/fötö.jpg")), "f_t_.jpg");
        let long = format!("/tmp/{}.png", "a".repeat(200));
        let safe = safe_basename(Path::new(&long));
        assert_eq!(safe.len(), MAX_REMOTE_BASENAME);
        assert!(safe.ends_with(".png"));
    }

    /// Records uploads instead of using SSH.
    #[derive(Default)]
    struct FakeUploader {
        dir: String,
        fail_prepare: bool,
        fail_upload: bool,
        uploads: Vec<(PathBuf, String)>,
    }

    impl DropUploader for FakeUploader {
        fn prepare(&mut self, _deadline: Instant) -> io::Result<String> {
            if self.fail_prepare {
                return Err(io::Error::other("no ssh"));
            }
            Ok(self.dir.clone())
        }

        fn upload(&mut self, local: &Path, remote: &str, _deadline: Instant) -> io::Result<()> {
            if self.fail_upload {
                return Err(io::Error::other("broken pipe"));
            }
            self.uploads.push((local.to_path_buf(), remote.to_owned()));
            Ok(())
        }
    }

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(tag: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "candi-drop-{tag}-{}-{}",
                std::process::id(),
                unique_prefix()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn file(&self, name: &str, len: u64) -> PathBuf {
            let path = self.0.join(name);
            let file = std::fs::File::create(&path).unwrap();
            file.set_len(len).unwrap();
            path
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn uploader() -> FakeUploader {
        FakeUploader {
            dir: "/run/user/1000/jonggrang-drop-1000".into(),
            ..FakeUploader::default()
        }
    }

    #[test]
    fn existing_files_are_uploaded_and_the_paste_rewritten() {
        let scratch = Scratch::new("ok");
        let image = scratch.file("shot one.png", 10);
        let notes = scratch.file("notes.txt", 3);
        let text = format!(
            "'{}' {} ",
            image.display(),
            notes.display().to_string().replace(' ', "\\ ")
        );
        let mut fake = uploader();
        let DropRewrite::Rewritten(out) = rewrite_drop(&paste(&text), &mut fake) else {
            panic!("expected a rewrite");
        };
        assert_eq!(fake.uploads.len(), 2);
        assert_eq!(fake.uploads[0].0, image);
        assert_eq!(fake.uploads[1].0, notes);
        let remote_image = &fake.uploads[0].1;
        let remote_notes = &fake.uploads[1].1;
        assert!(remote_image.starts_with("/run/user/1000/jonggrang-drop-1000/"));
        assert!(remote_image.ends_with("-shot_one.png"), "{remote_image}");
        assert_eq!(out, paste(&format!("'{remote_image}' {remote_notes} ")));
    }

    // A pasted bare image path, with or without the trailing space terminals
    // add on a drop, is a drop: uploaded, and the paste names the server file.
    #[test]
    fn a_bare_image_path_is_a_drop_with_or_without_a_trailing_space() {
        let scratch = Scratch::new("bare");
        let image = scratch.file("shot.png", 10);
        for trailing in ["", " "] {
            let mut fake = uploader();
            let text = format!("{}{trailing}", image.display());
            let DropRewrite::Rewritten(out) = rewrite_drop(&paste(&text), &mut fake) else {
                panic!("expected a rewrite for {text:?}");
            };
            assert_eq!(fake.uploads.len(), 1);
            let remote = &fake.uploads[0].1;
            assert!(remote.ends_with("-shot.png"), "{remote}");
            assert_eq!(out, paste(&format!("{remote}{trailing}")));
        }
    }

    #[test]
    fn non_drops_pass_through_untouched() {
        let mut fake = uploader();
        for data in [
            paste("hello world"),
            paste("/definitely/not/here.png"),
            paste(""),
            b"/tmp/not-bracketed".to_vec(),
            [paste("/tmp"), b"x".to_vec()].concat(),
        ] {
            assert_eq!(
                rewrite_drop(&data, &mut fake),
                DropRewrite::NotADrop,
                "{data:?}"
            );
        }
        // A directory is not a file.
        let scratch = Scratch::new("dir");
        assert_eq!(
            rewrite_drop(&paste(&scratch.0.display().to_string()), &mut fake),
            DropRewrite::NotADrop
        );
        // One missing file among existing ones: not a drop either.
        let real = scratch.file("a.png", 1);
        assert_eq!(
            rewrite_drop(
                &paste(&format!("{} /no/such.png", real.display())),
                &mut fake
            ),
            DropRewrite::NotADrop
        );
        assert!(fake.uploads.is_empty());
    }

    #[test]
    fn files_over_the_cap_are_not_uploaded() {
        let scratch = Scratch::new("cap");
        let ok = scratch.file("ok.bin", MAX_DROP_FILE_BYTES);
        let big = scratch.file("big.bin", MAX_DROP_FILE_BYTES + 1);
        let mut fake = uploader();
        let result = rewrite_drop(
            &paste(&format!("{} {}", ok.display(), big.display())),
            &mut fake,
        );
        assert!(matches!(result, DropRewrite::Failed(ref reason) if reason.contains("50 MB")));
        assert!(fake.uploads.is_empty());
        assert!(matches!(
            rewrite_drop(&paste(&ok.display().to_string()), &mut fake),
            DropRewrite::Rewritten(_)
        ));
    }

    #[test]
    fn upload_failures_keep_the_original_paste() {
        let scratch = Scratch::new("fail");
        let file = scratch.file("x.png", 4);
        let data = paste(&file.display().to_string());
        let mut fake = FakeUploader {
            fail_prepare: true,
            ..uploader()
        };
        assert!(matches!(
            rewrite_drop(&data, &mut fake),
            DropRewrite::Failed(_)
        ));
        let mut fake = FakeUploader {
            fail_upload: true,
            ..uploader()
        };
        assert!(matches!(
            rewrite_drop(&data, &mut fake),
            DropRewrite::Failed(_)
        ));
        let mut fake = FakeUploader {
            dir: "relative; rm -rf /".into(),
            ..uploader()
        };
        assert!(matches!(
            rewrite_drop(&data, &mut fake),
            DropRewrite::Failed(_)
        ));
    }

    fn upload_events(data: Vec<u8>, fake: &mut FakeUploader) -> (Vec<u8>, Vec<DropUploadEvent>) {
        let mut events = Vec::new();
        let out = upload_drop(data, fake, &mut |event| events.push(event));
        (out, events)
    }

    #[test]
    fn failed_uploads_tell_the_shell_why() {
        let scratch = Scratch::new("notify-fail");
        let file = scratch.file("x.png", 4);
        let data = paste(&file.display().to_string());
        let mut fake = FakeUploader {
            fail_upload: true,
            ..uploader()
        };
        let (out, events) = upload_events(data.clone(), &mut fake);
        assert_eq!(out, data, "the local paste is forwarded");
        assert_eq!(
            events,
            [
                DropUploadEvent::Started {
                    label: "x.png".into()
                },
                DropUploadEvent::Failed {
                    reason: "x.png: broken pipe".into()
                },
            ]
        );

        let big = scratch.file("big.png", MAX_DROP_FILE_BYTES + 3 * 1024 * 1024);
        let data = paste(&big.display().to_string());
        let (out, events) = upload_events(data.clone(), &mut uploader());
        assert_eq!(out, data);
        assert_eq!(
            events,
            [DropUploadEvent::Failed {
                reason: "big.png is 53 MB (max 50 MB)".into()
            }],
            "an oversized drop fails before any upload starts"
        );
    }

    #[test]
    fn successful_uploads_start_then_finish_and_non_drops_say_nothing() {
        let scratch = Scratch::new("notify-ok");
        let a = scratch.file("a.png", 1);
        let b = scratch.file("b.png", 1);
        let (out, events) = upload_events(
            paste(&format!("{} {}", a.display(), b.display())),
            &mut uploader(),
        );
        assert_ne!(out, paste(&format!("{} {}", a.display(), b.display())));
        assert_eq!(
            events,
            [
                DropUploadEvent::Started {
                    label: "2 files".into()
                },
                DropUploadEvent::Finished,
            ]
        );
        let (out, events) = upload_events(paste("hello"), &mut uploader());
        assert_eq!(out, paste("hello"));
        assert!(events.is_empty());
    }

    #[test]
    fn prepare_script_makes_a_private_directory_and_prints_it() {
        let scratch = Scratch::new("script");
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(PREPARE_DROP_DIR_SCRIPT)
            .env("XDG_RUNTIME_DIR", &scratch.0)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let dir = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        assert!(dir.starts_with(&scratch.0.display().to_string()));
        assert!(safe_remote_dir(&dir), "{dir}");
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }

    /// Over the tunnel the uploader runs the shim with the
    /// `jonggrang-drop` pseudo-commands (a script stands in for it).
    #[test]
    fn tunnel_uploader_speaks_the_drop_pseudo_commands() {
        let d = std::env::temp_dir().join(format!("candi-tunnel-drop-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let out = d.join("got");
        let log = d.join("log");
        let script = format!(
            "echo \"$1 $2 $3\" >> '{log}'; case \"$3\" in 'jonggrang-drop dir') echo /run/drop;; 'jonggrang-drop put '*) cat > '{out}';; *) echo nope >&2; exit 255;; esac",
            log = log.display(),
            out = out.display()
        );
        let mut up = TunnelDropUploader {
            program: vec!["sh".into(), "-c".into(), script, "shim".into()],
            target: "box".into(),
        };
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        assert_eq!(up.prepare(deadline).unwrap(), "/run/drop");
        let local = d.join("x.png");
        std::fs::write(&local, b"PNG").unwrap();
        up.upload(&local, "/run/drop/ab-x.png", deadline).unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), b"PNG");
        assert_eq!(
            std::fs::read_to_string(&log).unwrap(),
            "-T box jonggrang-drop dir\n-T box jonggrang-drop put '/run/drop/ab-x.png'\n"
        );
        up.program = vec![
            "sh".into(),
            "-c".into(),
            "echo refused >&2; exit 255".into(),
        ];
        let err = up.prepare(deadline).unwrap_err().to_string();
        assert!(err.contains("refused"), "{err}");
        let _ = std::fs::remove_dir_all(&d);
    }
}

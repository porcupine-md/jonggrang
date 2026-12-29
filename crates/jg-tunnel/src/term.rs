//! The term stream's host side (unix): a command (`jonggrang attach`) in a
//! pty, its screen bytes down as [`wire::TAG_DATA`] frames, keyboard bytes
//! and [`wire::TAG_RESIZE`] frames up, and [`wire::TAG_EXIT`] when it ends.
//! The client finishing its side (or the connection closing) hangs the
//! command up (SIGHUP to its process group, SIGKILL 3 s later): a candi
//! client detaches, the session's server stays.

use std::ffi::OsString;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::time::Duration;

use anyhow::Result;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use crate::wire::{self, TermRequest};

/// `$TERM` when the request names none.
pub const DEFAULT_TERM: &str = "xterm-256color";
/// How long a hung-up command may take before it is killed.
const HANGUP_GRACE: Duration = Duration::from_secs(3);
/// How long output still drains after the command exited (a process it
/// left behind may hold the pty open).
const DRAIN: Duration = Duration::from_millis(500);

/// A session name `attach --session` may get: no option, no path.
pub fn valid_session(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A `$TERM` value: a terminfo name.
pub fn valid_term(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+'))
}

/// Checks a request: `Err` is the refusal the client sees.
pub fn check_request(req: &TermRequest) -> Result<(), String> {
    if req.cols == 0 || req.rows == 0 {
        return Err("the terminal size must be at least 1x1".into());
    }
    if let Some(s) = req.session.as_deref().filter(|s| !valid_session(s)) {
        return Err(format!("{s:?} is not a candi session name"));
    }
    if let Some(t) = req.term.as_deref().filter(|t| !valid_term(t)) {
        return Err(format!("{t:?} is not a terminal type"));
    }
    Ok(())
}

fn winsize(cols: u16, rows: u16) -> libc::winsize {
    libc::winsize {
        ws_row: rows,
        ws_col: cols,
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn cloexec(fd: RawFd) {
    // SAFETY: fcntl on a descriptor this process owns.
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
    }
}

/// A new pty of this size: (master, slave).
fn open_pty(cols: u16, rows: u16) -> std::io::Result<(OwnedFd, OwnedFd)> {
    let (mut m, mut s): (libc::c_int, libc::c_int) = (-1, -1);
    let mut ws = winsize(cols, rows);
    // SAFETY: out-pointers to locals; a null name and termios are allowed.
    let r = unsafe {
        libc::openpty(
            &mut m,
            &mut s,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            // `*const` on Linux, `*mut` on macOS.
            std::ptr::addr_of_mut!(ws) as _,
        )
    };
    if r != 0 {
        return Err(std::io::Error::last_os_error());
    }
    cloexec(m);
    cloexec(s);
    // SAFETY: openpty returned two fresh descriptors we now own.
    Ok(unsafe { (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s)) })
}

fn set_size(fd: RawFd, cols: u16, rows: u16) {
    let ws = winsize(cols, rows);
    // SAFETY: TIOCSWINSZ reads a winsize from a valid pointer.
    unsafe {
        libc::ioctl(fd, libc::TIOCSWINSZ as _, &ws);
    }
}

fn signal_group(pid: Option<u32>, sig: libc::c_int) {
    if let Some(pid) = pid {
        // SAFETY: kill has no memory preconditions; the child leads its group.
        unsafe {
            libc::kill(-(pid as libc::pid_t), sig);
        }
    }
}

enum Up {
    Data(Vec<u8>),
    Resize(u16, u16),
}

/// Runs `argv` in a pty sized by `req` and serves the term framing on
/// `input`/`send` until it exits or the client goes. Writes the
/// [`wire::TAG_EXIT`] (or [`wire::TAG_ERROR`]) frame; the caller finishes
/// the stream.
pub async fn serve<R, W>(
    argv: Vec<OsString>,
    req: TermRequest,
    input: R,
    send: &mut W,
) -> Result<()>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin,
{
    if let Err(why) = check_request(&req) {
        wire::write_frame(send, wire::TAG_ERROR, why.as_bytes()).await?;
        return Ok(());
    }
    let started = (|| -> std::io::Result<_> {
        let (master, slave) = open_pty(req.cols, req.rows)?;
        let mut cmd = tokio::process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .env("TERM", req.term.as_deref().unwrap_or(DEFAULT_TERM))
            .stdin(std::process::Stdio::from(slave.try_clone()?))
            .stdout(std::process::Stdio::from(slave.try_clone()?))
            .stderr(std::process::Stdio::from(slave))
            .kill_on_drop(true);
        // A daemon started in a candi pane must not make the attach look
        // nested, nor hand it an agent's identity.
        for (k, _) in std::env::vars_os() {
            let k = k.to_string_lossy();
            if k.starts_with("CANDI_")
                || matches!(&*k, "JG_AGENT" | "JG_ROLE" | "JG_ROOT" | "JG_KIND")
            {
                cmd.env_remove(&*k);
            }
        }
        // SAFETY: only async-signal-safe calls between fork and exec.
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = cmd.spawn()?;
        // `cmd` holds the slave copies: close them so the master sees EOF
        // once the command (and whatever it left) closes the pty.
        drop(cmd);
        Ok((master, child))
    })();
    let (master, mut child) = match started {
        Ok(v) => v,
        Err(e) => {
            let msg = format!("cannot start the terminal command: {e}");
            wire::write_frame(send, wire::TAG_ERROR, msg.as_bytes()).await?;
            return Ok(());
        }
    };
    let pid = child.id();

    // Screen bytes: a blocking reader thread (EIO once the pty is closed).
    let (out_tx, mut out_rx) = mpsc::channel::<Vec<u8>>(32);
    let mut reader = std::fs::File::from(master.try_clone()?);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    // Keyboard and resizes: a blocking writer thread.
    let (up_tx, mut up_rx) = mpsc::unbounded_channel::<Up>();
    let mut writer = std::fs::File::from(master.try_clone()?);
    let master_fd = master;
    std::thread::spawn(move || {
        while let Some(u) = up_rx.blocking_recv() {
            match u {
                Up::Data(d) => {
                    if writer.write_all(&d).is_err() {
                        break;
                    }
                }
                Up::Resize(c, r) => set_size(master_fd.as_raw_fd(), c, r),
            }
        }
    });
    // The client's frames; the task ends when the client finishes or breaks.
    let mut input_task = tokio::spawn(async move {
        let mut input = input;
        while let Ok(Some((tag, data))) = wire::read_frame(&mut input).await {
            let up = match tag {
                wire::TAG_DATA => Up::Data(data),
                wire::TAG_RESIZE => match wire::parse_resize(&data) {
                    Some((c, r)) if c > 0 && r > 0 => Up::Resize(c, r),
                    _ => continue,
                },
                _ => continue,
            };
            if up_tx.send(up).is_err() {
                break;
            }
        }
    });

    let mut gone = false;
    let mut out_open = true;
    let kill_at = tokio::time::sleep(Duration::from_secs(3600 * 24 * 365));
    tokio::pin!(kill_at);
    let status = loop {
        tokio::select! {
            biased;
            d = out_rx.recv(), if out_open => match d {
                Some(d) => {
                    if wire::write_frame(send, wire::TAG_DATA, &d).await.is_err() {
                        // The client cannot read any more: hang up.
                        if !gone {
                            gone = true;
                            signal_group(pid, libc::SIGHUP);
                            kill_at.as_mut().reset(tokio::time::Instant::now() + HANGUP_GRACE);
                        }
                    }
                    let _ = send.flush().await;
                }
                None => out_open = false,
            },
            st = child.wait() => break st?,
            _ = &mut input_task, if !gone => {
                gone = true;
                signal_group(pid, libc::SIGHUP);
                kill_at.as_mut().reset(tokio::time::Instant::now() + HANGUP_GRACE);
            }
            _ = &mut kill_at, if gone => {
                signal_group(pid, libc::SIGKILL);
                let _ = child.start_kill();
            }
        }
    };
    while out_open {
        match tokio::time::timeout(DRAIN, out_rx.recv()).await {
            Ok(Some(d)) => {
                if wire::write_frame(send, wire::TAG_DATA, &d).await.is_err() {
                    break;
                }
            }
            _ => out_open = false,
        }
    }
    input_task.abort();
    let code = crate::daemon::exit_code(status);
    let _ = wire::write_frame(send, wire::TAG_EXIT, &code.to_be_bytes()).await;
    let _ = send.flush().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_checked() {
        let req = |s: Option<&str>, t: Option<&str>| TermRequest {
            cols: 80,
            rows: 24,
            session: s.map(String::from),
            term: t.map(String::from),
        };
        assert!(check_request(&req(None, None)).is_ok());
        assert!(check_request(&req(Some("jg-tun-1"), Some("xterm-256color"))).is_ok());
        assert!(check_request(&req(Some("--root"), None)).is_err());
        assert!(check_request(&req(Some("../x"), None)).is_err());
        assert!(check_request(&req(None, Some("x;rm"))).is_err());
        let mut zero = req(None, None);
        zero.cols = 0;
        assert!(check_request(&zero).is_err());
    }

    /// Reads frames until the screen text contains `want` or the exit
    /// frame arrives.
    async fn read_until<R: AsyncRead + Unpin>(
        r: &mut R,
        text: &mut String,
        want: &str,
    ) -> (Option<i32>, Option<String>) {
        while !text.contains(want) {
            let f = tokio::time::timeout(Duration::from_secs(20), wire::read_frame(r))
                .await
                .expect("term output timed out")
                .unwrap();
            match f {
                Some((wire::TAG_DATA, d)) => text.push_str(&String::from_utf8_lossy(&d)),
                Some((wire::TAG_EXIT, d)) => {
                    return (Some(i32::from_be_bytes([d[0], d[1], d[2], d[3]])), None)
                }
                Some((wire::TAG_ERROR, d)) => {
                    return (None, Some(String::from_utf8_lossy(&d).into_owned()))
                }
                Some((t, _)) => panic!("unexpected frame {t}"),
                None => return (None, None),
            }
        }
        (None, None)
    }

    #[tokio::test]
    async fn pty_size_resize_input_and_exit() {
        let (mut cw, cr) = tokio::io::duplex(1 << 16);
        let (mut sw, mut sr) = tokio::io::duplex(1 << 16);
        let req = TermRequest {
            cols: 100,
            rows: 30,
            session: None,
            term: None,
        };
        let script = "stty size; read x; stty size; echo \"got $x $TERM\"; [ -t 0 ] && exit 3";
        let argv = vec!["sh".into(), "-c".into(), script.into()];
        let task = tokio::spawn(async move { serve(argv, req, cr, &mut sw).await });
        let mut text = String::new();
        assert_eq!(read_until(&mut sr, &mut text, "30 100").await, (None, None));
        wire::write_frame(&mut cw, wire::TAG_RESIZE, &wire::resize_payload(120, 40))
            .await
            .unwrap();
        wire::write_frame(&mut cw, wire::TAG_DATA, b"hello\n")
            .await
            .unwrap();
        let (code, err) = read_until(&mut sr, &mut text, "\u{0}never").await;
        assert_eq!(err, None);
        assert_eq!(code, Some(3), "{text}");
        assert!(text.contains("40 120"), "{text}");
        assert!(text.contains("got hello xterm-256color"), "{text}");
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn client_gone_hangs_up_the_command() {
        let (cw, cr) = tokio::io::duplex(1024);
        drop(cw);
        let req = TermRequest {
            cols: 80,
            rows: 24,
            session: None,
            term: None,
        };
        let argv = vec!["sh".into(), "-c".into(), "sleep 30".into()];
        let mut down = Vec::new();
        tokio::time::timeout(Duration::from_secs(10), serve(argv, req, cr, &mut down))
            .await
            .expect("a hung-up command ends")
            .unwrap();
        let mut r = &down[..];
        let mut code = None;
        while let Some((tag, d)) = wire::read_frame(&mut r).await.unwrap() {
            if tag == wire::TAG_EXIT {
                code = Some(i32::from_be_bytes([d[0], d[1], d[2], d[3]]));
            }
        }
        assert_eq!(code, Some(128 + libc::SIGHUP));
    }

    #[tokio::test]
    async fn bad_requests_get_an_error_frame() {
        let (_cw, cr) = tokio::io::duplex(64);
        let req = TermRequest {
            cols: 80,
            rows: 24,
            session: Some("-x".into()),
            term: None,
        };
        let mut down = Vec::new();
        serve(vec!["true".into()], req, cr, &mut down)
            .await
            .unwrap();
        let mut r = &down[..];
        let (tag, _) = wire::read_frame(&mut r).await.unwrap().unwrap();
        assert_eq!(tag, wire::TAG_ERROR);
    }
}

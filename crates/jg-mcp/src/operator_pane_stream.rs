//! The operator side of the tunnel's pane stream: `jonggrang mcp
//! --operator … --pane-stream ID`. Checks that the pane is in the
//! operator's scope, subscribes to it on candi (`pane.subscribe`) and turns
//! candi's JSON lines into protocol-1 frames on stdout: a snapshot, the
//! pane's raw output, resizes, then exit / lagged / error
//! (`docs/protocol.md` "Pane streams"). Watching never resizes the pane.

use std::io::{BufRead, BufReader, Write};

use jonggrang_sdk_core::frame::{
    self, MAX_FRAME, TAG_DATA, TAG_ERROR, TAG_EXIT, TAG_LAGGED, TAG_RESIZE, TAG_SNAPSHOT,
};
use jonggrang_sdk_core::PaneSnapshot;
use serde_json::{json, Value};

use crate::operator::{Operator, OperatorConfig};
use crate::operator_candi::Space;

/// Serves one pane stream on stdout. Refusals are an error frame; the
/// exit code is 0 unless stdout itself failed.
pub fn serve_stdio(
    cfg: OperatorConfig,
    pane: &str,
    scrollback: Option<u32>,
) -> std::io::Result<()> {
    let op = Operator::new(cfg, &crate::operator::run_cli);
    let mut out = std::io::stdout().lock();
    serve(&op, pane, scrollback, &mut out)
}

/// The scope check, then the live stream from candi.
pub fn serve<W: Write>(
    op: &Operator,
    pane: &str,
    scrollback: Option<u32>,
    out: &mut W,
) -> std::io::Result<()> {
    let (session, pane) = match check_scope(op, pane) {
        Ok(t) => t,
        Err(why) => return write_frame(out, TAG_ERROR, why.as_bytes()),
    };
    #[cfg(unix)]
    {
        let sock = match jg_runtime::Candi::for_session(&session) {
            Ok(c) => c.socket_path().to_path_buf(),
            Err(e) => return write_frame(out, TAG_ERROR, e.to_string().as_bytes()),
        };
        let stream = match std::os::unix::net::UnixStream::connect(&sock) {
            Ok(s) => s,
            Err(e) => {
                let why = format!("cannot reach candi session {session}: {e}");
                return write_frame(out, TAG_ERROR, why.as_bytes());
            }
        };
        let mut params = json!({"pane_id": pane});
        if let Some(n) = scrollback {
            params["scrollback_lines"] = json!(n);
        }
        let req = json!({"id": "jg_pane_stream", "method": "pane.subscribe", "params": params});
        let mut w = &stream;
        writeln!(w, "{req}")?;
        w.flush()?;
        translate(BufReader::new(&stream), out)
    }
    #[cfg(not(unix))]
    {
        let _ = (scrollback, session, pane);
        write_frame(out, TAG_ERROR, b"pane streams need a unix host")
    }
}

/// Is `pane` (bare: in the operator's own session; or qualified
/// `<session>/<pane>`) one the operator may see? Its session and bare id.
pub(crate) fn check_scope(op: &Operator, pane: &str) -> Result<(String, String), String> {
    let (qualified, bare) = crate::operator_candi::split_pane_id(pane);
    let session = qualified.unwrap_or(&op.cfg.session).to_string();
    crate::operator_candi::session_in_scope(op, &session)?;
    let sp = Space::load_in(op, &session)?;
    sp.pane(op, bare)?;
    Ok((session, bare.to_string()))
}

/// candi's `pane.subscribe` reply and event lines → frames. Ends at the
/// last frame (exit, lagged, error) or when candi closes the connection
/// (an exit frame then).
pub fn translate<R: BufRead, W: Write>(mut r: R, out: &mut W) -> std::io::Result<()> {
    let mut line = String::new();
    let mut started = false;
    loop {
        line.clear();
        if r.read_line(&mut line)? == 0 {
            return if started {
                write_frame(out, TAG_EXIT, &0i32.to_be_bytes())
            } else {
                write_frame(
                    out,
                    TAG_ERROR,
                    b"candi closed the connection before answering",
                )
            };
        }
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        if !started {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("pane.subscribe failed");
                return write_frame(out, TAG_ERROR, msg.as_bytes());
            }
            let Some(snap) = v.pointer("/result/subscribe") else {
                continue; // not our reply
            };
            let snap: PaneSnapshot = match serde_json::from_value(snap.clone()) {
                Ok(s) => s,
                Err(e) => {
                    let why = format!("bad snapshot from candi: {e}");
                    return write_frame(out, TAG_ERROR, why.as_bytes());
                }
            };
            write_frame(out, TAG_SNAPSHOT, &snapshot_payload(snap))?;
            started = true;
            continue;
        }
        match v.get("event").and_then(Value::as_str) {
            Some("data") => {
                let b64 = v.get("b64").and_then(Value::as_str).unwrap_or("");
                let Some(bytes) = b64_decode(b64) else {
                    continue;
                };
                for chunk in bytes.chunks(MAX_FRAME) {
                    write_frame(out, TAG_DATA, chunk)?;
                }
            }
            Some("resize") => {
                let n = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0) as u16;
                write_frame(
                    out,
                    TAG_RESIZE,
                    &frame::resize_payload(n("cols"), n("rows")),
                )?;
            }
            Some("lagged") => return write_frame(out, TAG_LAGGED, b""),
            Some("exit") => return write_frame(out, TAG_EXIT, &0i32.to_be_bytes()),
            _ => {}
        }
    }
}

/// The snapshot as JSON, at most [`MAX_FRAME`] bytes: the oldest
/// scrollback rows go first when it is larger.
pub(crate) fn snapshot_payload(mut snap: PaneSnapshot) -> Vec<u8> {
    loop {
        let bytes = serde_json::to_vec(&snap).unwrap_or_default();
        if bytes.len() <= MAX_FRAME || snap.scrollback.is_empty() {
            return bytes;
        }
        let over = bytes.len() - MAX_FRAME;
        // Drop at least `over` bytes, at a row boundary.
        let cut = snap
            .scrollback
            .char_indices()
            .map(|(i, _)| i)
            .find(|&i| i >= over)
            .unwrap_or(snap.scrollback.len());
        let cut = snap.scrollback[cut..]
            .find('\n')
            .map(|n| cut + n + 1)
            .unwrap_or(snap.scrollback.len());
        snap.scrollback.drain(..cut);
    }
}

fn write_frame<W: Write>(out: &mut W, tag: u8, payload: &[u8]) -> std::io::Result<()> {
    let head = frame::header(tag, payload.len()).map_err(std::io::Error::other)?;
    out.write_all(&head)?;
    out.write_all(payload)?;
    out.flush()
}

/// Standard base64 (padding optional); `None` if it is not base64.
pub(crate) fn b64_decode(s: &str) -> Option<Vec<u8>> {
    let val = |c: u8| -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        } as u32)
    };
    let s = s.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            n |= val(c)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        out.extend_from_slice(&bytes[1..chunk.len()]);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frames(mut buf: &[u8]) -> Vec<(u8, Vec<u8>)> {
        let mut v = vec![];
        while let Some((tag, p, n)) = frame::decode(buf).unwrap() {
            v.push((tag, p.to_vec()));
            buf = &buf[n..];
        }
        assert!(buf.is_empty());
        v
    }

    #[test]
    fn operator_pane_stream_base64_decodes() {
        assert_eq!(b64_decode("aGk=").unwrap(), b"hi");
        assert_eq!(b64_decode("aGVsbG8gd29ybGQ").unwrap(), b"hello world");
        assert_eq!(b64_decode("").unwrap(), b"");
        assert_eq!(b64_decode("G1sxbQ==").unwrap(), b"\x1b[1m");
        assert!(b64_decode("a").is_none());
        assert!(b64_decode("a*bc").is_none());
    }

    #[test]
    fn operator_pane_stream_translates_candi_lines_to_frames() {
        let input = concat!(
            "{\"id\":\"jg_pane_stream\",\"result\":{\"subscribe\":{\"pane_id\":\"p\",\"cols\":80,\"rows\":24,",
            "\"alternate_screen\":false,\"cursor\":{\"x\":3,\"y\":1,\"visible\":true,\"shape\":0},",
            "\"scrollback\":\"old\",\"screen\":\"$ ls\",\"title\":\"sh\"}}}\n",
            "{\"event\":\"data\",\"b64\":\"aGk=\"}\n",
            "{\"event\":\"resize\",\"cols\":100,\"rows\":30}\n",
            "{\"event\":\"exit\"}\n",
            "{\"event\":\"data\",\"b64\":\"aGk=\"}\n",
        );
        let mut out = vec![];
        translate(input.as_bytes(), &mut out).unwrap();
        let f = frames(&out);
        assert_eq!(f.len(), 4, "{f:?}");
        assert_eq!(f[0].0, TAG_SNAPSHOT);
        let snap: PaneSnapshot = serde_json::from_slice(&f[0].1).unwrap();
        assert_eq!(
            (snap.cols, snap.rows, snap.screen.as_str()),
            (80, 24, "$ ls")
        );
        assert_eq!(snap.cursor.unwrap().x, 3);
        assert_eq!(f[1], (TAG_DATA, b"hi".to_vec()));
        assert_eq!(f[2].0, TAG_RESIZE);
        assert_eq!(frame::parse_resize(&f[2].1), Some((100, 30)));
        assert_eq!((f[3].0, frame::parse_exit(&f[3].1)), (TAG_EXIT, Some(0)));
    }

    #[test]
    fn operator_pane_stream_maps_errors_lag_and_hangups() {
        let mut out = vec![];
        translate(
            &b"{\"id\":\"x\",\"error\":{\"code\":\"pane_not_found\",\"message\":\"no pane p9\"}}\n"
                [..],
            &mut out,
        )
        .unwrap();
        assert_eq!(frames(&out), vec![(TAG_ERROR, b"no pane p9".to_vec())]);

        let snap = "{\"result\":{\"subscribe\":{\"cols\":1,\"rows\":1}}}\n";
        let mut out = vec![];
        translate(
            format!("{snap}{{\"event\":\"lagged\"}}\n").as_bytes(),
            &mut out,
        )
        .unwrap();
        let f = frames(&out);
        assert_eq!((f[0].0, f[1].0, f.len()), (TAG_SNAPSHOT, TAG_LAGGED, 2));

        // candi went away mid-stream: an exit frame.
        let mut out = vec![];
        translate(snap.as_bytes(), &mut out).unwrap();
        assert_eq!(frames(&out)[1].0, TAG_EXIT);
        // … or before answering: an error.
        let mut out = vec![];
        translate(&b""[..], &mut out).unwrap();
        assert_eq!(frames(&out)[0].0, TAG_ERROR);
    }

    #[test]
    fn operator_pane_stream_trims_a_huge_scrollback_to_one_frame() {
        let row = "x".repeat(99);
        let snap = PaneSnapshot {
            cols: 100,
            rows: 1,
            alternate_screen: false,
            cursor: None,
            scrollback: (0..20_000).map(|i| format!("{i}{row}\n")).collect(),
            screen: "last".into(),
            title: None,
        };
        let p = snapshot_payload(snap);
        assert!(p.len() <= MAX_FRAME);
        let back: PaneSnapshot = serde_json::from_slice(&p).unwrap();
        assert!(back.scrollback.ends_with(&format!("19999{row}\n")));
        assert!(back.scrollback.starts_with(|c: char| c.is_ascii_digit()));
        assert_eq!(back.screen, "last");
    }

    /// The scope check runs before candi is dialled: a pane of another
    /// project's workspace is an error frame. candi is an in-memory fake.
    #[test]
    fn operator_pane_stream_refuses_panes_outside_the_scope() {
        use crate::operator::Mode;
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("p");
        std::fs::create_dir_all(root.join(".jonggrang")).unwrap();
        let root = std::fs::canonicalize(root).unwrap();
        jg_core::SqliteLedger::open(&root).unwrap();
        let session = "scratch-op-pane-stream";
        std::fs::write(
            root.join(".jonggrang/runtime.json"),
            json!({"session": session, "workspace": "w1"}).to_string(),
        )
        .unwrap();
        let cfg = OperatorConfig {
            mode: Mode::ReadOnly,
            session: session.into(),
            projects: vec![root],
            sessions: vec![],
            candi_call: false,
            log_file: None,
            device: None,
            webhook: None,
            confirm_timeout: std::time::Duration::from_secs(1),
        };
        let fake = |method: &str, params: Value| -> Result<Value, String> {
            match method {
                "workspace.list" => Ok(json!({"workspaces": [
                    {"workspace_id": "w1"}, {"workspace_id": "w2"}]})),
                "pane.list" => {
                    let ws = params["workspace_id"].as_str().unwrap_or("").to_string();
                    Ok(json!({"panes": [{"pane_id": format!("{ws}:p1"), "workspace_id": ws}]}))
                }
                m => Err(format!("unexpected {m}")),
            }
        };
        let op = Operator::new(cfg, &crate::operator::run_cli).with_candi(&fake);
        check_scope(&op, "w1:p1").unwrap();
        let mut out = vec![];
        serve(&op, "w2:p1", None, &mut out).unwrap();
        let f = frames(&out);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].0, TAG_ERROR);
        assert!(String::from_utf8_lossy(&f[0].1).contains("no pane w2:p1"));
    }
}

//! Host events for jonggrang's operator: every toast candi shows is
//! appended as a `host.notify` line (`source: "candi"`) to the session's
//! host log, `<session data dir>/operator-confirm/events.jsonl`, the same
//! JSONL file jonggrang's operator processes write their own host events
//! to and read `events_wait` / `events_history` / `notifications` from.
//!
//! Best effort: a write that fails is dropped. The dir is private (0700),
//! the file 0600; past [`HOST_LOG_MAX`] the log is renamed to `.old` first
//! (the operator's rotation rule).
use std::path::{Path, PathBuf};

/// Rotation size, the operator's `HOST_LOG_MAX`.
pub(crate) const HOST_LOG_MAX: u64 = 1 << 20;

/// The active session's host log.
pub(crate) fn host_log_path() -> PathBuf {
    crate::session::data_dir()
        .join("operator-confirm")
        .join("events.jsonl")
}

/// One candi toast as a host line. `toast` is needs_attention, finished or
/// info (None: not known, a toast handed to the client as text); `root` the workspace's root directory: the line's
/// `scope.projects`, so operators limited to that project see it.
pub(crate) fn toast_line(
    title: &str,
    body: Option<&str>,
    toast: Option<&str>,
    workspace: Option<&str>,
    pane: Option<&str>,
    root: Option<&Path>,
) -> serde_json::Value {
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mut line = serde_json::json!({
        "kind": "host.notify",
        "at_ms": at,
        "source": "candi",
        "client": "candi",
        "title": title,
    });
    if let Some(t) = toast {
        line["toast"] = t.into();
    }
    if let Some(b) = body.filter(|b| !b.is_empty()) {
        line["body"] = b.into();
    }
    if let Some(w) = workspace {
        line["workspace"] = w.into();
    }
    if let Some(p) = pane {
        line["pane"] = p.into();
    }
    let projects: Vec<String> = root
        .map(|r| {
            std::fs::canonicalize(r)
                .unwrap_or_else(|_| r.to_path_buf())
                .display()
                .to_string()
        })
        .into_iter()
        .collect();
    line["scope"] = serde_json::json!({ "projects": projects });
    line
}

/// Append `line` to the host log at `path`.
pub(crate) fn append(path: &Path, line: &serde_json::Value) {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        let mut b = std::fs::DirBuilder::new();
        b.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        let _ = b.create(dir);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > HOST_LOG_MAX) {
        let _ = std::fs::rename(path, path.with_extension("jsonl.old"));
    }
    let mut o = std::fs::OpenOptions::new();
    o.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    if let Ok(mut f) = o.open(path) {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

/// The host name of a candi toast kind.
pub(crate) fn toast_kind(kind: crate::app::state::ToastKind) -> &'static str {
    match kind {
        crate::app::state::ToastKind::NeedsAttention => "needs_attention",
        crate::app::state::ToastKind::Finished => "finished",
        crate::app::state::ToastKind::UpdateInstalled => "info",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_lines_append_as_host_notify_with_source_candi() {
        let dir = std::env::temp_dir().join(format!("candi-host-events-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = dir.join("operator-confirm").join("events.jsonl");
        let root = dir.clone();
        std::fs::create_dir_all(&root).unwrap();
        append(
            &log,
            &toast_line(
                "claude finished",
                Some("api · 1"),
                Some("finished"),
                Some("w1"),
                Some("w1:p2"),
                Some(&root),
            ),
        );
        append(
            &log,
            &toast_line("reloaded config", None, None, None, None, None),
        );
        let text = std::fs::read_to_string(&log).unwrap();
        let lines: Vec<serde_json::Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["kind"], "host.notify");
        assert_eq!(lines[0]["source"], "candi");
        assert_eq!(lines[0]["client"], "candi");
        assert_eq!(lines[0]["title"], "claude finished");
        assert_eq!(lines[0]["body"], "api · 1");
        assert_eq!(lines[0]["toast"], "finished");
        assert_eq!(lines[0]["pane"], "w1:p2");
        assert_eq!(
            lines[0]["scope"]["projects"][0],
            std::fs::canonicalize(&root).unwrap().display().to_string()
        );
        assert!(lines[1].get("body").is_none());
        assert!(lines[1].get("toast").is_none());
        assert_eq!(lines[1]["scope"]["projects"], serde_json::json!([]));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&log).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

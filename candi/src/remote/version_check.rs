//! `attach --remote`: warn when this machine's and the host's release differ.
//!
//! Embedded in jonggrang, candi's own version is the same on both sides
//! (it moves with the fork, not with jonggrang), so the comparison uses the
//! host program's release ([`crate::host_version`], reported by the remote
//! binary's `status client --json` as `host_version`) and the binary
//! identity of [`crate::server::upgrade::own_build`] for same-version builds.
//!
//! The warning goes both ways, never blocks the attach, and is also shown
//! once as a toast in the attached session. `JONGGRANG_NO_VERSION_WARNING=1`
//! silences it. [`check`] is pure; `attach.rs` gathers the inputs over SSH.

use std::cmp::Ordering;

use crate::api::schema::ServerBuild;

/// Set (to anything but empty or `0`) to silence the version warning.
pub(crate) const NO_VERSION_WARNING_ENV_VAR: &str = "JONGGRANG_NO_VERSION_WARNING";

/// Title of the toast in the attached session.
pub(crate) const MISMATCH_TITLE: &str = "Version mismatch";

/// One binary's release and build.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Side {
    /// Release version (`0.31.0`); `None` when the binary does not report it.
    pub(crate) version: Option<String>,
    pub(crate) build: Option<ServerBuild>,
}

/// What [`check`] found: the stderr block and, for a real mismatch, the toast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub(crate) message: String,
    pub(crate) toast: Option<(String, String)>,
}

/// Whether the warning is silenced by the env var.
pub(crate) fn silenced() -> bool {
    std::env::var(NO_VERSION_WARNING_ENV_VAR)
        .ok()
        .is_some_and(|value| !value.is_empty() && value != "0")
}

/// The same executable: the fingerprint without its trailing modification
/// time (`<build id>-<size>` or `<size>`), so a copy made on install with a
/// new mtime still counts as the same build.
pub(crate) fn same_binary(a: &ServerBuild, b: &ServerBuild) -> bool {
    let strip = |f: &str| f.rsplit_once('-').map_or(f, |(rest, _)| rest).to_owned();
    strip(&a.fingerprint) == strip(&b.fingerprint)
}

fn different_builds(a: Option<&ServerBuild>, b: Option<&ServerBuild>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if !same_binary(a, b))
}

/// Compare this binary (`local`) with the one installed on `host`
/// (`installed`, `None` when it could not be asked) and the session's
/// running server (`server`: only its build is known; `None` when none
/// runs). `program` names the binary in the advice (`jonggrang`).
pub(crate) fn check(
    program: &str,
    host: &str,
    local: &Side,
    installed: Option<&Side>,
    server: Option<&ServerBuild>,
) -> Option<Report> {
    let local_v = local.version.as_deref().unwrap_or("unknown");
    let Some(remote_v) = installed.and_then(|side| side.version.as_deref()) else {
        return Some(Report {
            message: format!(
                "note: could not check the {program} version on {host} (its {program} is too old to report it; this machine has {local_v}). If the attach misbehaves, run `ssh {host} {program} update`."
            ),
            toast: None,
        });
    };
    let installed = installed.expect("version came from it");
    let server_line = different_builds(server, installed.build.as_ref()).then(|| {
        format!(
            "  The session's server on {host} still runs an older build than the {program} installed there; it upgrades in place on attach (unless auto-upgrade is off)."
        )
    });
    let order = crate::server::upgrade::compare_versions(local_v, remote_v).or_else(|| {
        // Versions that do not parse: equal strings are the same release.
        (local_v == remote_v).then_some(Ordering::Equal)
    });
    let (headline, advice) = match order {
        Some(Ordering::Equal) => {
            if !different_builds(local.build.as_ref(), installed.build.as_ref()) {
                // Same release and build: the server line alone is not a mismatch.
                return None;
            }
            let mut message = format!(
                "note: same {program} {local_v} on this machine and on {host}, but different builds (a dev build on one side?). Rebuild or `{program} update` the older side if something looks off."
            );
            if let Some(line) = server_line {
                message.push('\n');
                message.push_str(&line);
            }
            return Some(Report {
                message,
                toast: None,
            });
        }
        Some(Ordering::Less) => (
            format!("{program} versions differ: this machine {local_v}, {host} {remote_v}"),
            format!("  This machine is older: run `{program} update` here."),
        ),
        Some(Ordering::Greater) => (
            format!("{program} versions differ: this machine {local_v}, {host} {remote_v}"),
            format!(
                "  {host} is older: run `ssh {host} {program} update`; the remote session then upgrades in place on the next attach."
            ),
        ),
        None => (
            format!("{program} versions differ: this machine {local_v}, {host} {remote_v}"),
            format!(
                "  Update the older side: `{program} update` here or `ssh {host} {program} update`."
            ),
        ),
    };
    let mut message = format!("warning: {headline}\n{advice}");
    if let Some(line) = server_line {
        message.push('\n');
        message.push_str(&line);
    }
    let body = format!(
        "this machine {local_v}, {host} {remote_v}: {}",
        match order {
            Some(Ordering::Less) => format!("run `{program} update` here"),
            Some(Ordering::Greater) => format!("run `{program} update` on {host}"),
            _ => "update the older side".to_owned(),
        }
    );
    Some(Report {
        message,
        toast: Some((MISMATCH_TITLE.to_owned(), body)),
    })
}

/// One toast for the client: the version mismatch wins, the upgrade notice
/// (if any) is appended to its body.
pub(crate) fn merge_notice(
    mismatch: Option<(String, String)>,
    other: Option<(String, String)>,
) -> Option<(String, String)> {
    match (mismatch, other) {
        (Some((title, body)), Some((other_title, other_body))) => {
            Some((title, format!("{body} · {other_title} {other_body}")))
        }
        (mismatch, other) => mismatch.or(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(fingerprint: &str) -> ServerBuild {
        ServerBuild {
            fingerprint: fingerprint.into(),
            exe_mtime_ms: 1,
        }
    }

    fn side(version: &str, fingerprint: &str) -> Side {
        Side {
            version: Some(version.into()),
            build: Some(build(fingerprint)),
        }
    }

    #[test]
    fn remote_version_local_older() {
        let r = check(
            "jonggrang",
            "box",
            &side("0.30.0", "100-5"),
            Some(&side("0.31.0", "200-6")),
            None,
        )
        .unwrap();
        assert!(
            r.message
                .starts_with("warning: jonggrang versions differ: this machine 0.30.0, box 0.31.0"),
            "{}",
            r.message
        );
        assert!(r.message.contains("run `jonggrang update` here"), "{}", r.message);
        let (title, body) = r.toast.unwrap();
        assert_eq!(title, "Version mismatch");
        assert!(body.contains("0.30.0") && body.contains("here"), "{body}");
    }

    #[test]
    fn remote_version_remote_older() {
        let r = check(
            "jonggrang",
            "me@box",
            &side("0.31.0", "100-5"),
            Some(&side("0.30.0", "200-6")),
            None,
        )
        .unwrap();
        assert!(r.message.contains("this machine 0.31.0, me@box 0.30.0"), "{}", r.message);
        assert!(
            r.message.contains("`ssh me@box jonggrang update`")
                && r.message.contains("upgrades in place on the next attach"),
            "{}",
            r.message
        );
        assert!(r.toast.unwrap().1.contains("on me@box"));
    }

    #[test]
    fn remote_version_equal_is_silent() {
        // Same build copied on install: a different mtime is still the same binary.
        let local = side("0.31.0", "100-5");
        let remote = side("0.31.0", "100-9");
        assert_eq!(check("jonggrang", "box", &local, Some(&remote), None), None);
        assert_eq!(
            check("jonggrang", "box", &local, Some(&remote), Some(&build("100-7"))),
            None
        );
        // No builds reported: the versions alone decide.
        let bare = |v: &str| Side {
            version: Some(v.into()),
            build: None,
        };
        assert_eq!(check("jonggrang", "box", &bare("1.0.0"), Some(&bare("1.0.0")), None), None);
    }

    #[test]
    fn remote_version_same_version_different_build_is_a_soft_note() {
        let r = check(
            "jonggrang",
            "box",
            &side("0.31.0", "id1-100-5"),
            Some(&side("0.31.0", "id2-100-5")),
            None,
        )
        .unwrap();
        assert!(r.message.starts_with("note: same jonggrang 0.31.0"), "{}", r.message);
        assert!(r.message.contains("different builds"), "{}", r.message);
        assert_eq!(r.toast, None);
    }

    #[test]
    fn remote_version_unknown_on_an_old_remote() {
        let old = Side {
            version: None,
            build: None,
        };
        for installed in [None, Some(&old)] {
            let r = check("jonggrang", "box", &side("0.31.0", "1-2"), installed, None).unwrap();
            assert!(r.message.contains("could not check the jonggrang version on box"), "{}", r.message);
            assert!(r.message.contains("0.31.0"), "{}", r.message);
            assert_eq!(r.toast, None);
        }
    }

    #[test]
    fn remote_version_server_on_another_build_is_mentioned() {
        let r = check(
            "jonggrang",
            "box",
            &side("0.31.0", "100-5"),
            Some(&side("0.30.0", "200-6")),
            Some(&build("150-3")),
        )
        .unwrap();
        assert!(r.message.contains("session's server on box still runs an older build"), "{}", r.message);
    }

    #[test]
    fn remote_version_toasts_merge() {
        let m = Some(("Version mismatch".to_owned(), "a".to_owned()));
        let u = Some(("Session upgraded".to_owned(), "v1 → v2".to_owned()));
        assert_eq!(
            merge_notice(m.clone(), u.clone()).unwrap().1,
            "a · Session upgraded v1 → v2"
        );
        assert_eq!(merge_notice(None, u.clone()), u);
        assert_eq!(merge_notice(m.clone(), None), m);
        assert_eq!(merge_notice(None, None), None);
    }

    #[test]
    fn remote_version_same_binary_ignores_mtime() {
        assert!(same_binary(&build("id-100-5"), &build("id-100-9")));
        assert!(same_binary(&build("100-5"), &build("100-9")));
        assert!(!same_binary(&build("100-5"), &build("101-5")));
    }
}

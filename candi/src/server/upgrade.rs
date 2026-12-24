//! Opening a session on an older server upgrades it in place.
//!
//! On attach (local, `--remote`, or a jump from the Sessions menu) the
//! opening binary compares its build with the running server's
//! ([`ServerCapabilities::build`]). When the server is older and supports
//! live handoff, the server hands its panes to a new server process running
//! the newer binary (`server.live_handoff` with `import_exe`), then the
//! client attaches. A failed handoff rolls back inside the old server
//! (`HeadlessServer::perform_live_handoff`), so the old server keeps running
//! with its panes and the attach goes on with the old guidance.
//!
//! Opt out with `[session] auto_upgrade = false`, `--no-upgrade` for one
//! attach, or `CANDI_NO_UPGRADE=1` (which also reaches `jonggrang attach`).

use std::cmp::Ordering;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::OnceLock;
use std::time::Duration;

use crate::api::schema::{ServerBuild, ServerCapabilities, ServerLiveHandoffParams};

/// Set (to anything but empty or `0`) to skip the automatic upgrade.
pub(crate) const NO_UPGRADE_ENV_VAR: &str = "CANDI_NO_UPGRADE";

/// How long a live handoff may take before the opening client gives up waiting.
const HANDOFF_REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

static NO_UPGRADE_FLAG: AtomicBool = AtomicBool::new(false);

/// `--no-upgrade` was given for this invocation.
pub(crate) fn request_no_upgrade() {
    NO_UPGRADE_FLAG.store(true, AtomicOrdering::Relaxed);
}

/// Whether this attach may upgrade the session's server.
pub(crate) fn enabled(config_auto_upgrade: bool) -> bool {
    let env_opt_out = std::env::var(NO_UPGRADE_ENV_VAR)
        .ok()
        .is_some_and(|value| !value.is_empty() && value != "0");
    enabled_with(
        config_auto_upgrade,
        NO_UPGRADE_FLAG.load(AtomicOrdering::Relaxed),
        env_opt_out,
    )
}

fn enabled_with(config_auto_upgrade: bool, flag_opt_out: bool, env_opt_out: bool) -> bool {
    config_auto_upgrade && !flag_opt_out && !env_opt_out
}

/// The build of the binary this process runs, taken once (at server start the
/// file on disk is still the one the process was started from).
pub(crate) fn own_build() -> Option<ServerBuild> {
    static OWN: OnceLock<Option<ServerBuild>> = OnceLock::new();
    OWN.get_or_init(|| {
        // `/proc/self/exe` keeps naming the running inode after an update
        // replaced the file; `current_exe()` would then name the new file.
        #[cfg(target_os = "linux")]
        let path = PathBuf::from("/proc/self/exe");
        #[cfg(not(target_os = "linux"))]
        let path = std::env::current_exe().ok()?;
        build_of_path(&path)
    })
    .clone()
}

/// The build of the executable at `path`.
pub(crate) fn build_of_path(path: &Path) -> Option<ServerBuild> {
    let metadata = std::fs::metadata(path).ok()?;
    let exe_mtime_ms = metadata
        .modified()
        .ok()?
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX);
    let fingerprint = match crate::build_info::build_id() {
        Some(id) => format!("{id}-{}-{exe_mtime_ms}", metadata.len()),
        None => format!("{}-{exe_mtime_ms}", metadata.len()),
    };
    Some(ServerBuild {
        fingerprint,
        exe_mtime_ms,
    })
}

/// What opening a session should do about the server's build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpgradePlan {
    /// The server runs this build (or one that is not older).
    UpToDate,
    /// The server is older and can hand its panes to the new binary.
    Upgrade { from: String, to: String },
    /// The server is older but cannot live-handoff: keep today's guidance.
    Unsupported { from: String, to: String },
    /// The server is newer than the opening binary.
    ServerNewer { server: String, client: String },
}

/// Compare the running server with the opening binary.
pub(crate) fn plan(
    server_version: Option<&str>,
    capabilities: Option<&ServerCapabilities>,
    client_version: &str,
    client_build: Option<&ServerBuild>,
) -> UpgradePlan {
    plan_parts(
        server_version,
        capabilities.and_then(|capabilities| capabilities.build.as_ref()),
        capabilities.is_some_and(|capabilities| capabilities.live_handoff),
        client_version,
        client_build,
    )
}

/// [`plan`] from the server's version, build and live-handoff support.
pub(crate) fn plan_parts(
    server_version: Option<&str>,
    server_build: Option<&ServerBuild>,
    live_handoff: bool,
    client_version: &str,
    client_build: Option<&ServerBuild>,
) -> UpgradePlan {
    let server_version = server_version.unwrap_or("unknown");
    let same_version = server_version == client_version;
    let label = |version: &str, build: Option<&ServerBuild>| match build {
        Some(build) if same_version => format!("v{version} ({})", build_time(build)),
        _ => format!("v{version}"),
    };
    let from = label(server_version, server_build);
    let to = label(client_version, client_build);

    let older = match compare_versions(server_version, client_version) {
        Some(Ordering::Less) => true,
        Some(Ordering::Greater) => {
            return UpgradePlan::ServerNewer {
                server: from,
                client: to,
            }
        }
        // Same release (or versions that do not parse): the build decides.
        _ => match (server_build, client_build) {
            // A server without a build identity predates in-place upgrades.
            (None, Some(_)) => true,
            (Some(server), Some(client)) => {
                server.fingerprint != client.fingerprint
                    && server.exe_mtime_ms < client.exe_mtime_ms
            }
            (_, None) => false,
        },
    };
    if !older {
        return UpgradePlan::UpToDate;
    }
    if live_handoff {
        UpgradePlan::Upgrade { from, to }
    } else {
        UpgradePlan::Unsupported { from, to }
    }
}

/// `a` vs `b` by their numeric release part (`0.9.5` of `0.9.5-preview.7`);
/// `None` when either does not parse.
pub(crate) fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let parse = |v: &str| -> Option<Vec<u64>> {
        let base = v.trim_start_matches('v').split(['-', '+']).next()?;
        base.split('.').map(|part| part.parse().ok()).collect()
    };
    Some(parse(a)?.cmp(&parse(b)?))
}

fn build_time(build: &ServerBuild) -> String {
    let secs = i64::try_from(build.exe_mtime_ms / 1000).unwrap_or(i64::MAX);
    match time::OffsetDateTime::from_unix_timestamp(secs) {
        Ok(t) => format!(
            "built {:04}-{:02}-{:02} {:02}:{:02} UTC",
            t.year(),
            u8::from(t.month()),
            t.day(),
            t.hour(),
            t.minute()
        ),
        Err(_) => format!("build {}", build.fingerprint),
    }
}

/// Title of the toast shown after an upgrade.
pub(crate) const UPGRADED_TITLE: &str = "Session upgraded";

/// Body of that toast: with the title it reads "Session upgraded <old> → <new>, panes kept".
pub(crate) fn upgraded_body(from: &str, to: &str) -> String {
    format!("{from} → {to}, panes kept")
}

/// What happened when opening the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum UpgradeOutcome {
    /// Nothing to do, or upgrades are turned off.
    Skipped,
    Upgraded {
        from: String,
        to: String,
    },
    /// The server is older but stays as it is; the text says what to do.
    Guidance(String),
    /// The handoff failed; the old server keeps running with its panes.
    Failed {
        error: String,
        guidance: String,
    },
}

/// Side effects of an upgrade, replaceable in tests.
pub(crate) trait Handoff {
    /// Ask the running server to hand its panes to `params.import_exe`.
    fn live_handoff(&mut self, params: ServerLiveHandoffParams) -> io::Result<()>;
    /// Wait until the replacement server accepts clients.
    fn wait_ready(&mut self) -> io::Result<()>;
}

/// Carry out `plan`: hand off when the server is older and upgrades are on.
pub(crate) fn run(
    plan: UpgradePlan,
    enabled: bool,
    import_exe: Option<PathBuf>,
    guidance: impl FnOnce() -> String,
    handoff: &mut dyn Handoff,
) -> UpgradeOutcome {
    match plan {
        UpgradePlan::UpToDate => UpgradeOutcome::Skipped,
        UpgradePlan::ServerNewer { server, client } => UpgradeOutcome::Guidance(format!(
            "this binary ({client}) is older than the running server ({server}); update it to use the server's features."
        )),
        UpgradePlan::Unsupported { from, to } => UpgradeOutcome::Guidance(format!(
            "the running server ({from}) is older than this binary ({to}) and cannot be upgraded in place on this platform.\n{}",
            guidance()
        )),
        UpgradePlan::Upgrade { from, to } if !enabled => UpgradeOutcome::Guidance(format!(
            "the running server ({from}) is older than this binary ({to}); in-place session upgrade is off.\n{}",
            guidance()
        )),
        UpgradePlan::Upgrade { from, to } => {
            let params = ServerLiveHandoffParams {
                import_exe: import_exe.map(|path| path.display().to_string()),
                expected_protocol: Some(crate::protocol::PROTOCOL_VERSION),
                expected_version: Some(crate::build_info::version()),
            };
            match handoff
                .live_handoff(params)
                .and_then(|()| handoff.wait_ready())
            {
                Ok(()) => UpgradeOutcome::Upgraded { from, to },
                Err(error) => UpgradeOutcome::Failed {
                    error: error.to_string(),
                    guidance: guidance(),
                },
            }
        }
    }
}

/// Live handoff of the local session's server (the active API socket).
pub(crate) struct LocalHandoff {
    pub(crate) api_socket: PathBuf,
    pub(crate) client_socket: PathBuf,
    pub(crate) ready_timeout: Duration,
}

impl Handoff for LocalHandoff {
    fn live_handoff(&mut self, params: ServerLiveHandoffParams) -> io::Result<()> {
        let client = crate::api::client::ApiClient::for_target(
            crate::api::client::ConnectionTarget::SocketPath(self.api_socket.clone()),
        );
        let request = crate::api::schema::Request {
            id: "attach:auto-upgrade".into(),
            method: crate::api::schema::Method::ServerLiveHandoff(params),
        };
        client
            .request_value_with_timeout(&request, HANDOFF_REQUEST_TIMEOUT)
            .and_then(crate::api::client::parse_response_value)
            .map(|_| ())
            .map_err(|error| io::Error::other(error.to_string()))
    }

    fn wait_ready(&mut self) -> io::Result<()> {
        super::autodetect::wait_for_server_socket(&self.client_socket, self.ready_timeout)
    }
}

/// Report `outcome` on stderr (and queue the toast) before the client attaches.
pub(crate) fn report(outcome: &UpgradeOutcome) {
    match outcome {
        UpgradeOutcome::Skipped => {}
        UpgradeOutcome::Upgraded { from, to } => {
            let body = upgraded_body(from, to);
            tracing::info!(%body, "session upgraded in place");
            crate::client::startup_notice::set(UPGRADED_TITLE, &body);
        }
        UpgradeOutcome::Guidance(text) => eprintln!("candi: {text}"),
        UpgradeOutcome::Failed { error, guidance } => {
            eprintln!(
                "candi: upgrading the session in place failed: {error}\nThe old server keeps running with its panes.\n{guidance}"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build(fingerprint: &str, mtime: u64) -> ServerBuild {
        ServerBuild {
            fingerprint: fingerprint.into(),
            exe_mtime_ms: mtime,
        }
    }

    fn caps(live_handoff: bool, build: Option<ServerBuild>) -> ServerCapabilities {
        ServerCapabilities {
            live_handoff,
            detached_server_daemon: true,
            endpoint_protocol_generation: Some(
                crate::protocol::endpoint::ENDPOINT_PROTOCOL_GENERATION,
            ),
            surface_interest: true,
            health_check: true,
            ssh_agent_registration: false,
            build,
        }
    }

    #[derive(Default)]
    struct Fake {
        requests: Vec<ServerLiveHandoffParams>,
        fail: bool,
        waited: bool,
    }

    impl Handoff for Fake {
        fn live_handoff(&mut self, params: ServerLiveHandoffParams) -> io::Result<()> {
            self.requests.push(params);
            if self.fail {
                Err(io::Error::other("replacement server did not become ready"))
            } else {
                Ok(())
            }
        }
        fn wait_ready(&mut self) -> io::Result<()> {
            self.waited = true;
            Ok(())
        }
    }

    fn guidance() -> String {
        "Run `stop`, then run `attach` again.".into()
    }

    #[test]
    fn versions_compare_by_release_number() {
        assert_eq!(compare_versions("0.9.5", "0.10.0"), Some(Ordering::Less));
        assert_eq!(
            compare_versions("v1.2.0-preview.3", "1.2.0"),
            Some(Ordering::Equal)
        );
        assert_eq!(compare_versions("2.0", "1.9.9"), Some(Ordering::Greater));
        assert_eq!(compare_versions("unknown", "1.0"), None);
    }

    #[test]
    fn older_version_with_live_handoff_plans_an_upgrade() {
        let plan = plan(
            Some("0.9.4"),
            Some(&caps(true, Some(build("a", 1)))),
            "0.9.5",
            Some(&build("b", 2)),
        );
        assert_eq!(
            plan,
            UpgradePlan::Upgrade {
                from: "v0.9.4".into(),
                to: "v0.9.5".into()
            }
        );
    }

    #[test]
    fn same_version_older_build_plans_an_upgrade() {
        let plan = plan(
            Some("0.9.5"),
            Some(&caps(true, Some(build("a", 1_000)))),
            "0.9.5",
            Some(&build("b", 2_000_000)),
        );
        assert!(matches!(plan, UpgradePlan::Upgrade { .. }), "{plan:?}");
    }

    #[test]
    fn server_without_build_identity_is_older() {
        let plan = plan(
            Some("0.9.5"),
            Some(&caps(true, None)),
            "0.9.5",
            Some(&build("b", 2)),
        );
        assert!(matches!(plan, UpgradePlan::Upgrade { .. }), "{plan:?}");
    }

    #[test]
    fn equal_build_does_not_upgrade() {
        let same = build("a", 1);
        assert_eq!(
            plan(
                Some("0.9.5"),
                Some(&caps(true, Some(same.clone()))),
                "0.9.5",
                Some(&same)
            ),
            UpgradePlan::UpToDate
        );
        // A newer server build than the opening binary is not downgraded.
        assert_eq!(
            plan(
                Some("0.9.5"),
                Some(&caps(true, Some(build("new", 9)))),
                "0.9.5",
                Some(&build("old", 1))
            ),
            UpgradePlan::UpToDate
        );
    }

    #[test]
    fn newer_server_version_warns_instead_of_upgrading() {
        let plan = plan(Some("1.0.0"), Some(&caps(true, None)), "0.9.5", None);
        assert!(matches!(plan, UpgradePlan::ServerNewer { .. }), "{plan:?}");
        let mut fake = Fake::default();
        let outcome = run(plan, true, None, guidance, &mut fake);
        assert!(
            matches!(outcome, UpgradeOutcome::Guidance(ref text) if text.contains("older than the running server"))
        );
        assert!(fake.requests.is_empty());
    }

    #[test]
    fn version_mismatch_sends_a_handoff_request_to_the_new_binary() {
        let plan = plan(
            Some("0.9.4"),
            Some(&caps(true, None)),
            "0.9.5",
            Some(&build("b", 2)),
        );
        let mut fake = Fake::default();
        let outcome = run(
            plan,
            true,
            Some(PathBuf::from("/usr/local/bin/jonggrang")),
            guidance,
            &mut fake,
        );
        assert_eq!(
            outcome,
            UpgradeOutcome::Upgraded {
                from: "v0.9.4".into(),
                to: "v0.9.5".into()
            }
        );
        assert_eq!(fake.requests.len(), 1);
        assert_eq!(
            fake.requests[0].import_exe.as_deref(),
            Some("/usr/local/bin/jonggrang")
        );
        assert_eq!(
            fake.requests[0].expected_protocol,
            Some(crate::protocol::PROTOCOL_VERSION)
        );
        assert!(fake.waited);
        assert_eq!(
            format!("{UPGRADED_TITLE} {}", upgraded_body("v0.9.4", "v0.9.5")),
            "Session upgraded v0.9.4 → v0.9.5, panes kept"
        );
    }

    #[test]
    fn equal_version_sends_no_handoff_request() {
        let same = build("a", 1);
        let plan = plan(
            Some("0.9.5"),
            Some(&caps(true, Some(same.clone()))),
            "0.9.5",
            Some(&same),
        );
        let mut fake = Fake::default();
        assert_eq!(
            run(plan, true, None, guidance, &mut fake),
            UpgradeOutcome::Skipped
        );
        assert!(fake.requests.is_empty());
    }

    #[test]
    fn server_without_live_handoff_falls_back_to_guidance() {
        let plan = plan(
            Some("0.9.4"),
            Some(&caps(false, None)),
            "0.9.5",
            Some(&build("b", 2)),
        );
        assert!(matches!(plan, UpgradePlan::Unsupported { .. }));
        let mut fake = Fake::default();
        let outcome = run(plan, true, None, guidance, &mut fake);
        assert!(
            matches!(outcome, UpgradeOutcome::Guidance(ref text) if text.contains("Run `stop`")),
            "{outcome:?}"
        );
        assert!(fake.requests.is_empty());
    }

    #[test]
    fn failed_handoff_keeps_the_old_server_and_gives_guidance() {
        let plan = plan(
            Some("0.9.4"),
            Some(&caps(true, None)),
            "0.9.5",
            Some(&build("b", 2)),
        );
        let mut fake = Fake {
            fail: true,
            ..Fake::default()
        };
        let outcome = run(plan, true, None, guidance, &mut fake);
        match outcome {
            UpgradeOutcome::Failed { error, guidance } => {
                assert!(error.contains("did not become ready"));
                assert!(guidance.contains("Run `stop`"));
            }
            other => panic!("expected failure, got {other:?}"),
        }
        // No wait for a replacement and no second attempt: the attach goes on
        // against the old server, which rolled the handoff back.
        assert!(!fake.waited);
        assert_eq!(fake.requests.len(), 1);
    }

    #[test]
    fn opt_out_skips_the_upgrade() {
        let plan = plan(
            Some("0.9.4"),
            Some(&caps(true, None)),
            "0.9.5",
            Some(&build("b", 2)),
        );
        let mut fake = Fake::default();
        let outcome = run(plan, false, None, guidance, &mut fake);
        assert!(
            matches!(outcome, UpgradeOutcome::Guidance(ref text) if text.contains("upgrade is off") && text.contains("Run `stop`")),
            "{outcome:?}"
        );
        assert!(fake.requests.is_empty());
    }

    #[test]
    fn config_flag_and_env_each_opt_out() {
        assert!(enabled_with(true, false, false));
        assert!(!enabled_with(false, false, false));
        assert!(!enabled_with(true, true, false));
        assert!(!enabled_with(true, false, true));
    }

    #[test]
    fn own_build_is_readable() {
        let build = own_build().expect("test binary has a build identity");
        assert!(build.exe_mtime_ms > 0);
        assert!(!build.fingerprint.is_empty());
    }
}

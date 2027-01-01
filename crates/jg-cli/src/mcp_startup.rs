//! `jonggrang mcp --operator` startup: every failure before the server
//! serves is a [`StartupError`] (one JSON line on stderr and its own exit
//! status, docs/operator-mcp.md "Startup failures").

use jg_mcp::operator::{OperatorConfig, OperatorFlags};
use jg_mcp::operator_startup::{StartupCode, StartupError};
use std::ffi::OsString;
use std::path::Path;

/// The `operator:` block of the global team file's text. A file that is
/// not YAML is a `config` failure (the lenient reader used by agents
/// ignores it).
pub fn operator_block_of(
    text: &str,
    path: &Path,
) -> Result<Option<serde_json::Value>, StartupError> {
    let v: serde_yaml::Value = serde_yaml::from_str(text).map_err(|e| {
        StartupError::new(
            StartupCode::Config,
            format!("{} is not valid YAML: {e}", path.display()),
            "fix or move the global team file (jonggrang onboard --check)",
        )
    })?;
    let Some(block) = v.get("operator") else {
        return Ok(None);
    };
    serde_json::to_value(block).map(Some).map_err(|e| {
        StartupError::new(
            StartupCode::Config,
            format!("{}: operator: block: {e}", path.display()),
            "fix the operator: block of the global team file",
        )
    })
}

/// The `operator:` block of the global team file, if the file exists.
pub fn operator_block() -> Result<Option<serde_json::Value>, StartupError> {
    let Some(path) = crate::team::global_path() else {
        return Ok(None);
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => operator_block_of(&text, &path),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(StartupError::new(
            StartupCode::Config,
            format!("cannot read {}: {e}", path.display()),
            "check the global team file's permissions",
        )),
    }
}

/// Every `--project` root must exist (a typo must not become an empty
/// scope). `~` is expanded against `home`.
pub fn check_projects(projects: &[String], home: Option<&Path>) -> Result<(), StartupError> {
    for p in projects.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        let path = match (p.strip_prefix('~'), home) {
            (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
                h.join(rest.trim_start_matches('/'))
            }
            _ => Path::new(p).to_path_buf(),
        };
        if !path.is_dir() {
            return Err(StartupError::new(
                StartupCode::NoProject,
                format!("--project {p}: no such directory on this host"),
                "pass the project root as it is on the host (see the projects tool or `jonggrang projects`)",
            ));
        }
    }
    Ok(())
}

/// The server's settings from the flags and the team file's block.
pub fn resolve(
    block: Option<&serde_json::Value>,
    flags: &OperatorFlags,
    default_session: &str,
) -> Result<OperatorConfig, StartupError> {
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from);
    check_projects(&flags.projects, home.as_deref())?;
    OperatorConfig::resolve(block, flags, default_session)
        .map_err(|msg| StartupError::from_resolve(flags, &msg))
}

/// True for a `jonggrang mcp --operator …` command line.
pub fn is_operator_invocation(args: &[OsString]) -> bool {
    let mut rest = args.iter().skip(1).map(|a| a.to_string_lossy());
    let first_cmd = rest.by_ref().find(|a| !a.starts_with('-'));
    first_cmd.as_deref() == Some("mcp") && args.iter().any(|a| a == "--operator")
}

/// The startup error of a command line clap refused, for `mcp --operator`
/// only (help and version output stay clap's). A flag the host does not
/// know means the client is newer than the host: `version`.
pub fn clap_error(e: &clap::Error, args: &[OsString]) -> Option<StartupError> {
    use clap::error::ErrorKind;
    if !is_operator_invocation(args)
        || matches!(
            e.kind(),
            ErrorKind::DisplayHelp
                | ErrorKind::DisplayVersion
                | ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand
        )
    {
        return None;
    }
    let text = e.render().to_string();
    let first = text.lines().next().unwrap_or_default();
    let msg = first
        .strip_prefix("error: ")
        .unwrap_or(first)
        .trim()
        .to_string();
    Some(match e.kind() {
        ErrorKind::UnknownArgument | ErrorKind::InvalidSubcommand => StartupError::new(
            StartupCode::Version,
            msg,
            format!(
                "this host runs jonggrang {}: update it (jonggrang update), or drop the flag",
                env!("CARGO_PKG_VERSION")
            ),
        ),
        _ => StartupError::new(StartupCode::Usage, msg, "see jonggrang mcp --help"),
    })
}

/// A failure while serving that ends the server before its first reply.
pub fn internal(e: impl std::fmt::Display) -> StartupError {
    StartupError::new(
        StartupCode::Internal,
        e.to_string(),
        "report it with the host's jonggrang version (jonggrang --version)",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    fn os(a: &[&str]) -> Vec<OsString> {
        a.iter().map(OsString::from).collect()
    }

    fn clap_of(args: &[&str]) -> Option<StartupError> {
        let e = crate::Cli::try_parse_from(os(args))
            .err()
            .expect("a parse error");
        clap_error(&e, &os(args))
    }

    /// The line and exit status a client sees for each failure class.
    fn seen(e: &StartupError) -> (String, i32) {
        let v: serde_json::Value = serde_json::from_str(&e.line()).unwrap();
        (
            v["jonggrang_error"]["code"].as_str().unwrap().to_string(),
            e.code.exit_code(),
        )
    }

    #[test]
    fn mcp_operator_unknown_flag_is_version_other_usage() {
        let e = clap_of(&["jonggrang", "mcp", "--operator", "--from-the-future"]).unwrap();
        assert_eq!(seen(&e), ("version".into(), 83));
        assert!(e.message.contains("--from-the-future"), "{e:?}");
        let e = clap_of(&["jonggrang", "mcp", "--operator", "--mode"]).unwrap();
        assert_eq!(seen(&e), ("usage".into(), 87));
        // Not the operator, or help: clap's own output.
        assert!(clap_of(&["jonggrang", "task", "show"]).is_none());
        assert!(clap_of(&["jonggrang", "mcp", "--operator", "--help"]).is_none());
        assert!(!is_operator_invocation(&os(&[
            "jonggrang",
            "task",
            "mcp",
            "--operator"
        ])));
        assert!(is_operator_invocation(&os(&[
            "jonggrang",
            "--json",
            "mcp",
            "--operator"
        ])));
    }

    #[test]
    fn mcp_operator_config_failures() {
        let p = Path::new("/h/.config/jonggrang/jonggrang.yaml");
        let e = operator_block_of("operator: [unclosed", p).unwrap_err();
        assert_eq!(seen(&e), ("config".into(), 85));
        assert_eq!(operator_block_of("team: {}\n", p).unwrap(), None);
        let block = operator_block_of("operator:\n  mode: god\n", p).unwrap();
        let e = resolve(block.as_ref(), &OperatorFlags::default(), "default").unwrap_err();
        assert_eq!(seen(&e), ("config".into(), 85));
    }

    #[test]
    fn mcp_operator_mode_failures() {
        let flags = OperatorFlags {
            mode: Some("root".into()),
            ..Default::default()
        };
        let e = resolve(None, &flags, "default").unwrap_err();
        assert_eq!(seen(&e), ("mode".into(), 84));
        let flags = OperatorFlags {
            session: Some("other".into()),
            sessions: vec!["work".into()],
            ..Default::default()
        };
        let e = resolve(None, &flags, "default").unwrap_err();
        assert_eq!(seen(&e), ("mode".into(), 84));
    }

    #[test]
    fn mcp_operator_missing_project() {
        let dir = std::env::temp_dir();
        let home = dir.clone();
        let ok = [dir.display().to_string(), "~".to_string()];
        assert!(check_projects(&ok, Some(&home)).is_ok());
        let bad = ["/no/such/jonggrang/project".to_string()];
        let e = check_projects(&bad, Some(&home)).unwrap_err();
        assert_eq!(seen(&e), ("no_project".into(), 80));
        assert!(e.message.contains("/no/such/jonggrang/project"));
    }

    #[test]
    fn mcp_operator_internal() {
        let e = internal("stdout closed");
        assert_eq!(seen(&e), ("internal".into(), 88));
        assert!(!e.hint.is_empty());
    }
}

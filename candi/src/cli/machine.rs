use std::io::IsTerminal as _;

use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::{Attribute, SetAttribute};
use crossterm::{cursor, execute, terminal};
use serde::Serialize;

use crate::client::endpoint::{EndpointCatalog, ProfileId, MAX_LABEL_BYTES};

const HELP: &str = r#"Usage:
  jonggrang machine list [--json]
  jonggrang machine status [<label-or-id>] [--json]
  jonggrang machine reconnect <label-or-id> [--json]
  jonggrang machine add <ssh-target> [--label <label>] [--remote-session <name>] [--json]
  jonggrang machine rename <profile-id> --label <label> [--json]
  jonggrang machine remove <profile-id> [--json]
  jonggrang machine enable <profile-id> [--json]
  jonggrang machine disable <profile-id> [--json]

With --json every command prints one JSON document on stdout; an error
prints {"error": "..."} on stdout and exits non-zero.

Add prepares the remote Candi installation and starts its server before saving.
Missing or incompatible installations require approval in an interactive terminal.
Changes apply automatically to open local Candi clients.
Removing or disabling a machine leaves its remote sessions running.
Saved machines contain only a label, SSH target, explicit Candi session, and enabled state.
SSH credentials and key material remain owned by OpenSSH."#;

#[derive(Serialize)]
struct MachineListRow<'a> {
    id: &'a str,
    label: &'a str,
    target: &'a str,
    session: &'a str,
    enabled: bool,
    selected: bool,
}

/// A finished machine command: its JSON document, its text and its exit code.
#[derive(Debug)]
struct Done {
    doc: serde_json::Value,
    text: String,
    code: i32,
}

impl Done {
    fn ok(doc: serde_json::Value, text: impl Into<String>) -> Self {
        Self {
            doc,
            text: text.into(),
            code: 0,
        }
    }
}

/// A failed machine command. `prefixed` messages read `error: …` as text.
#[derive(Debug, PartialEq, Eq)]
struct Fail {
    code: i32,
    message: String,
    prefixed: bool,
}

impl Fail {
    /// Printed as is (usage lines, "not found"), exit `code`.
    fn plain(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            prefixed: false,
        }
    }

    fn usage(message: impl Into<String>) -> Self {
        Self::plain(2, message)
    }

    /// Printed as `error: …` in text mode, exit `code`.
    fn error(code: i32, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            prefixed: true,
        }
    }

    fn json(&self) -> String {
        serde_json::json!({ "error": self.message }).to_string()
    }
}

type Outcome = std::io::Result<Result<Done, Fail>>;

/// Prints an outcome: text on stdout/stderr, or with `--json` one document
/// (or `{"error": …}`) on stdout.
fn report(json: bool, outcome: Result<Done, Fail>) -> std::io::Result<i32> {
    match outcome {
        Ok(done) => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&done.doc).map_err(std::io::Error::other)?
                );
            } else {
                println!("{}", done.text);
            }
            Ok(done.code)
        }
        Err(fail) => {
            if json {
                println!("{}", fail.json());
            } else if fail.prefixed {
                eprintln!("error: {}", fail.message);
            } else {
                eprintln!("{}", fail.message);
            }
            Ok(fail.code)
        }
    }
}

/// Takes every `--json` out of `args`: the machine commands accept it anywhere.
fn split_json(args: &[String]) -> (bool, Vec<String>) {
    let json = args.iter().any(|arg| arg == "--json");
    let rest = args
        .iter()
        .filter(|arg| *arg != "--json")
        .cloned()
        .collect();
    (json, rest)
}

pub(super) fn run_machine_command(args: &[String]) -> std::io::Result<i32> {
    let (json, args) = split_json(args);
    let rest = args.get(1..).unwrap_or_default();
    let outcome = match args.first().map(String::as_str) {
        Some("list") => list(rest),
        Some("status") => status(rest),
        Some("reconnect") => reconnect(rest),
        Some("add") => add(rest),
        Some("rename") => rename(rest),
        Some("remove") => remove(rest),
        Some("enable") => set_enabled(rest, true),
        Some("disable") => set_enabled(rest, false),
        Some("help" | "--help" | "-h") => {
            println!("{HELP}");
            return Ok(0);
        }
        other if json => Ok(Err(Fail::usage(match other {
            Some(command) => format!("unknown machine command: {command}"),
            None => "missing machine command: see jonggrang machine --help".to_owned(),
        }))),
        _ => {
            eprintln!("{HELP}");
            return Ok(2);
        }
    };
    match outcome {
        Ok(outcome) => report(json, outcome),
        Err(error) if json => report(json, Err(Fail::error(1, error.to_string()))),
        Err(error) => Err(error),
    }
}

fn list(args: &[String]) -> Outcome {
    if !args.is_empty() {
        return Ok(Err(Fail::usage("usage: jonggrang machine list [--json]")));
    }
    Ok(Ok(list_done(&load_catalog()?)))
}

fn list_done(catalog: &EndpointCatalog) -> Done {
    let rows = catalog
        .ssh
        .iter()
        .map(|profile| MachineListRow {
            id: profile.id.as_str(),
            label: &profile.label,
            target: &profile.target,
            session: &profile.session,
            enabled: profile.enabled,
            selected: catalog.selected_profile.as_ref() == Some(&profile.id),
        })
        .collect::<Vec<_>>();
    let text = if rows.is_empty() {
        "No saved SSH machines.".to_owned()
    } else {
        rows.iter()
            .map(|row| {
                let state = if row.enabled { "enabled" } else { "disabled" };
                format!(
                    "{}\t{}\t{}\t{}\t{}",
                    row.id, row.label, row.target, row.session, state
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    Done::ok(serde_json::json!(rows), text)
}

#[derive(Serialize)]
struct MachineStatusRow<'a> {
    id: &'a str,
    label: &'a str,
    status: &'static str,
    error: Option<String>,
}

fn status(args: &[String]) -> Outcome {
    let mut selector = None;
    for arg in args {
        if !arg.starts_with('-') && selector.is_none() {
            selector = Some(arg.as_str());
        } else {
            return Ok(Err(Fail::usage(
                "usage: jonggrang machine status [<label-or-id>] [--json]",
            )));
        }
    }
    let catalog = load_catalog()?;
    let profiles = match selector {
        Some(selector) => match super::target::resolve_machine(&catalog.ssh, selector) {
            Ok(profile) => vec![profile],
            Err(error) => return Ok(Err(Fail::plain(2, error))),
        },
        None => catalog.ssh.iter().collect(),
    };
    let rows = profiles
        .into_iter()
        .map(|profile| {
            let (status, error) = if !profile.enabled {
                ("disabled", None)
            } else {
                match crate::remote::check_saved_ssh(&profile.target, &profile.session) {
                    Ok(()) => ("reachable", None),
                    Err(error) => {
                        let message = error.to_string();
                        let status = if crate::remote::ssh_error_requires_authentication(&message) {
                            "auth required"
                        } else {
                            "error"
                        };
                        (status, Some(message))
                    }
                }
            };
            MachineStatusRow {
                id: profile.id.as_str(),
                label: &profile.label,
                status,
                error,
            }
        })
        .collect::<Vec<_>>();
    let mut lines = Vec::new();
    for row in &rows {
        lines.push(format!("{}\t{}\t{}", row.id, row.label, row.status));
        if let Some(error) = &row.error {
            lines.push(format!("  {}", error.escape_debug()));
        }
    }
    if rows.is_empty() {
        lines.push("No saved SSH machines.".to_owned());
    }
    Ok(Ok(Done {
        doc: serde_json::json!(rows),
        text: lines.join("\n"),
        code: i32::from(rows.iter().any(|row| row.error.is_some())),
    }))
}

fn reconnect(args: &[String]) -> Outcome {
    use std::io::IsTerminal;
    let [selector] = args else {
        return Ok(Err(Fail::usage(
            "usage: jonggrang machine reconnect <label-or-id> [--json]",
        )));
    };
    let catalog = load_catalog()?;
    let profile = match super::target::resolve_machine(&catalog.ssh, selector) {
        Ok(profile) => profile,
        Err(error) => return Ok(Err(Fail::plain(2, error))),
    };
    if !std::io::stdin().is_terminal() {
        return Ok(Err(Fail::plain(2, "reconnect requires an interactive terminal; use jonggrang machine status for noninteractive checks")));
    }
    let mut authentication = crate::remote::ssh_authentication_command(&profile.target)?;
    if !authentication.command.status()?.success() {
        return Ok(Err(Fail::plain(
            1,
            "SSH authentication failed; the saved machine was not changed.",
        )));
    }
    crate::remote::check_saved_ssh(&profile.target, &profile.session)?;
    Ok(Ok(reconnect_done(profile.id.as_str(), &profile.label)))
}

fn reconnect_done(id: &str, label: &str) -> Done {
    Done::ok(
        serde_json::json!({ "id": id, "label": label, "status": "reachable" }),
        format!("Machine {id} is reachable. Open Candi clients retry within 30 seconds."),
    )
}

#[derive(Debug, PartialEq, Eq)]
struct AddArgs {
    target: String,
    label: Option<String>,
    session: Option<String>,
}

fn parse_add_args(args: &[String]) -> Result<AddArgs, String> {
    let args = super::expand_equals_args(args, &["--label", "--remote-session"]);
    let mut target = None;
    let mut label = None;
    let mut session = None;
    let mut index = 0;
    while index < args.len() {
        let (name, value) = match args[index].as_str() {
            "--label" | "--remote-session" => {
                let Some(value) = args.get(index + 1) else {
                    return Err(format!("missing value for {}", args[index]));
                };
                index += 2;
                (args[index - 2].as_str(), value.clone())
            }
            positional if !positional.starts_with('-') && target.is_none() => {
                target = Some(positional.to_owned());
                index += 1;
                continue;
            }
            unknown => {
                return Err(format!("unknown machine add option: {unknown}"));
            }
        };
        match name {
            "--label" if label.is_none() => label = Some(value),
            "--remote-session" if session.is_none() => session = Some(value),
            "--remote-session" => {
                return Err("--remote-session can only be specified once".into());
            }
            "--label" => {
                return Err("--label can only be specified once".into());
            }
            _ => unreachable!("validated machine add option"),
        }
    }
    let target = target.ok_or_else(|| {
        "usage: jonggrang machine add <ssh-target> [--label <label>] [--remote-session <name>]"
            .to_owned()
    })?;
    Ok(AddArgs {
        target,
        label,
        session,
    })
}

/// Names the machine after the SSH host, plus the session when it is not the default.
fn default_label(target: &str, session: &str) -> String {
    let url = target
        .strip_prefix("ssh://")
        .map(|authority| authority.trim_end_matches('/'));
    let authority = url.unwrap_or(target);
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = match (url, host.strip_prefix('[')) {
        (Some(_), Some(bracketed)) => bracketed.split_once(']').map_or(host, |(ip, _)| ip),
        (Some(_), None) => host.split_once(':').map_or(host, |(host, _)| host),
        (None, _) => host,
    };
    if session == crate::session::DEFAULT_SESSION_NAME {
        host.to_owned()
    } else {
        format!("{host}/{session}")
    }
}

fn check_default_label(catalog: &EndpointCatalog, label: &str) -> Result<(), String> {
    if label.len() > MAX_LABEL_BYTES {
        return Err(format!(
            "default machine name '{label}' is longer than {MAX_LABEL_BYTES} bytes; pass --label to choose a name"
        ));
    }
    if catalog.ssh.iter().any(|profile| profile.label == label) {
        return Err(format!(
            "a machine named '{label}' already exists; pass --label to choose another name"
        ));
    }
    Ok(())
}

fn add(args: &[String]) -> Outcome {
    let AddArgs {
        target,
        label,
        session,
    } = match parse_add_args(args) {
        Ok(args) => args,
        Err(error) => return Ok(Err(Fail::usage(error))),
    };
    let mut setup = None;
    let session =
        if session.is_none() && std::io::stdin().is_terminal() && std::io::stderr().is_terminal() {
            let discovered = (|| {
                let connection = crate::remote::SavedSshSetup::connect(&target)?;
                let sessions = connection.running_sessions()?;
                let session = select_remote_session(&sessions, &target)?;
                setup = Some(connection);
                Ok::<_, std::io::Error>(session)
            })();
            match discovered {
                Ok(session) => session,
                Err(error) => {
                    crate::remote::print_saved_ssh_error_hint(&error, &target);
                    return Ok(Err(Fail::error(
                        1,
                        format!("{error}; machine was not saved"),
                    )));
                }
            }
        } else {
            session.unwrap_or_else(|| crate::session::DEFAULT_SESSION_NAME.to_owned())
        };
    let label_is_default = label.is_none();
    let label = label.unwrap_or_else(|| default_label(&target, &session));
    let mut catalog = load_catalog()?;
    if label_is_default {
        if let Err(error) = check_default_label(&catalog, &label) {
            return Ok(Err(Fail::error(2, error)));
        }
    }
    if let Err(error) = catalog.add_ssh(label.clone(), &target, session.clone()) {
        return Ok(Err(Fail::error(2, error)));
    }
    let metadata = match setup
        .map(Ok)
        .unwrap_or_else(|| crate::remote::SavedSshSetup::connect(&target))
        .and_then(|setup| setup.prepare(&session))
    {
        Ok(metadata) => metadata,
        Err(error) => {
            crate::remote::print_saved_ssh_error_hint(&error, &target);
            return Ok(Err(Fail::error(
                1,
                format!("{error}; machine was not saved"),
            )));
        }
    };
    // Setup can wait for human approval. Do not overwrite catalog edits made meanwhile.
    let mut catalog = load_catalog().map_err(|error| {
        std::io::Error::other(format!(
            "remote prepared, but machine was not saved: {error}"
        ))
    })?;
    if label_is_default {
        if let Err(error) = check_default_label(&catalog, &label) {
            return Ok(Err(Fail::error(
                2,
                format!("{error}; machine was not saved"),
            )));
        }
    }
    let id = match catalog.add_ssh(label.clone(), &target, &session) {
        Ok(id) => id,
        Err(error) => return Ok(Err(Fail::error(2, error))),
    };
    store_catalog(&catalog).map_err(|error| {
        std::io::Error::other(format!(
            "remote prepared, but machine was not saved: {error}"
        ))
    })?;
    if let Some(metadata) = metadata {
        crate::client::endpoint::SshMetadataCache::new(id.as_str(), &target, &session)?
            .store(&metadata);
    }
    Ok(Ok(add_done(id.as_str(), &label, &target, &session)))
}

fn add_done(id: &str, label: &str, target: &str, session: &str) -> Done {
    Done::ok(
        serde_json::json!({
            "id": id,
            "label": label,
            "target": target,
            "session": session,
            "enabled": true,
        }),
        format!("Saved SSH machine {id}. Remote server is ready.\nOpen Candi clients connect automatically."),
    )
}

fn select_remote_session(sessions: &[String], target: &str) -> std::io::Result<String> {
    match sessions {
        [] => return Ok(crate::session::DEFAULT_SESSION_NAME.to_owned()),
        [session] => return Ok(session.clone()),
        _ => {}
    }

    let _raw_mode = RawModeGuard::enable()?;
    let mut output = std::io::stderr();
    let mut selected = 0;
    render_remote_session_picker(&mut output, target, sessions, selected, false)?;
    loop {
        let Event::Key(key) = crossterm::event::read()? else {
            continue;
        };
        if !matches!(key.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            continue;
        }
        match key.code {
            KeyCode::Up => selected = selected.checked_sub(1).unwrap_or(sessions.len() - 1),
            KeyCode::Down => selected = (selected + 1) % sessions.len(),
            KeyCode::Enter => return Ok(sessions[selected].clone()),
            KeyCode::Esc => break,
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
            _ => continue,
        }
        render_remote_session_picker(&mut output, target, sessions, selected, true)?;
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::Interrupted,
        "remote session selection cancelled",
    ))
}

struct RawModeGuard;

impl RawModeGuard {
    fn enable() -> std::io::Result<Self> {
        terminal::enable_raw_mode()?;
        Ok(Self)
    }
}

impl Drop for RawModeGuard {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
    }
}

fn render_remote_session_picker(
    output: &mut impl std::io::Write,
    target: &str,
    sessions: &[String],
    selected: usize,
    redraw: bool,
) -> std::io::Result<()> {
    if redraw {
        execute!(output, cursor::MoveUp((sessions.len() + 2) as u16))?;
    }
    execute!(output, terminal::Clear(terminal::ClearType::CurrentLine))?;
    write!(output, "Running sessions on {target}:\r\n")?;
    for (index, session) in sessions.iter().enumerate() {
        execute!(output, terminal::Clear(terminal::ClearType::CurrentLine))?;
        if index == selected {
            execute!(output, SetAttribute(Attribute::Bold))?;
            write!(output, "> {session}")?;
            execute!(output, SetAttribute(Attribute::Reset))?;
            write!(output, "\r\n")?;
        } else {
            write!(output, "  {session}\r\n")?;
        }
    }
    execute!(output, terminal::Clear(terminal::ClearType::CurrentLine))?;
    write!(output, "↑/↓ select · Enter confirm · Esc cancel\r\n")?;
    output.flush()
}

const RENAME_USAGE: &str = "usage: jonggrang machine rename <profile-id> --label <label> [--json]";

fn parse_rename_args(args: &[String]) -> Result<(ProfileId, String), Fail> {
    let args = super::expand_equals_args(args, &["--label"]);
    let [raw_id, flag, label] = args.as_slice() else {
        return Err(Fail::usage(RENAME_USAGE));
    };
    if flag != "--label" {
        return Err(Fail::usage(RENAME_USAGE));
    }
    let id = ProfileId::parse(raw_id.clone()).map_err(|error| Fail::error(2, error))?;
    Ok((id, label.clone()))
}

fn rename(args: &[String]) -> Outcome {
    let (id, label) = match parse_rename_args(args) {
        Ok(parsed) => parsed,
        Err(fail) => return Ok(Err(fail)),
    };
    let mut catalog = load_catalog()?;
    let outcome = rename_in(&mut catalog, &id, &label);
    if outcome.is_ok() {
        store_catalog(&catalog)?;
    }
    Ok(outcome)
}

fn rename_in(catalog: &mut EndpointCatalog, id: &ProfileId, label: &str) -> Result<Done, Fail> {
    match catalog.rename_ssh(id, label) {
        Ok(true) => Ok(Done::ok(
            serde_json::json!({ "id": id.as_str(), "label": label }),
            format!("Renamed SSH machine {id}."),
        )),
        Ok(false) => Err(not_found(id)),
        Err(error) => Err(Fail::error(2, error)),
    }
}

fn not_found(id: &ProfileId) -> Fail {
    Fail::plain(1, format!("machine profile {id} was not found"))
}

fn remove(args: &[String]) -> Outcome {
    let id = match one_profile_id(
        args,
        "usage: jonggrang machine remove <profile-id> [--json]",
    ) {
        Ok(id) => id,
        Err(fail) => return Ok(Err(fail)),
    };
    let mut catalog = load_catalog()?;
    let previous_selection = catalog.selected_profile.clone();
    let metadata_cache = catalog
        .ssh
        .iter()
        .find(|profile| profile.id == id)
        .map(|profile| {
            crate::client::endpoint::SshMetadataCache::new(
                id.as_str(),
                &profile.target,
                &profile.session,
            )
        })
        .transpose()?;
    let outcome = remove_in(&mut catalog, &id);
    if outcome.is_ok() {
        store_catalog(&catalog)?;
        if let Some(cache) = metadata_cache {
            cache.invalidate();
        }
        if catalog.selected_profile != previous_selection {
            catalog.store_selection().map_err(std::io::Error::other)?;
        }
    }
    Ok(outcome)
}

fn remove_in(catalog: &mut EndpointCatalog, id: &ProfileId) -> Result<Done, Fail> {
    if !catalog.remove_ssh(id) {
        return Err(not_found(id));
    }
    Ok(Done::ok(
        serde_json::json!({ "id": id.as_str(), "removed": true }),
        format!("Removed SSH machine {id}."),
    ))
}

fn set_enabled(args: &[String], enabled: bool) -> Outcome {
    let action = if enabled { "enable" } else { "disable" };
    let usage = format!("usage: jonggrang machine {action} <profile-id> [--json]");
    let id = match one_profile_id(args, &usage) {
        Ok(id) => id,
        Err(fail) => return Ok(Err(fail)),
    };
    let mut catalog = load_catalog()?;
    let previous_selection = catalog.selected_profile.clone();
    let outcome = set_enabled_in(&mut catalog, &id, enabled);
    if outcome.is_ok() {
        store_catalog(&catalog)?;
        if catalog.selected_profile != previous_selection {
            catalog.store_selection().map_err(std::io::Error::other)?;
        }
    }
    Ok(outcome)
}

fn set_enabled_in(
    catalog: &mut EndpointCatalog,
    id: &ProfileId,
    enabled: bool,
) -> Result<Done, Fail> {
    if !catalog.set_enabled(id, enabled) {
        return Err(not_found(id));
    }
    Ok(Done::ok(
        serde_json::json!({ "id": id.as_str(), "enabled": enabled }),
        format!(
            "{} SSH machine {id}.",
            if enabled { "Enabled" } else { "Disabled" }
        ),
    ))
}

fn one_profile_id(args: &[String], usage: &str) -> Result<ProfileId, Fail> {
    let [raw] = args else {
        return Err(Fail::usage(usage));
    };
    ProfileId::parse(raw.clone()).map_err(|error| Fail::error(2, error))
}

fn load_catalog() -> std::io::Result<EndpointCatalog> {
    EndpointCatalog::load().map_err(std::io::Error::other)
}

fn store_catalog(catalog: &EndpointCatalog) -> std::io::Result<()> {
    catalog.store_profiles().map_err(std::io::Error::other)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_parser_preserves_values_across_argument_orders() {
        for (args, session) in [
            (vec!["--label", "coder", "workstation.coder"], None),
            (vec!["workstation.coder", "--label", "coder"], None),
            (
                vec![
                    "--remote-session",
                    "agents",
                    "workstation.coder",
                    "--label",
                    "coder",
                ],
                Some("agents"),
            ),
            (
                vec![
                    "--label=coder",
                    "--remote-session=agents",
                    "workstation.coder",
                ],
                Some("agents"),
            ),
        ] {
            let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert_eq!(
                parse_add_args(&args).unwrap(),
                AddArgs {
                    target: "workstation.coder".into(),
                    label: Some("coder".into()),
                    session: session.map(str::to_owned),
                },
                "{args:?}"
            );
        }
    }

    #[test]
    fn add_parser_leaves_label_unset_without_flag() {
        let parsed = parse_add_args(&["workstation.coder".to_owned()]).unwrap();
        assert_eq!(parsed.label, None);
        assert_eq!(parsed.session, None);
    }

    #[test]
    fn default_label_uses_ssh_host_and_non_default_session() {
        for (target, session, label) in [
            ("workbox", "default", "workbox"),
            ("dev@workbox", "default", "workbox"),
            ("workbox", "agents", "workbox/agents"),
            ("ssh://workbox", "default", "workbox"),
            ("ssh://dev@workbox:2222", "default", "workbox"),
            ("ssh://dev@[::1]:2222", "agents", "::1/agents"),
            ("ssh://dev@workbox/", "default", "workbox"),
            ("ssh://dev@workbox:2222/", "agents", "workbox/agents"),
        ] {
            assert_eq!(default_label(target, session), label, "{target} {session}");
        }
    }

    #[test]
    fn default_label_must_be_unique_and_fit() {
        let mut catalog = EndpointCatalog::default();
        catalog.add_ssh("workbox", "workbox", "default").unwrap();

        assert!(check_default_label(&catalog, "workbox/agents").is_ok());
        let duplicate = check_default_label(&catalog, "workbox").unwrap_err();
        assert!(duplicate.contains("--label"), "{duplicate}");
        let long = check_default_label(&catalog, &"h".repeat(MAX_LABEL_BYTES + 1)).unwrap_err();
        assert!(long.contains("--label"), "{long}");
    }

    #[test]
    fn add_parser_rejects_incomplete_duplicate_and_extra_arguments() {
        for args in [
            vec![],
            vec!["--label", "coder"],
            vec!["workstation.coder", "--label"],
            vec!["workstation.coder", "--label", "coder", "--remote-session"],
            vec!["--label", "coder", "--label", "other", "workstation.coder"],
            vec![
                "workstation.coder",
                "--label",
                "coder",
                "--remote-session",
                "a",
                "--remote-session",
                "b",
            ],
            vec!["--label", "coder", "workstation.coder", "other-host"],
            vec!["--unknown", "workstation.coder", "--label", "coder"],
            vec!["--label", "--remote-session", "agents", "workstation.coder"],
        ] {
            let args = args.into_iter().map(str::to_owned).collect::<Vec<_>>();
            assert!(parse_add_args(&args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn profile_id_parser_rejects_target_text() {
        let fail = one_profile_id(&["build.example".into()], "usage").unwrap_err();
        assert_eq!(fail.code, 2);
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| (*arg).to_owned()).collect()
    }

    fn catalog_with_box() -> (EndpointCatalog, ProfileId) {
        let mut catalog = EndpointCatalog::default();
        let id = catalog.add_ssh("box", "dev@box", "default").unwrap();
        (catalog, id)
    }

    fn error_doc(fail: &Fail) -> serde_json::Value {
        serde_json::from_str(&fail.json()).unwrap()
    }

    #[test]
    fn json_flag_is_taken_from_any_position() {
        let (json, rest) = split_json(&strings(&["remove", "--json", "abc"]));
        assert!(json);
        assert_eq!(rest, ["remove", "abc"]);
        let (json, rest) = split_json(&strings(&["list"]));
        assert!(!json);
        assert_eq!(rest, ["list"]);
    }

    #[test]
    fn error_json_is_one_error_object() {
        let fail = Fail::error(2, "bad \"id\"");
        assert!(!fail.json().contains('\n'));
        assert_eq!(
            error_doc(&fail),
            serde_json::json!({ "error": "bad \"id\"" })
        );
    }

    #[test]
    fn list_json_and_usage_error() {
        let (catalog, id) = catalog_with_box();
        let done = list_done(&catalog);
        assert_eq!(done.code, 0);
        assert_eq!(done.doc[0]["id"], id.as_str());
        assert_eq!(done.doc[0]["label"], "box");
        assert_eq!(done.doc[0]["enabled"], true);
        let empty = list_done(&EndpointCatalog::default());
        assert_eq!(empty.doc, serde_json::json!([]));
        assert_eq!(empty.text, "No saved SSH machines.");
        let fail = list(&strings(&["extra"])).unwrap().unwrap_err();
        assert_eq!(fail.code, 2);
        assert!(error_doc(&fail)["error"]
            .as_str()
            .unwrap()
            .contains("usage"));
    }

    #[test]
    fn status_usage_error_is_json_shaped() {
        let fail = status(&strings(&["a", "b"])).unwrap().unwrap_err();
        assert_eq!(fail.code, 2);
        assert!(error_doc(&fail)["error"].is_string());
    }

    #[test]
    fn reconnect_json_and_usage_error() {
        let done = reconnect_done("abc", "box");
        assert_eq!(
            done.doc,
            serde_json::json!({ "id": "abc", "label": "box", "status": "reachable" })
        );
        let fail = reconnect(&[]).unwrap().unwrap_err();
        assert_eq!(fail.code, 2);
        assert!(error_doc(&fail)["error"]
            .as_str()
            .unwrap()
            .contains("reconnect"));
    }

    #[test]
    fn add_json_and_usage_error() {
        let done = add_done("abc", "box", "dev@box", "default");
        assert_eq!(done.code, 0);
        assert_eq!(
            done.doc,
            serde_json::json!({
                "id": "abc", "label": "box", "target": "dev@box",
                "session": "default", "enabled": true,
            })
        );
        let fail = add(&strings(&["--bogus"])).unwrap().unwrap_err();
        assert_eq!(fail.code, 2);
        assert!(error_doc(&fail)["error"]
            .as_str()
            .unwrap()
            .contains("--bogus"));
    }

    #[test]
    fn rename_json_and_errors() {
        let (mut catalog, id) = catalog_with_box();
        let done = rename_in(&mut catalog, &id, "big").unwrap();
        assert_eq!(
            done.doc,
            serde_json::json!({ "id": id.as_str(), "label": "big" })
        );
        assert_eq!(catalog.ssh[0].label, "big");

        let other = ProfileId::generate();
        let fail = rename_in(&mut catalog, &other, "x").unwrap_err();
        assert_eq!(fail.code, 1);
        assert!(error_doc(&fail)["error"]
            .as_str()
            .unwrap()
            .contains("not found"));

        assert_eq!(parse_rename_args(&strings(&["abc"])).unwrap_err().code, 2);
        let bad_id = parse_rename_args(&strings(&["nope", "--label", "x"])).unwrap_err();
        assert_eq!(bad_id.code, 2);
        assert!(bad_id.prefixed);
        let (parsed, label) = parse_rename_args(&strings(&[id.as_str(), "--label=new"])).unwrap();
        assert_eq!((parsed, label.as_str()), (id, "new"));
    }

    #[test]
    fn remove_json_and_errors() {
        let (mut catalog, id) = catalog_with_box();
        let done = remove_in(&mut catalog, &id).unwrap();
        assert_eq!(
            done.doc,
            serde_json::json!({ "id": id.as_str(), "removed": true })
        );
        assert!(catalog.ssh.is_empty());
        let fail = remove_in(&mut catalog, &id).unwrap_err();
        assert_eq!(fail.code, 1);
        assert!(error_doc(&fail)["error"]
            .as_str()
            .unwrap()
            .contains("not found"));
        // `jonggrang --json machine rm nope-xyz`: an invalid id, before any catalog read.
        let fail = remove(&strings(&["nope-xyz"])).unwrap().unwrap_err();
        assert_eq!(fail.code, 2);
        assert!(error_doc(&fail)["error"].is_string());
    }

    #[test]
    fn enable_disable_json_and_errors() {
        let (mut catalog, id) = catalog_with_box();
        let done = set_enabled_in(&mut catalog, &id, false).unwrap();
        assert_eq!(
            done.doc,
            serde_json::json!({ "id": id.as_str(), "enabled": false })
        );
        assert!(!catalog.ssh[0].enabled);
        let done = set_enabled_in(&mut catalog, &id, true).unwrap();
        assert_eq!(done.doc["enabled"], true);
        assert_eq!(done.text, format!("Enabled SSH machine {id}."));
        let other = ProfileId::generate();
        let fail = set_enabled_in(&mut catalog, &other, true).unwrap_err();
        assert_eq!(fail.code, 1);
        assert!(error_doc(&fail)["error"].is_string());
        for enabled in [true, false] {
            let fail = set_enabled(&[], enabled).unwrap().unwrap_err();
            assert_eq!(fail.code, 2);
            assert!(error_doc(&fail)["error"]
                .as_str()
                .unwrap()
                .contains("usage"));
        }
    }

    #[test]
    fn list_rows_do_not_have_credential_fields() {
        let encoded = serde_json::to_string(&MachineListRow {
            id: "0123456789abcdef0123456789abcdef",
            label: "Build",
            target: "dev@build",
            session: "agents",
            enabled: true,
            selected: false,
        })
        .unwrap();
        assert!(!encoded.contains("password"));
        assert!(!encoded.contains("key"));
    }
}

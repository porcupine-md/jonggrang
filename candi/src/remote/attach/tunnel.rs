//! `--remote` attach over jonggrang's tunnel (iroh) instead of ssh.
//!
//! The embedder sets an ssh-compatible program ([`set_program`]:
//! `jonggrang tunnel ssh-shim`) for this process. With it set, the attach
//! runs that program wherever it would run `ssh`, and skips what only an
//! ssh host needs: platform detection, binary discovery and seeding (the
//! host's tunnel daemon is jonggrang itself, so every remote command is a
//! plain `jonggrang runtime …` argv, which a `control` device may run).
//! The version check still runs and reports a mismatch, but never installs.

use super::*;

static PROGRAM: std::sync::OnceLock<Vec<String>> = std::sync::OnceLock::new();

/// Use `program` (argv, program first) instead of `ssh` for `--remote`.
pub(crate) fn set_program(program: Vec<String>) {
    if !program.is_empty() {
        let _ = PROGRAM.set(program);
    }
}

/// The ssh-compatible program, when the attach goes over the tunnel.
pub(crate) fn program() -> Option<&'static [String]> {
    PROGRAM.get().map(Vec::as_slice)
}

/// The remote command line for `jonggrang <prefix…> <args…>`: plain words,
/// quoted only where needed, which the shim turns back into argv.
pub(crate) fn remote_command(args: &[&str]) -> String {
    let mut words = vec!["jonggrang".to_string()];
    words.extend(
        RemoteProgram::current()
            .args(args)
            .into_iter()
            .map(str::to_owned),
    );
    words
        .iter()
        .map(|w| shell_quote(w))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `<program…> -T <target> <command>`.
pub(crate) fn command(program: &[String], target: &str, remote: &str) -> Command {
    let mut c = Command::new(&program[0]);
    c.args(&program[1..]).arg("-T").arg(target).arg(remote);
    c
}

fn output(program: &[String], target: &str, args: &[&str]) -> io::Result<Output> {
    command(program, target, &remote_command(args))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("failed to start {}: {e}", program[0])))
}

fn failed(context: &str, out: &Output) -> io::Error {
    command_failed(context, out)
}

/// `session list --json` on the host.
pub(crate) fn session_list_json(program: &[String], target: &str) -> io::Result<String> {
    let out = output(program, target, &["session", "list", "--json"])?;
    if !out.status.success() {
        return Err(failed("remote session query failed", &out));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The remote bridge command for `session_name`.
pub(crate) fn bridge_command(session_name: &str) -> String {
    remote_command(&RemoteExecutable::session_args(
        session_name,
        &["remote-client-bridge"],
    ))
}

/// The command a detached client prints to come back.
fn reattach(program: &str, target: &str, session_name: &str) -> String {
    format!(
        "{} attach --remote {} --session {}",
        crate::platform::remote_reattach_program(program),
        shell_quote(target),
        shell_quote(session_name)
    )
}

/// Compares this binary's release with the host's (`status client --json`).
fn version_notice(program: &[String], target: &str) -> io::Result<Option<(String, String)>> {
    let out = output(program, target, &["status", "client", "--json"])?;
    if out.status.code() == Some(255) {
        // A transport failure or refusal: the same will stop the attach;
        // say why now.
        return Err(failed("remote tunnel connection failed", &out));
    }
    if super::super::version_check::silenced() {
        return Ok(None);
    }
    let embedded = crate::host_version().is_some();
    let local = super::super::version_check::Side {
        version: Some(crate::host_version().map_or_else(current_version, str::to_owned)),
        build: crate::server::upgrade::own_build(),
        platform: None,
    };
    let status = out
        .status
        .success()
        .then(|| parse_client_status_json(&String::from_utf8_lossy(&out.stdout)))
        .flatten();
    let installed = super::super::version_check::Side {
        version: status.as_ref().and_then(|s| {
            if embedded {
                s.host_version.clone()
            } else {
                s.version.clone()
            }
        }),
        build: status.and_then(|s| s.build),
        platform: None,
    };
    let Some(report) = super::super::version_check::check(
        &RemoteProgram::current().name,
        target,
        &local,
        Some(&installed),
        None,
    ) else {
        return Ok(None);
    };
    eprintln!("{}", report.message);
    eprintln!("note: over the tunnel the host's own jonggrang serves the attach; nothing is installed there. Update it on the host to match.");
    Ok(report.toast)
}

/// One attach to `session_name` over the tunnel.
pub(crate) fn run_session(
    program: &[String],
    remote: &RemoteLaunch,
    session_name: &str,
    switch_file: &Path,
) -> io::Result<()> {
    let local_socket = local_forward_socket_path(&remote.target, session_name);
    let argv0 = crate::process_args()
        .into_iter()
        .next()
        .unwrap_or_else(|| "jonggrang".to_string());
    let notice = version_notice(program, &remote.target)?;
    let _bridge = SshStdioBridge::start_command(
        remote.target.clone(),
        bridge_command(session_name),
        local_socket.clone(),
        None,
        false,
        Arc::new(AtomicBool::new(false)),
    )?;
    run_client_process(
        &local_socket,
        &reattach(&argv0, &remote.target, session_name),
        remote.keybindings,
        &remote.target,
        session_name,
        switch_file,
        notice.as_ref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_tunnel_commands_are_plain_jonggrang_argv() {
        let prefix = RemoteProgram::current().prefix.join(" ");
        let lead = if prefix.is_empty() {
            "jonggrang".to_string()
        } else {
            format!("jonggrang {prefix}")
        };
        assert_eq!(
            bridge_command("my proj"),
            format!("{lead} --session 'my proj' remote-client-bridge")
        );
        assert_eq!(
            bridge_command(crate::session::DEFAULT_SESSION_NAME),
            format!("{lead} remote-client-bridge")
        );
        let c = command(
            &["/bin/jonggrang".into(), "tunnel".into(), "ssh-shim".into()],
            "box",
            "jonggrang --version",
        );
        let args: Vec<_> = c.get_args().map(|a| a.to_str().unwrap()).collect();
        assert_eq!(c.get_program(), "/bin/jonggrang");
        assert_eq!(
            args,
            ["tunnel", "ssh-shim", "-T", "box", "jonggrang --version"]
        );
        assert_eq!(
            reattach("jonggrang", "box", "s"),
            format!(
                "{} attach --remote box --session s",
                crate::platform::remote_reattach_program("jonggrang")
            )
        );
    }
}

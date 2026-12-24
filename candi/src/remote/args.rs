pub(crate) const REMOTE_PREFERENCES_ENV_VAR: &str = "CANDI_REMOTE_PREFERENCES_IDENTITY";
pub(crate) const REATTACH_COMMAND_ENV_VAR: &str = "CANDI_REATTACH_COMMAND";
pub(crate) const REMOTE_KEYBINDINGS_ENV_VAR: &str = "CANDI_REMOTE_KEYBINDINGS";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RemoteKeybindings {
    Local,
    Server,
}

impl RemoteKeybindings {
    pub(super) fn parse(value: &str) -> Result<Self, String> {
        match value {
            "local" => Ok(Self::Local),
            "server" => Ok(Self::Server),
            _ => Err("--remote-keybindings must be 'local' or 'server'".to_string()),
        }
    }

    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Server => "server",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteLaunch {
    pub(crate) target: String,
    pub(crate) keybindings: RemoteKeybindings,
    pub(crate) live_handoff: bool,
}

pub(crate) fn extract_remote_args(
    args: &[String],
) -> Result<(Vec<String>, Option<RemoteLaunch>), String> {
    let mut cleaned = Vec::with_capacity(args.len());
    if let Some(program) = args.first() {
        cleaned.push(program.clone());
    }

    let mut remote_target = None;
    let mut keybindings = RemoteKeybindings::Local;
    let mut keybindings_seen = false;
    let mut live_handoff = false;
    let mut index = 1;
    while index < args.len() {
        let arg = &args[index];
        if arg == "--" {
            cleaned.extend_from_slice(&args[index..]);
            break;
        }
        if arg == "--handoff" {
            live_handoff = true;
            index += 1;
            continue;
        }
        if arg == "--remote" {
            if remote_target.is_some() {
                return Err("--remote can only be specified once".to_string());
            }
            let Some(value) = args.get(index + 1) else {
                return Err("missing value for --remote".to_string());
            };
            remote_target = Some(validate_remote_target(value)?.to_owned());
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--remote=") {
            if remote_target.is_some() {
                return Err("--remote can only be specified once".to_string());
            }
            remote_target = Some(validate_remote_target(value)?.to_owned());
            index += 1;
            continue;
        }
        if arg == "--remote-keybindings" {
            if keybindings_seen {
                return Err("--remote-keybindings can only be specified once".to_string());
            }
            let Some(value) = args.get(index + 1) else {
                return Err("missing value for --remote-keybindings".to_string());
            };
            keybindings = RemoteKeybindings::parse(value)?;
            keybindings_seen = true;
            index += 2;
            continue;
        }
        if let Some(value) = arg.strip_prefix("--remote-keybindings=") {
            if keybindings_seen {
                return Err("--remote-keybindings can only be specified once".to_string());
            }
            keybindings = RemoteKeybindings::parse(value)?;
            keybindings_seen = true;
            index += 1;
            continue;
        }

        cleaned.push(arg.clone());
        index += 1;
    }

    let remote = remote_target.map(|target| RemoteLaunch {
        target,
        keybindings,
        live_handoff,
    });
    if remote.is_none() && keybindings_seen {
        return Err("--remote-keybindings requires --remote".to_string());
    }
    if remote.is_none() && live_handoff {
        cleaned.push("--handoff".to_string());
    }

    Ok((cleaned, remote))
}

pub(crate) fn validate_remote_target(target: &str) -> Result<&str, String> {
    if target.is_empty() {
        return Err("missing value for --remote".to_string());
    }
    if target.starts_with('-') {
        return Err("--remote target must not start with '-'".to_string());
    }
    Ok(target)
}

/// The program that runs candi on the remote host, and how to call it.
///
/// Standalone candi: `candi <args>`. Embedded in a host binary (jonggrang,
/// [`crate::set_launch_prefix`] non-empty): the remote runs a copy of that
/// same binary, so the program is the local executable's file name and every
/// call carries the launch prefix: `jonggrang runtime <args>`. Install paths,
/// PATH discovery and hints all follow this name; nothing assumes `candi`
/// (or `herdr`) on an embedded host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RemoteProgram {
    /// File name on the remote (`candi`, `jonggrang`).
    pub(crate) name: String,
    /// Arguments before candi's own (`["runtime"]` for jonggrang).
    pub(crate) prefix: Vec<String>,
}

impl RemoteProgram {
    pub(crate) fn standalone() -> Self {
        Self {
            name: "candi".to_string(),
            prefix: Vec::new(),
        }
    }

    /// For a host whose local executable is `exe_name` and launch prefix `prefix`.
    pub(crate) fn for_host(exe_name: Option<&str>, prefix: &[String]) -> Self {
        if prefix.is_empty() {
            return Self::standalone();
        }
        let name = exe_name
            .map(|n| n.trim_end_matches(".exe"))
            .filter(|n| {
                !n.is_empty()
                    && n.bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            })
            .unwrap_or("jonggrang");
        Self {
            name: name.to_string(),
            prefix: prefix.to_vec(),
        }
    }

    /// This process's remote program (computed once).
    pub(crate) fn current() -> &'static RemoteProgram {
        static CURRENT: std::sync::OnceLock<RemoteProgram> = std::sync::OnceLock::new();
        CURRENT.get_or_init(|| {
            let exe = crate::platform::launch_executable().ok();
            let name = exe
                .as_deref()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .map(str::to_string);
            Self::for_host(name.as_deref(), crate::launch_prefix())
        })
    }

    /// Whether this is the standalone candi binary.
    pub(crate) fn is_standalone(&self) -> bool {
        self.prefix.is_empty()
    }

    /// `args` with the prefix in front.
    pub(crate) fn args<'a>(&'a self, args: &[&'a str]) -> Vec<&'a str> {
        self.prefix
            .iter()
            .map(String::as_str)
            .chain(args.iter().copied())
            .collect()
    }

    /// The prefix as shell words after a path (` runtime`), or empty.
    pub(crate) fn shell_prefix(&self) -> String {
        self.prefix
            .iter()
            .map(|a| format!(" {}", super::shell_quote(a)))
            .collect()
    }

    /// The local command line that reaches `--remote` (`candi --remote`,
    /// `jonggrang runtime --remote`), for hints.
    pub(crate) fn local_remote_command(&self) -> String {
        let mut words = vec![self.name.clone()];
        words.extend(self.prefix.iter().cloned());
        words.push("--remote".to_string());
        words.join(" ")
    }

    /// The Windows executable name.
    pub(crate) fn exe(&self) -> String {
        format!("{}.exe", self.name)
    }
}

#[cfg(test)]
mod program_tests {
    use super::RemoteProgram;

    #[test]
    fn remote_program_standalone_and_embedded() {
        assert_eq!(
            RemoteProgram::for_host(Some("candi"), &[]),
            RemoteProgram::standalone()
        );
        let jg = RemoteProgram::for_host(Some("jonggrang"), &["runtime".to_string()]);
        assert_eq!(jg.name, "jonggrang");
        assert_eq!(
            jg.args(&["status", "client"]),
            ["runtime", "status", "client"]
        );
        assert_eq!(jg.shell_prefix(), " runtime");
        assert_eq!(jg.local_remote_command(), "jonggrang runtime --remote");
        assert_eq!(jg.exe(), "jonggrang.exe");
        let odd = RemoteProgram::for_host(Some("my tool"), &["runtime".to_string()]);
        assert_eq!(odd.name, "jonggrang");
        assert_eq!(
            RemoteProgram::for_host(Some("jonggrang.exe"), &["runtime".to_string()]).name,
            "jonggrang"
        );
    }
}

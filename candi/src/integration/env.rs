use std::io;
use std::path::PathBuf;
#[cfg(test)]
use std::sync::MutexGuard;

use portable_pty::CommandBuilder;

pub(crate) const CANDI_PANE_ID_ENV_VAR: &str = "CANDI_PANE_ID";
pub(crate) const CANDI_TAB_ID_ENV_VAR: &str = "CANDI_TAB_ID";
pub(crate) const CANDI_WORKSPACE_ID_ENV_VAR: &str = "CANDI_WORKSPACE_ID";

pub(crate) const PI_CODING_AGENT_DIR_ENV_VAR: &str = "PI_CODING_AGENT_DIR";
pub(crate) const OMP_CONFIG_DIR_ENV_VAR: &str = "PI_CONFIG_DIR";
pub(crate) const CLAUDE_CONFIG_DIR_ENV_VAR: &str = "CLAUDE_CONFIG_DIR";
pub(crate) const CODEX_HOME_ENV_VAR: &str = "CODEX_HOME";
pub(crate) const KIMI_CODE_HOME_ENV_VAR: &str = "KIMI_CODE_HOME";
pub(crate) const COPILOT_HOME_ENV_VAR: &str = "COPILOT_HOME";
pub(crate) const QODERCLI_CONFIG_DIR_ENV_VAR: &str = "QODER_CONFIG_DIR";
pub(crate) const QWEN_HOME_ENV_VAR: &str = "QWEN_HOME";
pub(crate) const CURSOR_CONFIG_DIR_ENV_VAR: &str = "CURSOR_CONFIG_DIR";
pub(crate) const ANTIGRAVITY_CLI_CONFIG_DIR_ENV_VAR: &str = "ANTIGRAVITY_CLI_CONFIG_DIR";
pub(crate) const GROK_CONFIG_DIR_ENV_VAR: &str = "GROK_CONFIG_DIR";
/// The grok CLI's own config-home override (documented alongside
/// `$GROK_HOME/config.toml` and `$GROK_HOME/auth.json`).
pub(crate) const GROK_HOME_ENV_VAR: &str = "GROK_HOME";
pub(crate) const HERMES_HOME_ENV_VAR: &str = "HERMES_HOME";
pub(crate) const OPENCODE_CONFIG_DIR_ENV_VAR: &str = "OPENCODE_CONFIG_DIR";

/// Set in every pane: `jonggrang open` and `$BROWSER` route links to the
/// attached client (the laptop) through the candi server.
pub(crate) const JONGGRANG_OPEN_ENV_VAR: &str = "JONGGRANG_OPEN";

pub(crate) fn apply_pane_base_env(cmd: &mut CommandBuilder) {
    cmd.env(crate::api::SOCKET_PATH_ENV_VAR, crate::api::socket_path());
    for (key, value) in crate::bin_env() {
        cmd.env(key, value);
    }
    let pane_browser = cmd.get_env("BROWSER").map(|v| v.to_os_string());
    let inherited_browser = std::env::var_os("BROWSER");
    for (key, value) in open_env(
        pane_browser.as_deref(),
        inherited_browser.as_deref(),
        browser_opener_path().as_deref(),
    ) {
        cmd.env(key, value);
    }
}

/// `JONGGRANG_OPEN=1`, and `BROWSER` set to the opener script unless the
/// pane's env config set a BROWSER of its own (a value that differs from the
/// one the server inherited). An inherited BROWSER names a browser on the
/// machine running the server, which is the wrong machine when attached
/// remotely, so it is replaced.
pub(crate) fn open_env(
    pane_browser: Option<&std::ffi::OsStr>,
    inherited_browser: Option<&std::ffi::OsStr>,
    opener: Option<&std::path::Path>,
) -> Vec<(String, std::ffi::OsString)> {
    let mut env = vec![(JONGGRANG_OPEN_ENV_VAR.to_owned(), "1".into())];
    let explicit = pane_browser.is_some_and(|value| Some(value) != inherited_browser);
    if let (false, Some(opener)) = (explicit, opener) {
        env.push(("BROWSER".to_owned(), opener.as_os_str().to_owned()));
    }
    env
}

/// A short `sh` script that runs `<this binary> open "$@"`, written once next
/// to the API socket. `$BROWSER` must name one executable: many tools exec it
/// without a shell, so `jonggrang open` with an argument would fail. `None`
/// off Unix, when candi is not embedded in jonggrang, or when the script
/// cannot be written.
#[cfg(unix)]
fn browser_opener_path() -> Option<PathBuf> {
    static OPENER: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    OPENER
        .get_or_init(|| {
            if crate::launch_prefix().is_empty() {
                return None;
            }
            let exe = crate::platform::launch_executable().ok()?;
            let dir = crate::api::socket_path().parent()?.to_path_buf();
            write_browser_opener(&dir, &exe)
                .map_err(|err| tracing::warn!(err = %err, "cannot write the BROWSER opener"))
                .ok()
        })
        .clone()
}

#[cfg(not(unix))]
fn browser_opener_path() -> Option<PathBuf> {
    None
}

#[cfg_attr(not(unix), allow(dead_code))] // only Unix panes get the sh opener
pub(crate) fn browser_opener_script(exe: &std::path::Path) -> String {
    let quoted = exe.display().to_string().replace('\'', r"'\''");
    format!(
        "#!/bin/sh\n# Written by candi: opens links on the attached client.\nexec '{quoted}' open \"$@\"\n"
    )
}

#[cfg(unix)]
fn write_browser_opener(dir: &std::path::Path, exe: &std::path::Path) -> io::Result<PathBuf> {
    use std::os::unix::fs::PermissionsExt;

    let path = dir.join("browser-open");
    let script = browser_opener_script(exe);
    if std::fs::read_to_string(&path).ok().as_deref() != Some(script.as_str()) {
        let tmp = dir.join(format!("browser-open.{}", std::process::id()));
        std::fs::write(&tmp, script)?;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o700))?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(path)
}

#[cfg(test)]
mod open_env_tests {
    use super::*;
    use std::ffi::OsStr;
    use std::path::Path;

    fn browser(env: &[(String, std::ffi::OsString)]) -> Option<&OsStr> {
        env.iter()
            .find(|(k, _)| k == "BROWSER")
            .map(|(_, v)| v.as_os_str())
    }

    #[test]
    fn browser_points_at_the_opener_unless_set_explicitly() {
        let opener = Path::new("/run/candi/browser-open");
        let env = open_env(None, None, Some(opener));
        assert!(env
            .iter()
            .any(|(k, v)| k == JONGGRANG_OPEN_ENV_VAR && v == "1"));
        assert_eq!(browser(&env), Some(opener.as_os_str()));

        // Inherited from the server's environment: replaced.
        let ff = OsStr::new("firefox");
        let env = open_env(Some(ff), Some(ff), Some(opener));
        assert_eq!(browser(&env), Some(opener.as_os_str()));

        // Set in candi's pane env config: kept.
        let env = open_env(Some(OsStr::new("w3m")), Some(ff), Some(opener));
        assert_eq!(browser(&env), None);
        let env = open_env(Some(OsStr::new("w3m")), None, Some(opener));
        assert_eq!(browser(&env), None);

        // No opener: only JONGGRANG_OPEN.
        assert_eq!(browser(&open_env(None, None, None)), None);
    }

    #[test]
    fn opener_script_quotes_the_binary_path() {
        let script = browser_opener_script(Path::new("/opt/it's/jonggrang"));
        assert!(script.starts_with("#!/bin/sh\n"));
        assert!(
            script.contains(r#"exec '/opt/it'\''s/jonggrang' open "$@""#),
            "{script}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn opener_script_is_written_executable() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("candi-opener-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = write_browser_opener(&dir, Path::new("/bin/jonggrang")).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        // Idempotent.
        assert_eq!(
            write_browser_opener(&dir, Path::new("/bin/jonggrang")).unwrap(),
            path
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

pub(crate) fn pi_extension_dir() -> io::Result<PathBuf> {
    Ok(
        config_dir_from_env_or_home(PI_CODING_AGENT_DIR_ENV_VAR, &[".pi", "agent"])?
            .join("extensions"),
    )
}

pub(crate) fn omp_extension_dir() -> io::Result<PathBuf> {
    if let Some(value) =
        std::env::var_os(PI_CODING_AGENT_DIR_ENV_VAR).filter(|value| !value.is_empty())
    {
        return expand_tilde_path(PathBuf::from(value)).map(|path| path.join("extensions"));
    }

    let config_dir = std::env::var_os(OMP_CONFIG_DIR_ENV_VAR)
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| ".omp".into());
    Ok(home_dir()?
        .join(config_dir)
        .join("agent")
        .join("extensions"))
}

pub(crate) fn claude_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(CLAUDE_CONFIG_DIR_ENV_VAR, &[".claude"])
}

pub(crate) fn codex_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(CODEX_HOME_ENV_VAR, &[".codex"])
}

pub(crate) fn kimi_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(KIMI_CODE_HOME_ENV_VAR, &[".kimi-code"])
}

pub(crate) fn copilot_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(COPILOT_HOME_ENV_VAR, &[".copilot"])
}

pub(crate) fn devin_dir() -> io::Result<PathBuf> {
    if let Some(value) = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        return expand_tilde_path(PathBuf::from(value)).map(|path| path.join("devin"));
    }

    #[cfg(windows)]
    if let Some(value) = std::env::var_os("APPDATA").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(value).join("devin"));
    }

    Ok(home_dir()?.join(".config").join("devin"))
}

pub(crate) fn droid_dir() -> io::Result<PathBuf> {
    Ok(home_dir()?.join(".factory"))
}

pub(crate) fn config_dir_from_env_or_home(
    env_var: &str,
    home_relative_segments: &[&str],
) -> io::Result<PathBuf> {
    if let Some(value) = std::env::var_os(env_var).filter(|value| !value.is_empty()) {
        return expand_tilde_path(PathBuf::from(value));
    }

    let mut path = home_dir()?;
    for segment in home_relative_segments {
        path.push(segment);
    }
    Ok(path)
}

pub(crate) fn expand_tilde_path(path: PathBuf) -> io::Result<PathBuf> {
    let Some(raw) = path.to_str() else {
        return Ok(path);
    };

    if raw == "~" {
        return home_dir();
    }

    if let Some(rest) = raw
        .strip_prefix("~/")
        .or_else(|| raw.strip_prefix("~\\"))
        .or_else(|| raw.strip_prefix('~'))
    {
        return Ok(home_dir()?.join(rest));
    }

    Ok(path)
}

fn xdg_config_dir() -> io::Result<PathBuf> {
    match std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()) {
        Some(value) => Ok(PathBuf::from(value)),
        None => Ok(home_dir()?.join(".config")),
    }
}

pub(crate) fn opencode_dir() -> io::Result<PathBuf> {
    if let Some(value) =
        std::env::var_os(OPENCODE_CONFIG_DIR_ENV_VAR).filter(|value| !value.is_empty())
    {
        return Ok(PathBuf::from(value));
    }

    Ok(xdg_config_dir()?.join("opencode"))
}

pub(crate) fn opencode_state_dir() -> io::Result<PathBuf> {
    if let Some(value) = std::env::var_os("XDG_STATE_HOME").filter(|value| !value.is_empty()) {
        return expand_tilde_path(PathBuf::from(value)).map(|path| path.join("opencode"));
    }

    Ok(home_dir()?.join(".local/state/opencode"))
}

pub(crate) fn kilo_dir() -> io::Result<PathBuf> {
    Ok(xdg_config_dir()?.join("kilo"))
}

pub(crate) fn hermes_dir() -> io::Result<PathBuf> {
    if let Some(value) = std::env::var_os(HERMES_HOME_ENV_VAR).filter(|value| !value.is_empty()) {
        return expand_tilde_path(PathBuf::from(value));
    }

    #[cfg(windows)]
    {
        let explicit_home = std::env::var_os("HOME").filter(|value| !value.is_empty());
        let profile = std::env::var_os("USERPROFILE").filter(|value| !value.is_empty());
        if let Some(home) = explicit_home.filter(|home| profile.as_ref() != Some(home)) {
            return Ok(PathBuf::from(home).join(".hermes"));
        }
        if let Some(local_app_data) =
            std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty())
        {
            return Ok(PathBuf::from(local_app_data).join("hermes"));
        }
    }

    Ok(home_dir()?.join(".hermes"))
}

pub(crate) fn hermes_plugin_dir() -> io::Result<PathBuf> {
    Ok(hermes_dir()?
        .join("plugins")
        .join(super::HERMES_PLUGIN_INSTALL_NAME))
}

pub(crate) fn qodercli_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(QODERCLI_CONFIG_DIR_ENV_VAR, &[".qoder"])
}

pub(crate) fn qwen_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(QWEN_HOME_ENV_VAR, &[".qwen"])
}

pub(crate) fn letta_dir() -> io::Result<PathBuf> {
    Ok(home_dir()?.join(".letta"))
}

pub(crate) fn cursor_dir() -> io::Result<PathBuf> {
    config_dir_from_env_or_home(CURSOR_CONFIG_DIR_ENV_VAR, &[".cursor"])
}

pub(crate) fn mastracode_dir() -> io::Result<PathBuf> {
    Ok(home_dir()?.join(".mastracode"))
}

pub(crate) fn antigravity_cli_dir() -> io::Result<PathBuf> {
    // Antigravity CLI discovers global customizations (hooks.json included)
    // from ~/.gemini/config; ~/.gemini/antigravity-cli holds runtime data and
    // is never read for hooks.
    config_dir_from_env_or_home(ANTIGRAVITY_CLI_CONFIG_DIR_ENV_VAR, &[".gemini", "config"])
}

pub(crate) fn grok_dir() -> io::Result<PathBuf> {
    // GROK_CONFIG_DIR is a candi-level override only (primarily a test
    // seam); the grok CLI does not honor it, so it stays first and explicit.
    if let Some(value) = std::env::var_os(GROK_CONFIG_DIR_ENV_VAR).filter(|value| !value.is_empty())
    {
        return expand_tilde_path(PathBuf::from(value));
    }
    // The grok CLI honors GROK_HOME as its config home (config.toml,
    // auth.json, hooks/); mirror it so hook installs land where grok looks.
    config_dir_from_env_or_home(GROK_HOME_ENV_VAR, &[".grok"])
}

pub(crate) fn home_dir() -> io::Result<PathBuf> {
    if let Some(home) = std::env::var_os("HOME").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(home));
    }

    #[cfg(windows)]
    {
        if let Some(profile) = std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()) {
            return Ok(PathBuf::from(profile));
        }
        if let (Some(drive), Some(path)) = (
            std::env::var_os("HOMEDRIVE").filter(|value| !value.is_empty()),
            std::env::var_os("HOMEPATH").filter(|value| !value.is_empty()),
        ) {
            let mut home = PathBuf::from(drive);
            home.push(path);
            return Ok(home);
        }
    }

    Err(io::Error::other(
        "home directory is not set; cannot locate home directory",
    ))
}

/// Serializes tests that mutate the process environment. It shares
/// `config::test_config_env_lock`'s mutex because both kinds of test set
/// `XDG_CONFIG_HOME`/`XDG_STATE_HOME`. The home and config-dir variables
/// (see `restored_var`) are snapshotted on lock and restored on drop, also
/// when the test panics, so a test that removes `HOME` cannot leak that into
/// the next one. Poisoning is ignored: one panicking holder must not fail
/// every later test.
#[cfg(test)]
pub(crate) struct IntegrationEnvLock {
    saved: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    // Released after `drop` has restored the environment.
    _guard: MutexGuard<'static, ()>,
}

/// Variables the integration tests point at temp dirs. `CANDI_*` stays out:
/// tests under other locks own those.
#[cfg(test)]
fn restored_var(key: &std::ffi::OsStr) -> bool {
    let Some(key) = key.to_str() else {
        return false;
    };
    matches!(
        key,
        "HOME" | "PATH" | "USERPROFILE" | "APPDATA" | "LOCALAPPDATA" | "HOMEDRIVE" | "HOMEPATH"
    ) || key.starts_with("XDG_")
        || (!key.starts_with("CANDI_") && (key.ends_with("_HOME") || key.ends_with("_DIR")))
}

#[cfg(test)]
impl Drop for IntegrationEnvLock {
    fn drop(&mut self) {
        let saved: std::collections::HashMap<_, _> = self.saved.drain(..).collect();
        for (key, _) in std::env::vars_os() {
            if restored_var(&key) && !saved.contains_key(&key) {
                std::env::remove_var(&key);
            }
        }
        for (key, value) in saved {
            if std::env::var_os(&key).as_ref() != Some(&value) {
                std::env::set_var(&key, &value);
            }
        }
    }
}

#[cfg(test)]
pub(crate) fn integration_env_lock() -> IntegrationEnvLock {
    let guard = crate::config::test_config_env_lock()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    IntegrationEnvLock {
        saved: std::env::vars_os()
            .filter(|(key, _)| restored_var(key))
            .collect(),
        _guard: guard,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_state_dir_defaults_to_local_state() {
        let _lock = integration_env_lock();
        let original = std::env::var_os("XDG_STATE_HOME");
        std::env::remove_var("XDG_STATE_HOME");
        let expected = home_dir().unwrap().join(".local/state/opencode");
        assert_eq!(opencode_state_dir().unwrap(), expected);
        match original {
            Some(value) => std::env::set_var("XDG_STATE_HOME", value),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
    }

    #[test]
    fn opencode_state_dir_honors_xdg_state_home() {
        let _lock = integration_env_lock();
        let original = std::env::var_os("XDG_STATE_HOME");
        let xdg = std::env::temp_dir().join("candi-xdg-state");
        std::env::set_var("XDG_STATE_HOME", &xdg);
        assert_eq!(opencode_state_dir().unwrap(), xdg.join("opencode"));
        match original {
            Some(value) => std::env::set_var("XDG_STATE_HOME", value),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
    }
}

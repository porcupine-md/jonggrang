//! Is a harness logged in? A cheap, local guess for `harness_status`.
//!
//! Each harness is checked from what it keeps on this machine: its
//! credential file (claude, codex, pi, opencode) and the provider API-key
//! variables it reads from the environment. No network call is made and no
//! command is run (except macOS `security` without `-w` for Claude Code's
//! keychain entry). Secret values are never returned, printed or logged: a
//! credential file is parsed only to see whether an entry is present and
//! non-empty, and an environment variable only to see whether it is set.
//! What is reported is the *name* of the variable or the path of the file.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// What decided [`Login::logged_in`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginSource {
    /// A credential file (or Claude Code's macOS keychain entry).
    CredentialFile,
    /// A provider API-key variable in the environment.
    Env,
    /// Nothing found: not logged in.
    None,
    /// Cannot tell (e.g. a config jonggrang does not inspect).
    Unknown,
}

impl LoginSource {
    pub fn as_str(self) -> &'static str {
        match self {
            LoginSource::CredentialFile => "credential_file",
            LoginSource::Env => "env",
            LoginSource::None => "none",
            LoginSource::Unknown => "unknown",
        }
    }
}

/// A harness's login guess.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    /// `Some(true)`, `Some(false)` or `None` (unknown).
    pub logged_in: Option<bool>,
    pub source: LoginSource,
    /// What decided it, for people: a path or a variable name, never a value.
    pub how: String,
}

impl Login {
    fn yes(source: LoginSource, how: String) -> Login {
        Login {
            logged_in: Some(true),
            source,
            how,
        }
    }
}

/// Where to look: the home directory, the environment and whether the
/// macOS keychain may be asked. Tests build one with a fake HOME and env.
pub struct LoginEnv<'a> {
    pub home: PathBuf,
    /// The environment: `var(name)` is its value, if set.
    pub var: &'a dyn Fn(&str) -> Option<String>,
    /// Ask the macOS keychain (Claude Code's entry). Off in tests.
    pub keychain: bool,
}

fn real_var(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The login guess for harness `kind` from this process's HOME and
/// environment; `None` for a harness without a check (only claude, codex,
/// pi and opencode have one).
pub fn login_status(kind: &str) -> Option<Login> {
    let env = LoginEnv {
        home: std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default(),
        var: &real_var,
        keychain: true,
    };
    login_status_in(kind, &env)
}

/// [`login_status`] against an explicit [`LoginEnv`].
pub fn login_status_in(kind: &str, env: &LoginEnv) -> Option<Login> {
    match kind {
        "claude" => Some(claude(env)),
        "codex" => Some(codex(env)),
        "pi" => Some(pi(env)),
        "opencode" => Some(opencode(env)),
        _ => None,
    }
}

impl LoginEnv<'_> {
    /// Is `name` set and not blank? The value is dropped at once.
    fn is_set(&self, name: &str) -> bool {
        (self.var)(name).is_some_and(|v| !v.trim().is_empty())
    }

    /// The first of `names` that is set.
    fn first_set(&self, names: &[&'static str]) -> Option<&'static str> {
        names.iter().copied().find(|n| self.is_set(n))
    }

    /// A directory from variable `key`, else `default` under HOME.
    fn dir(&self, key: &str, default: &[&str]) -> PathBuf {
        match (self.var)(key).filter(|v| !v.is_empty()) {
            Some(v) => PathBuf::from(v),
            None => default.iter().fold(self.home.clone(), |p, s| p.join(s)),
        }
    }
}

/// A credential file's content, parsed. `None`: no such file;
/// `Some(None)`: present but unreadable or not JSON. Files over 1 MiB are
/// not read. The parsed value stays in the caller and is never shown.
fn read_json(path: &Path) -> Option<Option<Value>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    if meta.len() > 1 << 20 {
        return Some(None);
    }
    Some(
        std::fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok()),
    )
}

/// A JSON value that holds something: a non-blank string, a non-empty
/// object or array.
fn non_empty(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.trim().is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::Bool(_) | Value::Number(_) => true,
        Value::Null => false,
    }
}

/// pi and opencode's auth.json: `{provider: {type, key | access | refresh …}}`.
/// The providers with at least one non-empty field besides `type`.
fn providers(v: &Value) -> usize {
    v.as_object().map_or(0, |o| {
        o.values()
            .filter(|p| {
                p.as_object()
                    .is_some_and(|f| f.iter().any(|(k, x)| k != "type" && non_empty(x)))
            })
            .count()
    })
}

fn env_login(var: &str) -> Login {
    Login::yes(
        LoginSource::Env,
        format!("environment variable {var} is set"),
    )
}

/// Claude Code: `~/.claude/.credentials.json` (or `$CLAUDE_CONFIG_DIR`),
/// the macOS keychain entry, or an API key / OAuth token in the environment.
const CLAUDE_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "CLAUDE_CODE_OAUTH_TOKEN",
];

fn claude(env: &LoginEnv) -> Login {
    let file = env
        .dir("CLAUDE_CONFIG_DIR", &[".claude"])
        .join(".credentials.json");
    if file.is_file() {
        return Login::yes(
            LoginSource::CredentialFile,
            format!("credential file {}", file.display()),
        );
    }
    if env.keychain && keychain_has("Claude Code-credentials") {
        return Login::yes(
            LoginSource::CredentialFile,
            "keychain entry \"Claude Code-credentials\"".into(),
        );
    }
    if let Some(v) = env.first_set(CLAUDE_VARS) {
        return env_login(v);
    }
    none(&file, CLAUDE_VARS)
}

/// Codex: `~/.codex/auth.json` (or `$CODEX_HOME`) with a token or an API
/// key in it, or an API key in the environment.
const CODEX_VARS: &[&str] = &["OPENAI_API_KEY", "CODEX_API_KEY"];

fn codex(env: &LoginEnv) -> Login {
    let file = env.dir("CODEX_HOME", &[".codex"]).join("auth.json");
    let parsed = read_json(&file);
    if let Some(Some(v)) = &parsed {
        let tokens = v.get("tokens").is_some_and(|t| {
            ["access_token", "refresh_token", "id_token"]
                .iter()
                .any(|k| t.get(k).is_some_and(non_empty))
        });
        let key = v.get("OPENAI_API_KEY").is_some_and(non_empty);
        if tokens || key {
            let what = if tokens { "a token" } else { "an API key" };
            return Login::yes(
                LoginSource::CredentialFile,
                format!("credential file {} holds {what}", file.display()),
            );
        }
    }
    if let Some(v) = env.first_set(CODEX_VARS) {
        return env_login(v);
    }
    match parsed {
        Some(None) => unknown(format!(
            "credential file {} is not readable JSON",
            file.display()
        )),
        Some(Some(_)) => Login {
            logged_in: Some(false),
            source: LoginSource::None,
            how: format!(
                "credential file {} holds no token or API key; {} not set",
                file.display(),
                CODEX_VARS.join(", ")
            ),
        },
        None => none(&file, CODEX_VARS),
    }
}

/// Provider API-key variables pi reads (its `getEnvApiKey`).
const PI_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "AZURE_OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GROQ_API_KEY",
    "CEREBRAS_API_KEY",
    "XAI_API_KEY",
    "OPENROUTER_API_KEY",
    "AI_GATEWAY_API_KEY",
    "ZAI_API_KEY",
    "MISTRAL_API_KEY",
    "MINIMAX_API_KEY",
    "HF_TOKEN",
    "OPENCODE_API_KEY",
    "COPILOT_GITHUB_TOKEN",
];

/// pi: `~/.pi/agent/auth.json` (or `$PI_CODING_AGENT_DIR`) with a
/// provider, or a provider key in the environment. A `models.json` there
/// may define custom providers with inline keys, which are not inspected:
/// then "unknown".
fn pi(env: &LoginEnv) -> Login {
    let dir = env.dir("PI_CODING_AGENT_DIR", &[".pi", "agent"]);
    provider_login(
        env,
        &dir.join("auth.json"),
        PI_VARS,
        Some(dir.join("models.json")).filter(|m| m.is_file()),
    )
}

/// Provider API-key variables opencode reads (from models.dev).
const OPENCODE_VARS: &[&str] = &[
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "GEMINI_API_KEY",
    "GOOGLE_GENERATIVE_AI_API_KEY",
    "GROQ_API_KEY",
    "XAI_API_KEY",
    "OPENROUTER_API_KEY",
    "DEEPSEEK_API_KEY",
    "MISTRAL_API_KEY",
    "CEREBRAS_API_KEY",
    "ZHIPU_API_KEY",
    "OPENCODE_API_KEY",
    "GITHUB_TOKEN",
];

/// opencode: `~/.local/share/opencode/auth.json` (`$XDG_DATA_HOME`) with a
/// provider, or a provider key in the environment. Its global config
/// (`~/.config/opencode/opencode.json[c]`) may set provider keys inline,
/// which is not inspected: then "unknown".
fn opencode(env: &LoginEnv) -> Login {
    let data = env.dir("XDG_DATA_HOME", &[".local", "share"]);
    let config = env.dir("XDG_CONFIG_HOME", &[".config"]).join("opencode");
    let cfg = ["opencode.json", "opencode.jsonc", "config.json"]
        .iter()
        .map(|f| config.join(f))
        .find(|f| f.is_file());
    provider_login(
        env,
        &data.join("opencode").join("auth.json"),
        OPENCODE_VARS,
        cfg,
    )
}

/// pi and opencode: an auth.json with a provider, then provider variables,
/// then (`uninspected`: a config that may hold keys) unknown, else none.
fn provider_login(
    env: &LoginEnv,
    file: &Path,
    vars: &[&'static str],
    uninspected: Option<PathBuf>,
) -> Login {
    let parsed = read_json(file);
    if let Some(Some(v)) = &parsed {
        let n = providers(v);
        if n > 0 {
            let s = if n == 1 { "" } else { "s" };
            return Login::yes(
                LoginSource::CredentialFile,
                format!("credential file {} has {n} provider{s}", file.display()),
            );
        }
    }
    if let Some(v) = env.first_set(vars) {
        return env_login(v);
    }
    if let Some(cfg) = uninspected {
        return unknown(format!(
            "no provider in {} and no provider key variable set; {} may configure one (not inspected)",
            file.display(),
            cfg.display()
        ));
    }
    if let Some(None) = parsed {
        return unknown(format!(
            "credential file {} is not readable JSON",
            file.display()
        ));
    }
    none(file, vars)
}

fn none(file: &Path, vars: &[&str]) -> Login {
    Login {
        logged_in: Some(false),
        source: LoginSource::None,
        how: format!(
            "no credential in {}; none of {} set",
            file.display(),
            vars.join(", ")
        ),
    }
}

fn unknown(how: String) -> Login {
    Login {
        logged_in: None,
        source: LoginSource::Unknown,
        how,
    }
}

/// macOS: is there a keychain entry named `service`? Asks `security`
/// without `-w`, so the secret is never printed; its output is dropped.
fn keychain_has(service: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    std::process::Command::new("security")
        .args(["find-generic-password", "-s", service])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const SECRET: &str = "sk-very-secret-value-123";

    fn check(kind: &str, home: &Path, vars: &[(&str, &str)]) -> Login {
        let map: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        let var = move |n: &str| map.get(n).cloned();
        let env = LoginEnv {
            home: home.to_path_buf(),
            var: &var,
            keychain: false,
        };
        let l = login_status_in(kind, &env).unwrap();
        assert!(!l.how.contains(SECRET), "secret leaked: {}", l.how);
        l
    }

    fn write(home: &Path, rel: &str, body: &str) {
        let p = home.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, body).unwrap();
    }

    #[test]
    fn harness_login_claude_file_env_none() {
        let home = tempfile::tempdir().unwrap();
        let l = check("claude", home.path(), &[]);
        assert_eq!((l.logged_in, l.source), (Some(false), LoginSource::None));
        let l = check("claude", home.path(), &[("ANTHROPIC_API_KEY", SECRET)]);
        assert_eq!((l.logged_in, l.source), (Some(true), LoginSource::Env));
        assert!(l.how.contains("ANTHROPIC_API_KEY"));
        let l = check("claude", home.path(), &[("ANTHROPIC_API_KEY", "  ")]);
        assert_eq!(l.logged_in, Some(false), "blank is not set");
        write(home.path(), ".claude/.credentials.json", "{}");
        let l = check("claude", home.path(), &[]);
        assert_eq!(
            (l.logged_in, l.source),
            (Some(true), LoginSource::CredentialFile)
        );
        // CLAUDE_CONFIG_DIR moves the file.
        let other = home.path().join("cfg");
        let l = check(
            "claude",
            home.path(),
            &[("CLAUDE_CONFIG_DIR", other.to_str().unwrap())],
        );
        assert_eq!(l.logged_in, Some(false));
    }

    #[test]
    fn harness_login_codex_needs_a_token_or_key() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(check("codex", home.path(), &[]).source, LoginSource::None);
        write(
            home.path(),
            ".codex/auth.json",
            r#"{"OPENAI_API_KEY": null, "tokens": {}}"#,
        );
        let l = check("codex", home.path(), &[]);
        assert_eq!((l.logged_in, l.source), (Some(false), LoginSource::None));
        let l = check("codex", home.path(), &[("OPENAI_API_KEY", SECRET)]);
        assert_eq!((l.logged_in, l.source), (Some(true), LoginSource::Env));
        write(
            home.path(),
            ".codex/auth.json",
            &format!(r#"{{"tokens": {{"access_token": "{SECRET}"}}}}"#),
        );
        let l = check("codex", home.path(), &[]);
        assert_eq!(
            (l.logged_in, l.source),
            (Some(true), LoginSource::CredentialFile)
        );
        write(
            home.path(),
            ".codex/auth.json",
            &format!(r#"{{"OPENAI_API_KEY": "{SECRET}"}}"#),
        );
        assert_eq!(check("codex", home.path(), &[]).logged_in, Some(true));
        write(home.path(), ".codex/auth.json", "not json");
        let l = check("codex", home.path(), &[]);
        assert_eq!((l.logged_in, l.source), (None, LoginSource::Unknown));
    }

    #[test]
    fn harness_login_pi_providers_env_models() {
        let home = tempfile::tempdir().unwrap();
        let l = check("pi", home.path(), &[]);
        assert_eq!((l.logged_in, l.source), (Some(false), LoginSource::None));
        write(
            home.path(),
            ".pi/agent/auth.json",
            r#"{"zai": {"type": "api_key", "key": ""}}"#,
        );
        assert_eq!(check("pi", home.path(), &[]).logged_in, Some(false));
        let l = check("pi", home.path(), &[("ZAI_API_KEY", SECRET)]);
        assert_eq!((l.logged_in, l.source), (Some(true), LoginSource::Env));
        write(
            home.path(),
            ".pi/agent/auth.json",
            &format!(
                r#"{{"zai": {{"type": "api_key", "key": "{SECRET}"}}, "xai": {{"type": "oauth", "refresh": "{SECRET}"}}}}"#
            ),
        );
        let l = check("pi", home.path(), &[]);
        assert_eq!(
            (l.logged_in, l.source),
            (Some(true), LoginSource::CredentialFile)
        );
        assert!(l.how.contains("2 providers"), "{}", l.how);
        // PI_CODING_AGENT_DIR elsewhere with a models.json only: unknown.
        let dir = home.path().join("pi2");
        write(home.path(), "pi2/models.json", "{}");
        let l = check(
            "pi",
            home.path(),
            &[("PI_CODING_AGENT_DIR", dir.to_str().unwrap())],
        );
        assert_eq!((l.logged_in, l.source), (None, LoginSource::Unknown));
    }

    #[test]
    fn harness_login_opencode_providers_env_config() {
        let home = tempfile::tempdir().unwrap();
        let l = check("opencode", home.path(), &[]);
        assert_eq!((l.logged_in, l.source), (Some(false), LoginSource::None));
        let l = check("opencode", home.path(), &[("OPENROUTER_API_KEY", SECRET)]);
        assert_eq!((l.logged_in, l.source), (Some(true), LoginSource::Env));
        write(
            home.path(),
            ".local/share/opencode/auth.json",
            &format!(r#"{{"anthropic": {{"type": "oauth", "access": "{SECRET}"}}}}"#),
        );
        let l = check("opencode", home.path(), &[]);
        assert_eq!(
            (l.logged_in, l.source),
            (Some(true), LoginSource::CredentialFile)
        );
        assert!(l.how.contains("1 provider"), "{}", l.how);
        // XDG_DATA_HOME elsewhere, a global config present: unknown.
        let data = home.path().join("data");
        write(home.path(), ".config/opencode/opencode.json", "{}");
        let l = check(
            "opencode",
            home.path(),
            &[("XDG_DATA_HOME", data.to_str().unwrap())],
        );
        assert_eq!((l.logged_in, l.source), (None, LoginSource::Unknown));
    }

    #[test]
    fn harness_login_unknown_kind_has_no_check() {
        let home = tempfile::tempdir().unwrap();
        let var = |_: &str| None;
        let env = LoginEnv {
            home: home.path().to_path_buf(),
            var: &var,
            keychain: false,
        };
        assert!(login_status_in("gemini", &env).is_none());
        assert_eq!(LoginSource::CredentialFile.as_str(), "credential_file");
    }
}

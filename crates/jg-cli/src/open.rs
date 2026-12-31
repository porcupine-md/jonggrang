//! `jonggrang open <URL|FILE>`: open a link on the machine you are sitting
//! at. Inside a candi pane the candi server hands an http(s) URL to the most
//! recently active attached client (your laptop, also over `attach --remote`
//! and the tunnel), which applies its `[open]` policy. Outside candi, with no
//! client attached, or for a file, it uses this machine's opener. Panes get
//! `BROWSER` pointing here, so `gh auth login --web`, OAuth logins and docs
//! links land on the laptop. docs/remote.md "Opening links on this machine".

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{bail, Context, Result};

/// candi's variable for `attach --open allow|ask|off` (see candi's
/// `OPEN_POLICY_ENV_VAR`).
const OPEN_POLICY_VAR: &str = "CANDI_OPEN_POLICY";

/// Hand `attach --open P` to the embedded candi client. Called once, before
/// candi starts any thread.
pub fn set_attach_policy(policy: Option<&str>) {
    if let Some(policy) = policy {
        std::env::set_var(OPEN_POLICY_VAR, policy);
    }
}

/// What the environment says about where we run.
#[derive(Debug, Clone, Default)]
pub struct OpenEnv {
    /// Inside a candi pane (`CANDI_SOCKET_PATH` set).
    pub in_candi: bool,
    pub pane_id: Option<String>,
    pub agent: Option<String>,
}

impl OpenEnv {
    pub fn from_process() -> Self {
        let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        Self {
            in_candi: var("CANDI_SOCKET_PATH").is_some(),
            pane_id: var("CANDI_PANE_ID"),
            agent: var("JG_AGENT_NAME").or_else(|| var("JG_AGENT")),
        }
    }
}

/// How a target was handled.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Sent to the attached client (it may still ask, or refuse by policy).
    Client,
    /// Opened with this machine's opener; the reason it did not go to a client.
    Local(&'static str),
}

fn is_web_url(target: &str) -> bool {
    let lower = target.get(..8).unwrap_or(target).to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

/// Route one target. `request` asks the candi server; `local` runs this
/// machine's opener.
pub fn route(
    target: &str,
    env: &OpenEnv,
    request: impl FnOnce(&candi::OpenUrlRequest) -> std::io::Result<candi::OpenUrlResult>,
    local: impl FnOnce(&str) -> Result<()>,
) -> Result<Outcome> {
    if !is_web_url(target) {
        if target.contains("://") && !target.to_ascii_lowercase().starts_with("file://") {
            bail!("only http(s) URLs and files can be opened: {target}");
        }
        let path = target.strip_prefix("file://").unwrap_or(target);
        if !Path::new(path).exists() {
            bail!("no such file: {path}");
        }
        local(target)?;
        return Ok(Outcome::Local("files open on the machine that has them"));
    }
    if !env.in_candi {
        local(target)?;
        return Ok(Outcome::Local("not inside a candi pane"));
    }
    let req = candi::OpenUrlRequest {
        url: target.to_owned(),
        pane_id: env.pane_id.clone(),
        agent: env.agent.clone(),
    };
    let reason = match request(&req) {
        Ok(result) if result.delivered => return Ok(Outcome::Client),
        Ok(result) if result.error.as_deref() == Some("no_client") => "no client is attached",
        Ok(result) => bail!(
            "candi refused to open the link: {}",
            result
                .message
                .or(result.error)
                .unwrap_or_else(|| "unknown error".into())
        ),
        Err(_) => "the candi server did not answer",
    };
    local(target)?;
    Ok(Outcome::Local(reason))
}

/// This machine's opener: xdg-open / wslview, open, or the Windows URL
/// handler. The target is one argv element, never passed through a shell.
pub fn open_locally(target: &str) -> Result<()> {
    let mut cmd = local_opener()?;
    cmd.arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    // Our own BROWSER points back at `jonggrang open`: xdg-open would loop.
    if std::env::var_os("JONGGRANG_OPEN").is_some() {
        cmd.env_remove("BROWSER");
    }
    let status = cmd
        .status()
        .with_context(|| format!("cannot run {:?}", cmd.get_program()))?;
    if !status.success() {
        bail!("{:?} could not open {target} ({status})", cmd.get_program());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn local_opener() -> Result<Command> {
    Ok(Command::new("open"))
}

#[cfg(windows)]
fn local_opener() -> Result<Command> {
    // Not `cmd /c start`: cmd would interpret `&` in the URL.
    let mut cmd = Command::new("rundll32");
    cmd.arg("url.dll,FileProtocolHandler");
    Ok(cmd)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn local_opener() -> Result<Command> {
    let wsl = std::env::var_os("WSL_DISTRO_NAME").is_some();
    if wsl && which("wslview") {
        return Ok(Command::new("wslview"));
    }
    let display = ["DISPLAY", "WAYLAND_DISPLAY"]
        .iter()
        .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
    if !display && !wsl {
        bail!("no browser on this machine (no DISPLAY or WAYLAND_DISPLAY)");
    }
    if !which("xdg-open") {
        bail!("xdg-open is not installed");
    }
    Ok(Command::new("xdg-open"))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn which(program: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(program).is_file()))
}

pub fn run(targets: &[String]) -> Result<()> {
    let env = OpenEnv::from_process();
    let mut failed = 0;
    for target in targets {
        match route(target, &env, candi::request_open_url, open_locally) {
            Ok(Outcome::Client) => {
                eprintln!("jonggrang open: sent to your attached client: {target}")
            }
            Ok(Outcome::Local(reason)) => {
                eprintln!("jonggrang open: opened on this machine ({reason}): {target}")
            }
            Err(err) => {
                eprintln!("jonggrang open: {err:#}");
                failed += 1;
            }
        }
    }
    if failed > 0 {
        bail!("{failed} of {} could not be opened", targets.len());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const URL: &str = "https://github.com/login/device";

    fn in_pane() -> OpenEnv {
        OpenEnv {
            in_candi: true,
            pane_id: Some("p_4".into()),
            agent: Some("worker-1".into()),
        }
    }

    fn result(delivered: bool, error: Option<&str>) -> candi::OpenUrlResult {
        candi::OpenUrlResult {
            delivered,
            error: error.map(str::to_owned),
            message: error.map(|e| format!("because {e}")),
        }
    }

    #[test]
    fn open_in_a_pane_goes_to_the_client_with_pane_and_agent() {
        let seen = RefCell::new(None);
        let outcome = route(
            URL,
            &in_pane(),
            |req| {
                *seen.borrow_mut() = Some(req.clone());
                Ok(result(true, None))
            },
            |_| panic!("must not open locally"),
        )
        .unwrap();
        assert_eq!(outcome, Outcome::Client);
        let req = seen.into_inner().unwrap();
        assert_eq!(req.url, URL);
        assert_eq!(req.pane_id.as_deref(), Some("p_4"));
        assert_eq!(req.agent.as_deref(), Some("worker-1"));
    }

    #[test]
    fn open_falls_back_locally_when_detached_or_outside_candi() {
        let opened = RefCell::new(Vec::new());
        let local = |t: &str| {
            opened.borrow_mut().push(t.to_owned());
            Ok(())
        };
        let outcome = route(
            URL,
            &in_pane(),
            |_| Ok(result(false, Some("no_client"))),
            local,
        )
        .unwrap();
        assert!(matches!(outcome, Outcome::Local(r) if r.contains("no client")));
        let outcome = route(
            URL,
            &in_pane(),
            |_| Err(std::io::Error::other("refused")),
            |t: &str| {
                opened.borrow_mut().push(t.to_owned());
                Ok(())
            },
        )
        .unwrap();
        assert!(matches!(outcome, Outcome::Local(_)));
        let outcome = route(
            URL,
            &OpenEnv::default(),
            |_| panic!("no candi"),
            |t: &str| {
                opened.borrow_mut().push(t.to_owned());
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(outcome, Outcome::Local("not inside a candi pane"));
        assert_eq!(opened.into_inner().len(), 3);
    }

    #[test]
    fn open_reports_refusals_and_local_failures() {
        let err = route(
            URL,
            &in_pane(),
            |_| Ok(result(false, Some("rate_limited"))),
            |_| Ok(()),
        )
        .unwrap_err();
        assert!(err.to_string().contains("because rate_limited"), "{err}");
        let err = route(
            URL,
            &in_pane(),
            |_| Ok(result(false, Some("no_client"))),
            |_| bail!("no browser on this machine"),
        )
        .unwrap_err();
        assert!(err.to_string().contains("no browser"), "{err}");
    }

    #[test]
    fn open_files_locally_and_refuses_other_schemes() {
        let file = std::env::current_exe().unwrap();
        let file = file.to_str().unwrap();
        let outcome = route(
            file,
            &in_pane(),
            |_| panic!("files never go to the client"),
            |_| Ok(()),
        )
        .unwrap();
        assert!(matches!(outcome, Outcome::Local(_)));
        assert!(route("/no/such/file.html", &in_pane(), |_| panic!(), |_| Ok(())).is_err());
        assert!(route("javascript:alert(1)", &in_pane(), |_| panic!(), |_| Ok(())).is_err());
        assert!(route("ftp://x/y", &in_pane(), |_| panic!(), |_| Ok(())).is_err());
    }

    #[test]
    fn open_attach_policy_sets_the_candi_variable() {
        set_attach_policy(None);
        set_attach_policy(Some("off"));
        assert_eq!(std::env::var(OPEN_POLICY_VAR).as_deref(), Ok("off"));
        std::env::remove_var(OPEN_POLICY_VAR);
    }
}

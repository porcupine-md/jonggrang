//! `jonggrang autostart enable|disable|status`: bring teams back by
//! themselves after a reboot or a login. A user service (Linux: the
//! systemd user unit `jonggrang-autostart.service` in
//! `$XDG_CONFIG_HOME/systemd/user/`; macOS: the launchd agent
//! `dev.jonggrang.autostart` in `~/Library/LaunchAgents/`) runs the hidden
//! `jonggrang autostart run` once at login/boot. That runs
//! `jonggrang up --no-interactive` in every recorded project
//! (`jonggrang projects`) whose team was running (its runtime.json still
//! names a space: `down` forgets it) and is not live now, unless the
//! project opted out (`autostart disable --project P`, kept in
//! `$XDG_CONFIG_HOME/jonggrang/autostart.json`). `up` starts the candi
//! server and the agents, resumed with their own conversations where
//! they can be (docs/teams.md "Automatic resume"). docs/guide.md.

use crate::style::*;
use anyhow::{anyhow, bail, Context, Result};
use clap::Subcommand;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::process::Command;

pub const UNIT: &str = "jonggrang-autostart.service";
pub const LAUNCHD_LABEL: &str = "dev.jonggrang.autostart";
const STATE_FILE: &str = "autostart.json";

#[derive(Subcommand, Debug)]
pub enum AutostartCmd {
    /// Install and enable the user service (systemd user unit on Linux,
    /// launchd agent on macOS) that brings running teams back at
    /// login/boot. `--project P`: only take P's opt-out back.
    Enable {
        /// Let this project come back again (undo `disable --project`).
        #[arg(long, value_name = "DIR")]
        project: Option<PathBuf>,
    },
    /// Stop and remove the user service. `--project P`: keep the service,
    /// leave only P out.
    Disable {
        /// Leave this project out of autostart.
        #[arg(long, value_name = "DIR")]
        project: Option<PathBuf>,
    },
    /// Whether the service is installed and which projects it would start.
    Status,
    /// What the service runs: `up --no-interactive` in every project whose
    /// team was running. `--dry-run`: print them, start nothing.
    #[command(hide = true)]
    Run {
        #[arg(long)]
        dry_run: bool,
    },
}

/// `$XDG_CONFIG_HOME/jonggrang/autostart.json`.
#[derive(Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    /// Project roots left out (canonical).
    #[serde(default)]
    pub disabled: Vec<PathBuf>,
}

fn config_base(xdg: Option<String>, home: Option<String>) -> Option<PathBuf> {
    xdg.filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            home.filter(|v| !v.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })
}

/// The state file's path from `$XDG_CONFIG_HOME` / `$HOME` values.
pub fn state_path_from(xdg: Option<String>, home: Option<String>) -> Option<PathBuf> {
    Some(config_base(xdg, home)?.join("jonggrang").join(STATE_FILE))
}

/// The systemd unit's path from `$XDG_CONFIG_HOME` / `$HOME` values.
pub fn unit_path_from(xdg: Option<String>, home: Option<String>) -> Option<PathBuf> {
    Some(config_base(xdg, home)?.join("systemd/user").join(UNIT))
}

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok()
}

fn state_path() -> Result<PathBuf> {
    state_path_from(env("XDG_CONFIG_HOME"), env("HOME")).ok_or_else(|| anyhow!("$HOME is not set"))
}

fn home() -> Result<PathBuf> {
    env("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("$HOME is not set"))
}

fn service_path() -> Result<PathBuf> {
    if cfg!(target_os = "macos") {
        Ok(home()?
            .join("Library/LaunchAgents")
            .join(format!("{LAUNCHD_LABEL}.plist")))
    } else {
        unit_path_from(env("XDG_CONFIG_HOME"), env("HOME"))
            .ok_or_else(|| anyhow!("$HOME is not set"))
    }
}

pub fn load_state(file: &Path) -> State {
    std::fs::read_to_string(file)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save_state(file: &Path, s: &State) -> Result<()> {
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d)?;
    }
    std::fs::write(file, serde_json::to_string_pretty(s)?)?;
    Ok(())
}

fn canon(p: &Path) -> PathBuf {
    p.canonicalize().unwrap_or_else(|_| p.to_path_buf())
}

/// Leave `root` out (`off`) or take it back in. `true`: something changed.
pub fn set_project(file: &Path, root: &Path, off: bool) -> Result<bool> {
    let root = canon(root);
    let mut s = load_state(file);
    let had = s.disabled.iter().any(|d| canon(d) == root);
    if off == had {
        return Ok(false);
    }
    if off {
        s.disabled.push(root);
    } else {
        s.disabled.retain(|d| canon(d) != root);
    }
    save_state(file, &s)?;
    Ok(true)
}

/// systemd quoting for one ExecStart word.
fn systemd_word(w: &str) -> String {
    if !w.is_empty()
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-:=+@,".contains(c))
    {
        w.to_string()
    } else {
        format!(
            "\"{}\"",
            w.replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('%', "%%")
        )
    }
}

/// The systemd user unit: `exe autostart run` once per login/boot.
pub fn systemd_unit(exe: &str) -> String {
    format!(
        "[Unit]\nDescription=jonggrang: bring running teams back\n\
         After=default.target network-online.target\n\n\
         [Service]\nType=oneshot\nRemainAfterExit=yes\nExecStart={} autostart run\n\n\
         [Install]\nWantedBy=default.target\n",
        systemd_word(exe)
    )
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The launchd agent: `exe autostart run` at load, not kept alive.
pub fn launchd_plist(exe: &str, log: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>{LAUNCHD_LABEL}</string>\n\
         \x20 <key>ProgramArguments</key>\n  <array>\n    <string>{}</string>\n    <string>autostart</string>\n    <string>run</string>\n  </array>\n\
         \x20 <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <false/>\n\
         \x20 <key>StandardErrorPath</key>\n  <string>{}</string>\n</dict>\n</plist>\n",
        xml(exe),
        xml(log)
    )
}

fn run_cmd(cmd: &mut Command) -> Result<String> {
    let out = cmd
        .output()
        .with_context(|| format!("running {:?}", cmd.get_program()))?;
    if !out.status.success() {
        bail!(
            "{:?} failed: {}",
            cmd.get_program(),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// What `run` does with one recorded project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pick {
    pub path: PathBuf,
    /// `None`: start it; else why it is left alone.
    pub skip: Option<String>,
}

/// Which recorded projects `run` starts, pure: those whose team was
/// running (`was_running`: runtime.json still names a space), not live
/// now and not left out.
pub fn plan(
    roots: &[PathBuf],
    st: &State,
    was_running: impl Fn(&Path) -> bool,
    live: impl Fn(&Path) -> bool,
) -> Vec<Pick> {
    roots
        .iter()
        .map(|r| {
            let skip = if st.disabled.iter().any(|d| d == r || canon(d) == canon(r)) {
                Some("left out (autostart enable --project)".to_string())
            } else if !was_running(r) {
                Some("its team was not running".into())
            } else if live(r) {
                Some("already running".into())
            } else {
                None
            };
            Pick {
                path: r.clone(),
                skip,
            }
        })
        .collect()
}

fn current_plan() -> Result<Vec<Pick>> {
    let roots: Vec<PathBuf> = crate::projects::global_path()
        .map(|f| crate::projects::list_in(&f))
        .unwrap_or_default()
        .into_iter()
        .map(|e| e.path)
        .collect();
    let st = load_state(&state_path()?);
    Ok(plan(
        &roots,
        &st,
        |r| crate::runtime::recorded_workspace(r).is_some(),
        |r| crate::projects::live(r).is_some(),
    ))
}

fn installed() -> bool {
    service_path().is_ok_and(|p| p.exists())
}

pub fn run(cmd: AutostartCmd, json: bool) -> Result<i32> {
    match cmd {
        AutostartCmd::Enable { project: Some(p) } => project_switch(&p, false, json),
        AutostartCmd::Disable { project: Some(p) } => project_switch(&p, true, json),
        AutostartCmd::Enable { project: None } => enable(json),
        AutostartCmd::Disable { project: None } => disable(json),
        AutostartCmd::Status => status(json),
        AutostartCmd::Run { dry_run } => start_all(dry_run, json),
    }
}

fn project_switch(p: &Path, off: bool, json: bool) -> Result<i32> {
    let root = canon(p);
    let changed = set_project(&state_path()?, &root, off)?;
    if json {
        println!(
            "{}",
            json!({"project": root, "autostart": !off, "changed": changed})
        );
    } else if off {
        println!("{} {} is left out of autostart", green("✔"), root.display());
    } else {
        println!(
            "{} {} comes back with autostart",
            green("✔"),
            root.display()
        );
    }
    Ok(0)
}

fn enable(json: bool) -> Result<i32> {
    if crate::agentcmd::resume::running_as_root() {
        bail!("autostart is a per-user service: run it as your own user, not as root");
    }
    let exe = std::env::current_exe()
        .context("finding this binary")?
        .to_string_lossy()
        .into_owned();
    let path = service_path()?;
    std::fs::create_dir_all(path.parent().expect("parent"))?;
    let mut hint = None;
    if cfg!(target_os = "macos") {
        let log = home()?.join("Library/Logs/jonggrang-autostart.log");
        std::fs::write(&path, launchd_plist(&exe, &log.to_string_lossy()))?;
        let p = path.to_string_lossy().into_owned();
        let _ = run_cmd(Command::new("launchctl").args(["unload", &p]));
        run_cmd(Command::new("launchctl").args(["load", "-w", &p]))?;
    } else if cfg!(target_os = "linux") {
        std::fs::write(&path, systemd_unit(&exe))?;
        run_cmd(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
        // enable only: `--now` would start every recorded team right away.
        run_cmd(Command::new("systemctl").args(["--user", "enable", UNIT]))?;
        let user = env("USER").filter(|u| !u.is_empty());
        let off = user
            .and_then(|u| {
                run_cmd(Command::new("loginctl").args(["show-user", &u, "--property=Linger"])).ok()
            })
            .is_some_and(|o| crate::tunnel::service::linger_says_off(&o));
        if off {
            hint = Some(
                "lingering is off: teams come back at your next login, not at boot. \
                 Start them at boot with: loginctl enable-linger $USER"
                    .to_string(),
            );
        }
    } else {
        bail!("autostart supports Linux (systemd) and macOS (launchd)");
    }
    if json {
        println!(
            "{}",
            json!({"service": path, "installed": true, "hint": hint})
        );
    } else {
        println!(
            "{} autostart installed ({}): running teams come back at login/boot",
            green("✔"),
            path.display()
        );
        if let Some(h) = hint {
            println!("{h}");
        }
    }
    Ok(0)
}

fn disable(json: bool) -> Result<i32> {
    let path = service_path()?;
    let was = path.exists();
    if was {
        if cfg!(target_os = "macos") {
            let _ =
                run_cmd(Command::new("launchctl").args(["unload", "-w", &path.to_string_lossy()]));
            std::fs::remove_file(&path)?;
        } else {
            let _ = run_cmd(Command::new("systemctl").args(["--user", "disable", UNIT]));
            std::fs::remove_file(&path)?;
            let _ = run_cmd(Command::new("systemctl").args(["--user", "daemon-reload"]));
        }
    }
    if json {
        println!("{}", json!({"service": path, "removed": was}));
    } else if was {
        println!("{} autostart removed", green("✔"));
    } else {
        println!("autostart was not installed");
    }
    Ok(0)
}

fn status(json: bool) -> Result<i32> {
    let on = installed();
    let picks = current_plan()?;
    if json {
        println!(
            "{}",
            json!({"installed": on, "service": service_path().ok(), "projects": picks})
        );
        return Ok(0);
    }
    println!(
        "autostart: {}",
        if on {
            green("enabled")
        } else {
            dim("not installed (jonggrang autostart enable)")
        }
    );
    for p in &picks {
        match &p.skip {
            None => println!("  {} {}  would start", green("▶"), p.path.display()),
            Some(why) => println!("  {} {}  {}", dim("·"), p.path.display(), dim(why)),
        }
    }
    Ok(0)
}

/// `autostart run`: `up --no-interactive` in each project to start.
fn start_all(dry_run: bool, json: bool) -> Result<i32> {
    if crate::agentcmd::resume::running_as_root() {
        bail!("autostart never starts teams as root");
    }
    let exe = std::env::current_exe().context("finding this binary")?;
    let mut out = Vec::new();
    let mut failed = 0;
    for p in current_plan()? {
        if p.skip.is_some() || dry_run {
            out.push(json!({"path": p.path, "skip": p.skip, "started": false}));
            continue;
        }
        let st = Command::new(&exe)
            .args(["up", "--no-interactive"])
            .current_dir(&p.path)
            // A clean identity: never an agent's or another session's.
            .env_remove("JG_ROOT")
            .env_remove("JG_AGENT")
            .env_remove("JG_ROLE")
            .env_remove("CANDI_SESSION")
            .env_remove("CANDI_SOCKET_PATH")
            .stdin(std::process::Stdio::null())
            .status();
        let ok = st.as_ref().is_ok_and(|s| s.success());
        if !ok {
            failed += 1;
            eprintln!("autostart: up in {} failed: {st:?}", p.path.display());
        }
        out.push(json!({"path": p.path, "skip": null, "started": ok}));
    }
    if json {
        println!("{}", json!({"dry_run": dry_run, "projects": out}));
    } else {
        for o in &out {
            println!("{o}");
        }
    }
    Ok(if failed == 0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_service_files() {
        let unit = systemd_unit("/opt/my bin/jonggrang");
        assert!(
            unit.contains("ExecStart=\"/opt/my bin/jonggrang\" autostart run\n"),
            "{unit}"
        );
        assert!(unit.contains("Type=oneshot"));
        assert!(unit.contains("WantedBy=default.target"));
        let plist = launchd_plist("/usr/local/bin/jonggrang", "/tmp/a&b.log");
        assert!(plist.contains("<string>dev.jonggrang.autostart</string>"));
        assert!(plist.contains(
            "<string>/usr/local/bin/jonggrang</string>\n    <string>autostart</string>\n    <string>run</string>"
        ));
        assert!(plist.contains("<false/>"));
        assert!(plist.contains("/tmp/a&amp;b.log"));
    }

    #[test]
    fn autostart_paths_follow_xdg() {
        assert_eq!(
            unit_path_from(Some("/x/cfg".into()), Some("/h".into())),
            Some(PathBuf::from(
                "/x/cfg/systemd/user/jonggrang-autostart.service"
            ))
        );
        assert_eq!(
            state_path_from(Some(String::new()), Some("/h".into())),
            Some(PathBuf::from("/h/.config/jonggrang/autostart.json"))
        );
        assert_eq!(state_path_from(None, None), None);
    }

    #[test]
    fn autostart_project_opt_out_round_trips() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("cfg/jonggrang/autostart.json");
        let proj = d.path().join("p");
        std::fs::create_dir_all(&proj).unwrap();
        assert!(set_project(&f, &proj, true).unwrap());
        assert!(!set_project(&f, &proj, true).unwrap());
        assert_eq!(load_state(&f).disabled, vec![canon(&proj)]);
        assert!(set_project(&f, &proj, false).unwrap());
        assert!(load_state(&f).disabled.is_empty());
    }

    #[test]
    fn autostart_plan_starts_only_stopped_running_teams() {
        let roots: Vec<PathBuf> = ["/p/a", "/p/b", "/p/c", "/p/d"]
            .iter()
            .map(PathBuf::from)
            .collect();
        let st = State {
            disabled: vec![PathBuf::from("/p/d")],
        };
        let picks = plan(
            &roots,
            &st,
            |r| r != Path::new("/p/b"),
            |r| r == Path::new("/p/c"),
        );
        let started: Vec<_> = picks
            .iter()
            .filter(|p| p.skip.is_none())
            .map(|p| p.path.clone())
            .collect();
        assert_eq!(started, vec![PathBuf::from("/p/a")]);
        assert!(picks[1].skip.as_deref().unwrap().contains("not running"));
        assert!(picks[2].skip.as_deref().unwrap().contains("already"));
        assert!(picks[3].skip.as_deref().unwrap().contains("left out"));
    }
}

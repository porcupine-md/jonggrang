//! `tunnel up --service` / `tunnel down --service`: the daemon as a user
//! service. Linux: a systemd user unit `jonggrang-tunnel.service` in
//! `$XDG_CONFIG_HOME/systemd/user/` (with a hint when lingering is off, so
//! it runs only while you are logged in). macOS: a launchd agent
//! `dev.jonggrang.tunnel` in `~/Library/LaunchAgents/`.

use anyhow::{anyhow, bail, Context, Result};
use serde_json::json;
use std::path::PathBuf;
use std::process::Command;

pub const UNIT: &str = "jonggrang-tunnel.service";
pub const LAUNCHD_LABEL: &str = "dev.jonggrang.tunnel";

fn home() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("$HOME is not set"))
}

fn exe() -> Result<String> {
    Ok(std::env::current_exe()
        .context("finding this binary")?
        .to_string_lossy()
        .into_owned())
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

/// The systemd user unit running `exe args…`.
pub fn systemd_unit(exe: &str, args: &[String]) -> String {
    let cmd: Vec<String> = std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(systemd_word)
        .collect();
    format!(
        "[Unit]\nDescription=jonggrang tunnel daemon\nAfter=network-online.target\n\
         Wants=network-online.target\n\n[Service]\nExecStart={}\nRestart=on-failure\nRestartSec=5\n\n\
         [Install]\nWantedBy=default.target\n",
        cmd.join(" ")
    )
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The launchd agent plist running `exe args…`.
pub fn launchd_plist(exe: &str, args: &[String], log: &str) -> String {
    let words: String = std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(|w| format!("    <string>{}</string>\n", xml(w)))
        .collect();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n  <key>Label</key>\n  <string>{LAUNCHD_LABEL}</string>\n\
         \x20 <key>ProgramArguments</key>\n  <array>\n{words}  </array>\n\
         \x20 <key>RunAtLoad</key>\n  <true/>\n  <key>KeepAlive</key>\n  <true/>\n\
         \x20 <key>StandardErrorPath</key>\n  <string>{}</string>\n</dict>\n</plist>\n",
        xml(log)
    )
}

fn unit_path() -> Result<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .map_or_else(|| home().map(|h| h.join(".config")), Ok)?;
    Ok(base.join("systemd/user").join(UNIT))
}

fn plist_path() -> Result<PathBuf> {
    Ok(home()?
        .join("Library/LaunchAgents")
        .join(format!("{LAUNCHD_LABEL}.plist")))
}

fn run(cmd: &mut Command) -> Result<String> {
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

/// Is lingering off for this user (`loginctl show-user`)? `None`: unknown.
fn linger_off() -> Option<bool> {
    let user = std::env::var("USER").ok().filter(|u| !u.is_empty())?;
    let out = run(Command::new("loginctl").args(["show-user", &user, "--property=Linger"])).ok()?;
    Some(linger_says_off(&out))
}

pub fn linger_says_off(out: &str) -> bool {
    out.lines().any(|l| l.trim() == "Linger=no")
}

pub fn install(args: &[String], json: bool) -> Result<i32> {
    let exe = exe()?;
    let (path, hint) = if cfg!(target_os = "macos") {
        let path = plist_path()?;
        let log = home()?.join("Library/Logs/jonggrang-tunnel.log");
        std::fs::create_dir_all(path.parent().expect("parent"))?;
        std::fs::write(&path, launchd_plist(&exe, args, &log.to_string_lossy()))?;
        let p = path.to_string_lossy().into_owned();
        let _ = run(Command::new("launchctl").args(["unload", &p]));
        run(Command::new("launchctl").args(["load", "-w", &p]))?;
        (path, None)
    } else if cfg!(target_os = "linux") {
        let path = unit_path()?;
        std::fs::create_dir_all(path.parent().expect("parent"))?;
        std::fs::write(&path, systemd_unit(&exe, args))?;
        run(Command::new("systemctl").args(["--user", "daemon-reload"]))?;
        run(Command::new("systemctl").args(["--user", "enable", "--now", UNIT]))?;
        let hint = linger_off().filter(|off| *off).map(|_| {
            "lingering is off: the daemon stops when you log out. Keep it running with: \
             loginctl enable-linger $USER"
                .to_string()
        });
        (path, hint)
    } else {
        bail!("tunnel up --service supports Linux (systemd) and macOS (launchd)");
    };
    let v = json!({"service": path, "installed": true, "hint": hint});
    if json {
        println!("{v}");
    } else {
        println!(
            "tunnel daemon installed as a user service ({}); `jonggrang tunnel status` shows its ticket",
            path.display()
        );
        if let Some(h) = hint {
            println!("{h}");
        }
    }
    Ok(0)
}

/// Stops and removes the user service; `false` when none was installed.
pub fn uninstall() -> Result<bool> {
    if cfg!(target_os = "macos") {
        let path = plist_path()?;
        if !path.exists() {
            return Ok(false);
        }
        let _ = run(Command::new("launchctl").args(["unload", "-w", &path.to_string_lossy()]));
        std::fs::remove_file(&path)?;
        Ok(true)
    } else {
        let path = unit_path()?;
        if !path.exists() {
            return Ok(false);
        }
        let _ = run(Command::new("systemctl").args(["--user", "disable", "--now", UNIT]));
        std::fs::remove_file(&path)?;
        let _ = run(Command::new("systemctl").args(["--user", "daemon-reload"]));
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_service_files() {
        let args = crate::tunnel::up_args(
            &["https://r.example/".into()],
            false,
            false,
            None,
            &[],
            &[],
            None,
        );
        let unit = systemd_unit("/opt/my bin/jonggrang", &args);
        assert!(
            unit.contains(
                "ExecStart=\"/opt/my bin/jonggrang\" tunnel up --relay https://r.example/ --no-ssh\n"
            ),
            "{unit}"
        );
        assert!(unit.contains("WantedBy=default.target"));
        assert!(unit.contains("Restart=on-failure"));
        let plist = launchd_plist("/usr/local/bin/jonggrang", &args, "/tmp/a&b.log");
        assert!(plist.contains("<string>dev.jonggrang.tunnel</string>"));
        assert!(plist
            .contains("<string>/usr/local/bin/jonggrang</string>\n    <string>tunnel</string>"));
        assert!(plist.contains("/tmp/a&amp;b.log"));
        assert!(linger_says_off("Linger=no\n"));
        assert!(!linger_says_off("Linger=yes\n"));
    }
}

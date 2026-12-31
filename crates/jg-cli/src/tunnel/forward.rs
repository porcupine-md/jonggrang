//! `jonggrang tunnel forward` (TCP port forwards, `-L`/`-R`/`--open`) and
//! `jonggrang tunnel cp` (file copy both ways) for a saved tunnel machine.
//! The wire and the host's policy live in `jg_tunnel::portfwd` and
//! `jg_tunnel::copy`.

use std::io::{IsTerminal, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use jg_tunnel::copy::{self, Side, Summary};
use jg_tunnel::portfwd::{self, FwdEvent, Spec};
use jg_tunnel::store::TunnelDir;
use jg_tunnel::tokio;
use jg_tunnel::{Ticket, Tunnel};
use serde_json::json;

/// The saved machine's ticket and this device's key.
fn machine(dir: &TunnelDir, name: &str) -> Result<(Ticket, jg_tunnel::iroh::SecretKey)> {
    let machines = jg_tunnel::store::Machines::load(&dir.machines())?;
    let (_, ticket) = jg_tunnel::client::resolve_machine(&machines, name)?;
    let key_path = dir.device_key();
    if !key_path.exists() {
        bail!("this machine has no tunnel device key: pair it first (`jonggrang tunnel join <ticket>`)");
    }
    Ok((ticket, jg_tunnel::load_or_create_secret_key(&key_path)?))
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?)
}

/// Opens `url` in this machine's browser, without a shell.
fn open_url(url: &str) -> Result<()> {
    let prog = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let st = std::process::Command::new(prog)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()?;
    if !st.success() {
        bail!("{prog} failed ({st})");
    }
    Ok(())
}

/// `tunnel forward <machine> [-L spec]… [-R spec]… [--open PORT]`.
pub fn forward(
    dir: &TunnelDir,
    name: &str,
    local: &[String],
    remote: &[String],
    open: Option<u16>,
    json: bool,
) -> Result<i32> {
    let mut specs_l = local
        .iter()
        .map(|s| Spec::parse(s))
        .collect::<Result<Vec<_>>>()?;
    let specs_r = remote
        .iter()
        .map(|s| Spec::parse(s))
        .collect::<Result<Vec<_>>>()?;
    if let Some(p) = open {
        specs_l.push(Spec {
            bind: "127.0.0.1".into(),
            port: 0,
            host: "127.0.0.1".into(),
            host_port: p,
        });
    }
    if specs_l.is_empty() && specs_r.is_empty() {
        bail!("nothing to forward: give -L, -R or --open (see `jonggrang tunnel forward --help`)");
    }
    let (ticket, key) = machine(dir, name)?;
    let rt = runtime()?;
    let name = name.to_string();
    let r = rt.block_on(async move {
        let t = Tunnel::bind(key, jg_tunnel::client_config(&ticket)).await?;
        let listeners = portfwd::bind_local(&specs_l).await?;
        for (s, l) in &listeners {
            let at = l.local_addr()?;
            say(
                json,
                json!({"event": "listening", "side": "local", "addr": at.to_string(),
                       "target": format!("{}:{}", s.host, s.host_port)}),
                format!("-L {at} -> {}:{} on {name}", s.host, s.host_port),
            );
            if open == Some(s.host_port) && s.port == 0 {
                let url = format!("http://127.0.0.1:{}/", at.port());
                if let Err(e) = open_url(&url) {
                    eprintln!("cannot open a browser ({e:#}); open {url}");
                } else {
                    say(
                        json,
                        json!({"event": "opened", "url": url}),
                        format!("opened {url}"),
                    );
                }
            }
        }
        let host = name.clone();
        let events: Arc<dyn Fn(FwdEvent) + Send + Sync> = Arc::new(move |e| match e {
            FwdEvent::Connected => say(
                json,
                json!({"event": "connected"}),
                format!("connected to {host} (Ctrl-C stops the forwards)"),
            ),
            FwdEvent::RemoteListening { spec, port } => say(
                json,
                json!({"event": "listening", "side": "remote", "port": port,
                       "target": format!("{}:{}", spec.host, spec.host_port)}),
                format!(
                    "-R {}:{port} on {host} -> {}:{}",
                    spec.bind, spec.host, spec.host_port
                ),
            ),
            FwdEvent::Lost { why, retry } => say(
                json,
                json!({"event": "lost", "error": why, "retry_secs": retry.as_secs()}),
                format!(
                    "connection lost: {why}; reconnecting in {}s",
                    retry.as_secs()
                ),
            ),
            FwdEvent::Failed { spec, why } => say(
                json,
                json!({"event": "failed", "spec": spec.text(), "error": why}),
                format!("{}: {why}", spec.text()),
            ),
        });
        let res = tokio::select! {
            r = portfwd::run(t.clone(), ticket, listeners, specs_r, events) => r,
            _ = tokio::signal::ctrl_c() => Ok(()),
        };
        let _ = tokio::time::timeout(Duration::from_secs(1), t.close()).await;
        res
    });
    rt.shutdown_timeout(Duration::from_millis(100));
    r?;
    Ok(0)
}

fn say(json: bool, v: serde_json::Value, text: String) {
    if json {
        println!("{v}");
    } else {
        eprintln!("{text}");
    }
}

/// A progress line on stderr (a terminal only), at most 5 times a second.
fn progress_line() -> impl FnMut(u64) + Send {
    let tty = std::io::stderr().is_terminal();
    let start = Instant::now();
    let (mut total, mut last) = (0u64, Instant::now() - Duration::from_secs(1));
    move |n| {
        total += n;
        if tty && last.elapsed() >= Duration::from_millis(200) {
            last = Instant::now();
            let secs = start.elapsed().as_secs_f64().max(0.001);
            eprint!(
                "\r\x1b[K{} ({}/s)",
                human(total),
                human((total as f64 / secs) as u64)
            );
            let _ = std::io::stderr().flush();
        }
    }
}

fn human(n: u64) -> String {
    const U: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let (mut v, mut i) = (n as f64, 0);
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", U[i])
    }
}

/// `tunnel cp [-r] [--force] <src> <dst>`, one side `machine:path`.
pub fn cp(
    dir: &TunnelDir,
    src: &str,
    dst: &str,
    recursive: bool,
    force: bool,
    json: bool,
) -> Result<i32> {
    let (from, to) = (Side::parse(src), Side::parse(dst));
    let (name, up) = match (&from, &to) {
        (Side::Remote { machine, .. }, Side::Local(_)) => (machine.clone(), false),
        (Side::Local(_), Side::Remote { machine, .. }) => (machine.clone(), true),
        (Side::Remote { .. }, Side::Remote { .. }) => {
            bail!("both sides are machines: copy to this machine first")
        }
        (Side::Local(_), Side::Local(_)) => {
            bail!("neither side is machine:path (write a local path with a colon as ./a:b)")
        }
    };
    let (ticket, key) = machine(dir, &name)?;
    let rt = runtime()?;
    let r: Result<Summary> = rt.block_on(async move {
        let t = Tunnel::bind(key, jg_tunnel::client_config(&ticket)).await?;
        let conn = jg_tunnel::client::dial(&t, &ticket).await?;
        let mut progress = progress_line();
        let r = match (from, to) {
            (Side::Remote { path, .. }, Side::Local(local)) => {
                copy::get(conn.clone(), &path, &local, recursive, force, &mut progress).await
            }
            (Side::Local(local), Side::Remote { path, .. }) => {
                copy::put(
                    conn.clone(),
                    Path::new(&local),
                    &path,
                    recursive,
                    force,
                    &mut progress,
                )
                .await
            }
            _ => unreachable!("checked above"),
        };
        conn.close(jg_tunnel::daemon::CLOSE_DONE.into(), b"done");
        let _ = tokio::time::timeout(Duration::from_secs(1), t.close()).await;
        r
    });
    rt.shutdown_timeout(Duration::from_millis(100));
    if std::io::stderr().is_terminal() {
        eprint!("\r\x1b[K");
    }
    let s = r?;
    for w in &s.warnings {
        eprintln!("warning: {w}");
    }
    let where_ = if up {
        format!("{name}:{}", s.target)
    } else {
        s.target.clone()
    };
    if json {
        let v =
            json!({"target": where_, "files": s.files, "bytes": s.bytes, "warnings": s.warnings});
        println!("{v}");
    } else {
        println!("copied {} file(s), {} to {where_}", s.files, human(s.bytes));
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_well() {
        assert_eq!(human(10), "10 B");
        assert_eq!(human(2048), "2.0 KiB");
        assert_eq!(human(5 * 1024 * 1024), "5.0 MiB");
    }
}

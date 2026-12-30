//! A throwaway lite host for SDK integration tests in other languages
//! (Python, TypeScript, …): the real tunnel daemon in-process, relays off,
//! lite on `127.0.0.1:0`, driven over stdin and reporting on stdout.
//!
//! Agents may not run `jonggrang tunnel up` or `tunnel pair` (granting
//! access to a machine is the user's call), so SDK tests start this instead.
//! It never reads the user's tunnel dir: everything lives under `--dir`.
//!
//! ```text
//! cargo run -p jg-tunnel --example lite_host -- \
//!     --dir /tmp/t/tunnel --exe target/debug/jonggrang [--project DIR]...
//! ```
//!
//! stdout, one JSON object per line:
//! `{"event":"ready","addr":"127.0.0.1:PORT","host_id":"<hex>"}` first, then
//! one answer per command. stdin commands, one per line:
//!
//! - `pair <mode> [deny]`: offer a pairing code (`{"event":"offer","code":…}`);
//!   the next request with it is approved (or denied) and reported as
//!   `{"event":"approved"|"denied","name":…,"device":…}`.
//! - `mode <device> <mode>`: change a paired device's mode (live
//!   connections are closed with code 3), `{"event":"ok"}`.
//! - `revoke <device>`: drop a device (live connections get code 2).
//! - `quit` (or end of input): stop the daemon (code 4) and exit.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jg_tunnel::daemon::{Answer, Daemon, DaemonConfig};
use jg_tunnel::mode::Mode;
use jg_tunnel::store::{Devices, TunnelDir};
use jg_tunnel::tokio;
use jg_tunnel::Relay;
use serde_json::{json, Value};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let mut dir = None;
    let mut exe = None;
    let mut projects = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let v = args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--dir" => dir = Some(PathBuf::from(v)),
            "--exe" => exe = Some(PathBuf::from(v)),
            "--project" => projects.push(PathBuf::from(v)),
            _ => panic!("unknown argument {a}"),
        }
    }
    let dir = TunnelDir::new(dir.expect("--dir"));
    let out = Arc::new(Mutex::new(std::io::stdout()));
    let say = {
        let out = out.clone();
        move |v: Value| {
            let mut o = out.lock().unwrap();
            let _ = writeln!(o, "{v}");
            let _ = o.flush();
        }
    };

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let mut cfg = DaemonConfig::new(dir.clone());
    cfg.relay = Relay::Disabled;
    cfg.address_lookup = false;
    cfg.mdns = false;
    cfg.bind_addr = Some("127.0.0.1:0".parse().unwrap());
    cfg.approve_timeout = Duration::from_secs(60);
    cfg.exe = exe.expect("--exe");
    cfg.operator_projects = projects;
    cfg.lite = vec!["127.0.0.1:0".parse().unwrap()];
    let d: Daemon = rt
        .block_on(Daemon::start(cfg))
        .expect("starting the daemon");
    say(json!({
        "event": "ready",
        "addr": d.lite_addrs()[0].to_string(),
        "host_id": hex(d.id().as_bytes()),
    }));

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let words: Vec<&str> = line.split_whitespace().collect();
        let res: Result<Value, String> = match words.as_slice() {
            [] => continue,
            ["quit"] => break,
            ["pair", mode, rest @ ..] => match mode.parse::<Mode>() {
                Err(e) => Err(e.to_string()),
                Ok(mode) => {
                    let deny = rest.first() == Some(&"deny");
                    let mut offer = d.offer_pair(mode, None, Duration::from_secs(600));
                    let say = say.clone();
                    rt.spawn(async move {
                        if let Some(a) = offer.requests.recv().await {
                            let (name, device) = (a.name.clone(), a.device.clone());
                            if deny {
                                a.answer(Answer::Deny("denied by the test host".into()));
                            } else {
                                a.answer(Answer::Approve);
                            }
                            let event = if deny { "denied" } else { "approved" };
                            say(json!({"event": event, "name": name, "device": device}));
                        }
                    });
                    Ok(json!({"event": "offer", "code": offer.code}))
                }
            },
            ["mode", device, mode] => {
                mode.parse::<Mode>()
                    .map_err(|e| e.to_string())
                    .and_then(|mode| {
                        edit(&d, &dir, |devs| {
                            let mut dev = devs.get(device).ok_or("no such device")?.clone();
                            dev.mode = mode;
                            devs.upsert(dev);
                            Ok(())
                        })
                    })
            }
            ["revoke", device] => edit(&d, &dir, |devs| {
                devs.remove(device).map(|_| ()).ok_or("no such device")
            }),
            _ => Err(format!("unknown command: {line}")),
        };
        say(res.unwrap_or_else(|e| json!({"event": "error", "error": e})));
    }
    rt.block_on(d.shutdown());
}

/// Edits devices.json and makes the daemon reload it.
fn edit(
    d: &Daemon,
    dir: &TunnelDir,
    f: impl FnOnce(&mut Devices) -> Result<(), &'static str>,
) -> Result<Value, String> {
    let mut devs = Devices::load(&dir.devices()).map_err(|e| e.to_string())?;
    f(&mut devs)?;
    devs.save(&dir.devices()).map_err(|e| e.to_string())?;
    d.reload().map_err(|e| e.to_string())?;
    Ok(json!({"event": "ok"}))
}

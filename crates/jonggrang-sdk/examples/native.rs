//! What a native desktop client does, one step per subcommand, over a
//! saved machine (iroh or lite, whichever it was paired over). The
//! `native-client-api` e2e scenario (e2e/50-native-client-api.yaml) drives
//! it; it is also a compact example of the API such a client uses.
//!
//! ```text
//! native <machine> <project> info                  transport, grant, push, host_info
//! native <machine> <project> call TOOL [JSON]      one tool call: its text
//! native <machine> <project> raw METHOD [JSON]     one JSON-RPC request
//! native <machine> <project> stream PANE MATCH [TEXT]
//!     watch PANE: the snapshot, then raw output until it contains MATCH
//!     (TEXT, when given, is sent to the pane with pane_send first)
//! native <machine> <project> push KINDS WANT… [--cursor C] [--secs N]
//!     subscribe to events (KINDS comma-separated); print each one and stop
//!     once every WANT substring was seen in some event
//! ```
//!
//! Results print as `key=value` lines or JSON; failures print
//! `error <kind>: …` (`code=<code>` for a tool error) and exit 1.
//! Uses jonggrang's own tunnel dir (XDG_CONFIG_HOME) for the key and machines.

use std::time::{Duration, Instant};

use jonggrang_sdk::{Client, Error, EventFilter, FileStore, PaneEvent, PaneOptions};
use serde_json::{json, Value};

#[tokio::main]
async fn main() {
    match run().await {
        Ok(()) => {}
        Err(e) => {
            match &e {
                Error::Tool {
                    tool,
                    message,
                    code,
                } => {
                    println!(
                        "error tool {tool}: code={} {message}",
                        code.as_deref().unwrap_or("-")
                    )
                }
                Error::Rpc { code, message } => println!("error rpc: code={code} {message}"),
                other => println!("error {}: {other}", kind(other)),
            }
            std::process::exit(1);
        }
    }
}

fn kind(e: &Error) -> &'static str {
    match e {
        Error::NotPaired(_) => "not_paired",
        Error::Revoked(_) => "revoked",
        Error::ModeTooLow(_) => "mode_too_low",
        Error::ModeChanged(_) => "mode_changed",
        Error::HostStopped(_) => "host_stopped",
        Error::Refused(_) => "refused",
        Error::Unreachable(_) => "unreachable",
        Error::Closed(_) => "closed",
        Error::Protocol(_) => "protocol",
        Error::Invalid(_) => "invalid",
        _ => "other",
    }
}

fn arg_json(a: Option<&String>) -> jonggrang_sdk::Result<Value> {
    match a {
        None => Ok(json!({})),
        Some(s) => serde_json::from_str(s).map_err(|e| Error::Invalid(format!("{s}: {e}"))),
    }
}

async fn run() -> jonggrang_sdk::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len() < 3 {
        eprintln!("usage: native <machine> <project> info|call|raw|stream|push …");
        std::process::exit(2);
    }
    let (machine, project, cmd, rest) = (&args[0], &args[1], args[2].as_str(), &args[3..]);
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?)
        .with_client_name("native-e2e")
        .with_mdns(false);
    let session = client.connect(&store.machine(machine)?).await?;
    let op = session.operator().await?.with_project(project.clone());
    let out = match cmd {
        "info" => {
            println!("transport={}", session.transport());
            match op.grant() {
                Some(g) => println!(
                    "grant mode={} session={} device={}",
                    g.mode,
                    g.session,
                    g.device.as_deref().unwrap_or("-")
                ),
                None => println!("grant none"),
            }
            println!("push={}", op.pushes_events());
            println!("tools={}", op.tools().await?.len());
            let info = op.call("host_info", json!({})).await?;
            println!("host_info {info}");
            Ok(())
        }
        "call" => {
            let tool = rest
                .first()
                .ok_or_else(|| Error::Invalid("call TOOL".into()))?;
            let text = op.call_text(tool, arg_json(rest.get(1))?).await?;
            println!("{text}");
            Ok(())
        }
        "raw" => {
            let m = rest
                .first()
                .ok_or_else(|| Error::Invalid("raw METHOD".into()))?;
            let v = op.request(m, arg_json(rest.get(1))?).await?;
            println!("{v}");
            Ok(())
        }
        "stream" => stream(&session, &op, rest).await,
        "push" => push(&op, rest).await,
        _ => Err(Error::Invalid(format!("unknown subcommand {cmd}"))),
    };
    op.close().await;
    session.close().await;
    out
}

async fn stream(
    session: &jonggrang_sdk::Session,
    op: &jonggrang_sdk::Operator,
    rest: &[String],
) -> jonggrang_sdk::Result<()> {
    let (Some(pane), Some(want)) = (rest.first(), rest.get(1)) else {
        return Err(Error::Invalid("stream PANE MATCH [TEXT]".into()));
    };
    let mut s = session
        .pane_stream_with(PaneOptions::new(pane.clone()).scrollback_lines(200))
        .await?;
    let (cols, rows) = match s.next().await {
        Some(Ok(PaneEvent::Snapshot(snap))) => {
            println!(
                "snapshot cols={} rows={} alt={} screen_lines={}",
                snap.cols,
                snap.rows,
                snap.alternate_screen,
                snap.screen.lines().count()
            );
            (snap.cols, snap.rows)
        }
        Some(Ok(other)) => return Err(Error::Protocol(format!("first event {other:?}"))),
        Some(Err(e)) => return Err(e),
        None => return Err(Error::Closed("no snapshot".into())),
    };
    println!("ready");
    if let Some(text) = rest.get(2) {
        op.pane_send(pane, text, true).await?;
        println!("sent");
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut buf: Vec<u8> = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, s.next()).await {
            Err(_) => {
                return Err(Error::Closed(format!(
                    "no output matching {want:?} in 30 s"
                )))
            }
            Ok(None) => return Err(Error::Closed("the pane stream ended".into())),
            Ok(Some(Err(e))) => return Err(e),
            Ok(Some(Ok(PaneEvent::Data(d)))) => {
                buf.extend_from_slice(&d);
                if String::from_utf8_lossy(&buf).contains(want.as_str()) {
                    break;
                }
            }
            Ok(Some(Ok(PaneEvent::Resize { cols, rows }))) => {
                println!("resize cols={cols} rows={rows}")
            }
            Ok(Some(Ok(ev))) => return Err(Error::Closed(format!("stream ended: {ev:?}"))),
        }
    }
    println!(
        "matched bytes={} ansi={}",
        buf.len(),
        if buf.contains(&0x1b) { "yes" } else { "no" }
    );
    drop(s);
    // A second viewer: the pane kept its size (watching never resizes it).
    let mut again = session.pane_stream(pane).await?;
    match again.next().await {
        Some(Ok(PaneEvent::Snapshot(snap))) if snap.cols == cols && snap.rows == rows => {
            println!("size unchanged cols={cols} rows={rows}")
        }
        Some(Ok(PaneEvent::Snapshot(snap))) => {
            println!("size changed {cols}x{rows} -> {}x{}", snap.cols, snap.rows)
        }
        other => return Err(Error::Protocol(format!("second snapshot: {other:?}"))),
    }
    Ok(())
}

async fn push(op: &jonggrang_sdk::Operator, rest: &[String]) -> jonggrang_sdk::Result<()> {
    let Some(kinds) = rest.first() else {
        return Err(Error::Invalid("push KINDS WANT…".into()));
    };
    let mut want: Vec<String> = Vec::new();
    let (mut cursor, mut secs) = (None, 60u64);
    let mut it = rest[1..].iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--cursor" => cursor = it.next().cloned(),
            "--secs" => secs = it.next().and_then(|s| s.parse().ok()).unwrap_or(secs),
            _ => want.push(a.clone()),
        }
    }
    let filter = EventFilter {
        kinds: kinds
            .split(',')
            .filter(|k| !k.is_empty())
            .map(String::from)
            .collect(),
        ..EventFilter::default()
    };
    let mut events = match cursor {
        Some(c) => op.events_from(filter, c),
        None => op.events(filter),
    };
    println!("subscribed push={}", events.is_push());
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut seen = vec![false; want.len()];
    while seen.iter().any(|s| !s) {
        let left = deadline.saturating_duration_since(Instant::now());
        match tokio::time::timeout(left, events.next()).await {
            Err(_) => {
                let missing: Vec<_> = want
                    .iter()
                    .zip(&seen)
                    .filter(|(_, s)| !**s)
                    .map(|(w, _)| w.as_str())
                    .collect();
                return Err(Error::Closed(format!("timed out waiting for {missing:?}")));
            }
            Ok(None) => return Err(Error::Closed("the event stream ended".into())),
            Ok(Some(Err(e))) => return Err(e),
            Ok(Some(Ok(ev))) => {
                let line = ev.to_string();
                println!("event {line}");
                for (w, s) in want.iter().zip(seen.iter_mut()) {
                    if line.contains(w.as_str()) {
                        *s = true;
                    }
                }
            }
        }
    }
    println!("all seen cursor={}", events.cursor().unwrap_or_default());
    Ok(())
}

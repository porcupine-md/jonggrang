//! A tiny test client for the lite transport (plain TCP or WebSocket on a
//! LAN or VPN, no iroh): pair, then call `team_status`.
//!
//! ```text
//! # on the host: jonggrang tunnel up --lite; jonggrang tunnel pair --lite
//! cargo run -p jonggrang-sdk --example lite -- pair <addr> <host-id> <code> [name]
//! cargo run -p jonggrang-sdk --example lite -- <machine> [project]
//! ```
//!
//! `<addr>` is what `tunnel pair --lite` printed: `HOST:PORT` for TCP or
//! `ws://HOST:PORT/jonggrang-lite/1` for WebSocket. Uses jonggrang's own
//! tunnel dir for the device key and the saved machine.

use jonggrang_sdk::{Client, FileStore, LiteAddr};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("lite: {e}");
        std::process::exit(1);
    }
}

async fn run() -> jonggrang_sdk::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?).with_client_name("sdk-lite");
    match args.first().map(String::as_str) {
        Some("pair") if args.len() >= 4 => {
            let addr: LiteAddr = args[1].parse()?;
            let name = args.get(4).map(String::as_str).unwrap_or("sdk lite");
            eprintln!("waiting for the host to approve {name:?} …");
            let m = client.pair_lite(&addr, &args[2], &args[3], name).await?;
            store.save_machine(&m)?;
            println!(
                "paired with {} as {} over lite (mode {})",
                m.id, m.name, m.mode
            );
        }
        Some(machine) => {
            let m = store.machine(machine)?;
            let session = client.connect(&m).await?;
            let mut op = session.operator().await?;
            if let Some(p) = args.get(1) {
                op = op.with_project(p);
            }
            println!("{:#}", op.team_status().await?);
            op.close().await;
        }
        None => {
            eprintln!("usage: lite pair <addr> <host-id> <code> [name] | lite <machine> [project]");
            std::process::exit(2);
        }
    }
    Ok(())
}

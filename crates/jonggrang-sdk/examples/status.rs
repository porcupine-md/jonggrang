//! Print the board of a remote team.
//!
//! ```text
//! cargo run -p jonggrang-sdk --example status -- <machine> [project]
//! cargo run -p jonggrang-sdk --example status -- pair <ticket> <code> [name]
//! ```
//!
//! Uses jonggrang's own tunnel dir (the device key and machines of
//! `jonggrang tunnel join`), so a machine the CLI paired works as is.

use jonggrang_sdk::{Client, FileStore, Ticket};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("status: {e}");
        std::process::exit(1);
    }
}

async fn run() -> jonggrang_sdk::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?).with_client_name("sdk-status");
    match args.first().map(String::as_str) {
        Some("pair") if args.len() >= 3 => {
            let ticket: Ticket = args[1].parse()?;
            let name = args.get(3).map(String::as_str).unwrap_or("sdk status");
            eprintln!("waiting for the host to approve {name:?} …");
            let m = client.pair(&ticket, &args[2], name).await?;
            store.save_machine(&m)?;
            println!("paired with {} as {} (mode {})", m.id, m.name, m.mode);
        }
        Some(machine) => {
            let m = store.machine(machine)?;
            let session = client.connect(&m).await?;
            let mut op = session.operator().await?;
            if let Some(p) = args.get(1) {
                op = op.with_project(p);
            }
            // The typed API (one method per operator tool): a BoardStatus.
            let board = op.api().team_status().await?;
            for t in &board.tasks {
                let status = t.status.as_deref().unwrap_or("?");
                let who = t.assignee.as_deref().unwrap_or("-");
                println!("{:<24} {:<9} {:<12} {}", t.id, status, who, t.title);
            }
            for a in &board.agents {
                let status = a.status.as_deref().unwrap_or("?");
                println!("agent {:<12} {}", a.name, status);
            }
            op.close().await;
            session.close().await;
        }
        None => {
            eprintln!("usage: status <machine> [project] | status pair <ticket> <code> [name]");
            for m in store.machines()? {
                eprintln!("  {}  {}  {}", m.name, m.mode, m.id);
            }
            std::process::exit(2);
        }
    }
    Ok(())
}

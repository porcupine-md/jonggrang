//! Stream a remote host's events (board and candi) until Ctrl-C.
//!
//! ```text
//! cargo run -p jonggrang-sdk --example watch -- <machine> [kind-prefix…]
//! ```

use jonggrang_sdk::{Client, EventFilter, FileStore};

#[tokio::main]
async fn main() {
    if let Err(e) = run().await {
        eprintln!("watch: {e}");
        std::process::exit(1);
    }
}

async fn run() -> jonggrang_sdk::Result<()> {
    let mut args = std::env::args().skip(1);
    let Some(machine) = args.next() else {
        eprintln!("usage: watch <machine> [kind-prefix…]   e.g. watch work task review");
        std::process::exit(2);
    };
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?).with_client_name("sdk-watch");
    let session = client.connect(&store.machine(&machine)?).await?;
    let op = session.operator().await?;
    let mut events = op.events(EventFilter {
        kinds: args.collect(),
        ..EventFilter::default()
    });
    loop {
        tokio::select! {
            ev = events.next() => match ev {
                Some(Ok(e)) => println!("{e}"),
                Some(Err(e)) => return Err(e),
                None => break,
            },
            _ = tokio::signal::ctrl_c() => break,
        }
    }
    drop(events);
    op.close().await;
    session.close().await;
    Ok(())
}

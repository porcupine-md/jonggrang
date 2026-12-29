//! A minimal terminal client: the host's candi UI in this terminal.
//!
//! ```text
//! cargo run -p jonggrang-sdk --example term -- <machine> [candi-session]
//! ```
//!
//! Raw mode on; keys go to the host, its screen comes back. Detach with
//! candi's own detach key, or end the attach there; the candi session keeps
//! running on the host. Needs a device in mode control or full.

use std::io::Write;

use jonggrang_sdk::{Client, FileStore, TermEvent, TermOptions};
use tokio::io::AsyncReadExt;

#[tokio::main]
async fn main() {
    let code = match run().await {
        Ok(code) => code,
        Err(e) => {
            let _ = crossterm::terminal::disable_raw_mode();
            eprintln!("term: {e}");
            1
        }
    };
    std::process::exit(code);
}

async fn run() -> jonggrang_sdk::Result<i32> {
    let mut args = std::env::args().skip(1);
    let Some(machine) = args.next() else {
        eprintln!("usage: term <machine> [candi-session]");
        return Ok(2);
    };
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?).with_client_name("sdk-term");
    let session = client.connect(&store.machine(&machine)?).await?;
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let mut opts = TermOptions::new(cols, rows);
    if let Some(s) = args.next() {
        opts = opts.session(s);
    }
    if let Ok(t) = std::env::var("TERM") {
        opts = opts.term(t);
    }
    let term = session.terminal_with(opts).await?;
    let (mut input, mut output) = term.split();

    crossterm::terminal::enable_raw_mode()?;
    // Keyboard → host, and the window size whenever it changes.
    let keys = tokio::spawn(async move {
        let mut stdin = tokio::io::stdin();
        let mut buf = vec![0u8; 4096];
        let mut size = crossterm::terminal::size().ok();
        let mut tick = tokio::time::interval(std::time::Duration::from_millis(250));
        loop {
            tokio::select! {
                n = stdin.read(&mut buf) => match n {
                    Ok(0) | Err(_) => break,
                    Ok(n) => if input.write(&buf[..n]).await.is_err() { break },
                },
                _ = tick.tick() => {
                    let now = crossterm::terminal::size().ok();
                    if now != size {
                        size = now;
                        if let Some((c, r)) = now {
                            if input.resize(c, r).await.is_err() { break }
                        }
                    }
                }
            }
        }
        input.detach().await;
    });
    // Host screen → stdout.
    let mut code = 0;
    let mut stdout = std::io::stdout();
    let result = loop {
        match output.read().await {
            Ok(Some(TermEvent::Output(d))) => {
                let _ = stdout.write_all(&d);
                let _ = stdout.flush();
            }
            Ok(Some(TermEvent::Exit(c))) => code = c,
            Ok(Some(_)) => {}
            Ok(None) => break Ok(()),
            Err(e) => break Err(e),
        }
    };
    keys.abort();
    let _ = crossterm::terminal::disable_raw_mode();
    session.close().await;
    result.map(|()| code)
}

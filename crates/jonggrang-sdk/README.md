# jonggrang-sdk

The Rust SDK for [jonggrang](https://github.com/porcupine-md/jonggrang)
clients. It pairs a device with a host's tunnel daemon
(`jonggrang tunnel up`) and drives the host's teams through the operator
API: projects, boards, tasks, reviews, candi panes, diffs, files and a live
event stream. It can also open the host's candi UI as a terminal. It
works over [iroh](https://iroh.computer): QUIC between ed25519 keys, with
hole punching and relay fallback, and no open port or sshd.

```rust
use jonggrang_sdk::{Client, FileStore};

#[tokio::main]
async fn main() -> jonggrang_sdk::Result<()> {
    // The device key and the hosts paired with `jonggrang tunnel join`.
    let store = FileStore::jonggrang_default()?;
    let client = Client::new(store.load_or_create_key()?);
    let session = client.connect(&store.machine("work")?).await?;

    let op = session.operator().await?;
    println!("{:#}", op.team_status().await?);
    Ok(())
}
```

- `Client::pair(ticket, code, name)`: pairs this device, using the ticket and
  one-time code that `jonggrang tunnel pair` prints on the host.
- `Session::operator()`: typed methods for the operator tools, plus
  `call(tool, json)` for any other tool and `events()` as an async stream
  (server push when the host offers it, else long-poll; yields a `reset`
  event when the host started over; `cursor()` and `events_from` resume).
- `Session::terminal(cols, rows)`: write input, read output, resize.
- Typed errors: not paired, revoked, mode too low, version mismatch and
  more.

Features: `tls-auto` and `desktop` (the defaults) choose ring on x86,
x86_64, Apple, Windows and Android, and a pure-Rust TLS provider on other
targets such as Linux on RISC-V and ARM. `tls-rustcrypto` with
`default-features = false` gives the pure-Rust iroh transport for ESP32
(ESP-IDF). No features at all leaves the lite transport only, with no
iroh. See "Platforms" in `docs/sdk.md`.

Android and iOS apps use `default-features = false, features = ["mobile"]`
(`tls-auto` and `mdns`, without `desktop`'s private-API Apple datapath and
port mapping). Keep one tokio runtime for the app's lifetime. Local network
discovery (mdns) is best effort: when it cannot start it logs and never
fails `connect`. It needs platform setup: on iOS the
`com.apple.developer.networking.multicast` entitlement,
`NSLocalNetworkUsageDescription` and `NSBonjourServices` = `_irohv1._udp`
in Info.plist; on Android `CHANGE_WIFI_MULTICAST_STATE` and a held
`WifiManager.MulticastLock`. See "Mobile: Android and iOS" in
`docs/sdk.md`.

Examples: `status` prints a remote board, `watch` streams events and `term`
is a minimal terminal client. Documentation: the repository's
`docs/sdk.md` (guide) and `docs/protocol.md` (the wire protocol).

License: MIT.

//! The chip-independent part of the ESP32 iroh firmware: pair once, then
//! connect, print `team_status` and stream `events_wait`. `main.rs` wires it
//! to Wi-Fi and NVS on the ESP32 (or to a directory on a PC); the host test
//! (`tests/host.rs`) runs this same code against the real host daemon.

pub mod dns;

use std::time::Duration;

use jonggrang_sdk::{Client, DeviceKey, EventFilter, Machine, Result, Ticket, Value};
use log::{info, warn};

/// Where the device keeps its identity and its pairing: NVS on the ESP32.
pub trait Store {
    /// The device key (32 bytes), if one was saved.
    fn key(&mut self) -> Option<[u8; 32]>;
    /// Saves the device key.
    fn set_key(&mut self, key: &[u8; 32]) -> std::io::Result<()>;
    /// The paired host ([`Machine`] as JSON), if any.
    fn machine(&mut self) -> Option<String>;
    /// Saves the paired host.
    fn set_machine(&mut self, json: &str) -> std::io::Result<()>;
}

/// What the firmware was built with (`JG_*` build-time variables on the
/// ESP32, environment variables on a PC).
#[derive(Debug, Clone, Default)]
pub struct Config {
    /// The host's ticket (`jonggrang tunnel pair` prints it): needed once.
    pub ticket: Option<String>,
    /// The one-time pairing code printed next to it: needed once.
    pub code: Option<String>,
    /// The name the host shows for this device.
    pub device_name: String,
    /// Only events of these kinds or prefixes (empty: all).
    pub kinds: Vec<String>,
    /// Only events of this project.
    pub project: Option<String>,
}

/// What the firmware prints (to serial on the ESP32).
#[derive(Debug, Clone, PartialEq)]
pub enum Output {
    /// Paired with this host.
    Paired(Machine),
    /// Connected to this host.
    Connected(String),
    /// The board (`team_status`).
    Board(Value),
    /// One event (`events_wait`).
    Event(Value),
}

/// The device key from the store, or a new one (saved).
pub fn device_key(store: &mut dyn Store) -> std::io::Result<DeviceKey> {
    if let Some(bytes) = store.key() {
        return Ok(DeviceKey::from_bytes(bytes));
    }
    let key = DeviceKey::generate();
    store.set_key(&key.to_bytes())?;
    info!("new device key: {}", key.device_id());
    Ok(key)
}

/// The paired host from the store, or pairs with `cfg.ticket` and
/// `cfg.code` (waits for approval on the host) and saves it.
pub async fn paired(
    client: &Client,
    store: &mut dyn Store,
    cfg: &Config,
    out: &mut dyn FnMut(Output),
) -> Result<Machine> {
    if let Some(json) = store.machine() {
        match serde_json::from_str::<Machine>(&json) {
            Ok(m) => return Ok(m),
            Err(e) => warn!("stored pairing unreadable ({e}): pairing again"),
        }
    }
    let (Some(ticket), Some(code)) = (cfg.ticket.as_deref(), cfg.code.as_deref()) else {
        return Err(jonggrang_sdk::Error::Invalid(
            "not paired: build with JG_TICKET and JG_PAIR_CODE from `jonggrang tunnel pair`".into(),
        ));
    };
    let ticket: Ticket = Ticket::decode(ticket.trim())?;
    info!(
        "pairing with {} as {:?}: approve it on the host",
        ticket.host_id(),
        cfg.device_name
    );
    let m = client.pair(&ticket, code, &cfg.device_name).await?;
    let json =
        serde_json::to_string(&m).map_err(|e| jonggrang_sdk::Error::Invalid(e.to_string()))?;
    store.set_machine(&json)?;
    out(Output::Paired(m.clone()));
    Ok(m)
}

/// One session: connect, print the board, then every event until the host
/// goes away (an error) or `max_events` events were printed (`Ok`).
pub async fn session(
    client: &Client,
    machine: &Machine,
    cfg: &Config,
    max_events: Option<usize>,
    out: &mut dyn FnMut(Output),
) -> Result<()> {
    let session = client.connect(machine).await?;
    out(Output::Connected(machine.id.clone()));
    let op = session.operator().await?;
    out(Output::Board(op.team_status().await?));
    let mut events = op.events(EventFilter {
        kinds: cfg.kinds.clone(),
        project: cfg.project.clone(),
        ..EventFilter::default()
    });
    let mut n = 0;
    let r = loop {
        if max_events.is_some_and(|max| n >= max) {
            break Ok(());
        }
        match events.next().await {
            Some(Ok(e)) => {
                n += 1;
                out(Output::Event(e));
            }
            Some(Err(e)) => break Err(e),
            None => break Ok(()),
        }
    };
    drop(events);
    op.close().await;
    session.close().await;
    r
}

/// The firmware's main loop: pair once, then keep a session open,
/// reconnecting with a growing pause (2 s up to 60 s) when it drops.
pub async fn run(
    client: &Client,
    store: &mut dyn Store,
    cfg: &Config,
    out: &mut dyn FnMut(Output),
) {
    let mut pause = Duration::from_secs(2);
    let machine = loop {
        match paired(client, store, cfg, out).await {
            Ok(m) => break m,
            Err(e) => {
                warn!("pairing failed: {e}; retrying in {}s", pause.as_secs());
                tokio::time::sleep(pause).await;
                pause = (pause * 2).min(Duration::from_secs(60));
            }
        }
    };
    pause = Duration::from_secs(2);
    loop {
        match session(client, &machine, cfg, None, out).await {
            Ok(()) => pause = Duration::from_secs(2),
            Err(e) => warn!("session ended: {e}; reconnecting in {}s", pause.as_secs()),
        }
        tokio::time::sleep(pause).await;
        pause = (pause * 2).min(Duration::from_secs(60));
    }
}

/// Prints one [`Output`] as a line (the serial console format).
pub fn print(o: Output) {
    match o {
        Output::Paired(m) => println!("jonggrang: paired with {} ({}) as {}", m.name, m.id, m.mode),
        Output::Connected(id) => println!("jonggrang: connected to {id}"),
        Output::Board(v) => println!("jonggrang: board {v}"),
        Output::Event(e) => println!("jonggrang: event {e}"),
    }
}

/// A [`Store`] in a directory (`device.key`, `machine.json`): the PC stand-in
/// for NVS.
#[derive(Debug, Clone)]
pub struct DirStore(pub std::path::PathBuf);

impl Store for DirStore {
    fn key(&mut self) -> Option<[u8; 32]> {
        let text = std::fs::read_to_string(self.0.join("device.key")).ok()?;
        let bytes: Vec<u8> = (0..text.trim().len())
            .step_by(2)
            .map(|i| u8::from_str_radix(text.trim().get(i..i + 2)?, 16).ok())
            .collect::<Option<_>>()?;
        bytes.try_into().ok()
    }

    fn set_key(&mut self, key: &[u8; 32]) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.0)?;
        let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
        std::fs::write(self.0.join("device.key"), hex)
    }

    fn machine(&mut self) -> Option<String> {
        std::fs::read_to_string(self.0.join("machine.json")).ok()
    }

    fn set_machine(&mut self, json: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.0)?;
        std::fs::write(self.0.join("machine.json"), json)
    }
}

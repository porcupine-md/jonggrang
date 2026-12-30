# ESP32 firmware over iroh

A jonggrang client on an ESP32, in Rust, over iroh: the same transport as
the desktop SDK, through the host's relay, so neither side opens a port.
It pairs once with a ticket and a one-time code, keeps its device key and
the pairing in NVS, then connects to the host, prints `team_status` and
streams `events_wait` to the serial console. It reconnects on its own
(2 s up to 60 s between tries).

It is built on [`jonggrang-sdk`](../../crates/jonggrang-sdk) with
`default-features = false, features = ["tls-rustcrypto"]` (pure-Rust TLS, no
ring, no C cross compiler) and on n0's
[iroh-esp32-examples](https://github.com/n0-computer/iroh-esp32-examples)
(ESP-IDF settings, the getaddrinfo DNS resolver).

**Status**: builds for the ESP32-C6 (RISC-V, `riscv32imac-esp-espidf`) and
the ESP32-S3 (Xtensa, `xtensa-esp32s3-espidf`). Built, not run on hardware:
no board was attached when it was made. The host test below runs the same
code path on a PC.

The ESP32-C3 is not supported: it is RV32IMC without atomics, which iroh
and tokio need. Use the [C SDK](../c) over lite on it.

iroh or lite? Pick this one (iroh) for an ESP32 with enough RAM that must
reach the host from anywhere: it goes through relays and needs no open
port. Pick the [C SDK](../c) (lite transport) for small chips, Arduino, or
when the device and the host share a LAN or VPN: ~2 KB of RAM instead of a
few hundred KB, and much faster to build. See
[docs/sdk.md](../../docs/sdk.md#platforms).

## What it needs

- A board: ESP32-C6 first (4 MB flash or more). ESP32-S3: see
  [Xtensa](#esp32-s3-xtensa).
- Toolchain: [espup](https://github.com/esp-rs/espup)'s `esp` toolchain
  (one compiler for RISC-V and Xtensa), `ldproxy` and `espflash`:

  ```bash
  cargo install espup ldproxy espflash --locked
  espup install --targets esp32c6,esp32s3
  ```

  `rust-toolchain.toml` selects `esp`. ESP-IDF (v5.3.3) is downloaded by the
  first build into `~/.espressif` (`ESP_IDF_TOOLS_INSTALL_DIR=global` in
  `.cargo/config.toml`), about 2 GB, shared with other ESP-IDF projects.
  Nothing lands in this repository besides `target/`.

## Pair, build, flash

On the host, start the tunnel and make a pairing offer:

```bash
jonggrang tunnel up            # once, keeps running
jonggrang tunnel pair          # prints a ticket and a code (ABCD-EFGH)
```

Build with your Wi-Fi and the ticket and code. They are read at build time
from the environment and embedded in the firmware, never committed:

```bash
cd sdk/esp32-iroh
WIFI_CONFIG='MySSID:password' \
JG_TICKET='jgt…' JG_PAIR_CODE='ABCD-EFGH' JG_DEVICE_NAME='desk esp32' \
cargo run --release            # builds, flashes and opens the serial monitor
```

`cargo run` uses `espflash flash --monitor` as the runner (USB, the C6's
built-in USB Serial/JTAG). Approve the device on the host when it asks. The
serial console then shows:

```text
jonggrang: paired with 3f2a… (3f2a…) as read-only
jonggrang: connected to 3f2a…
jonggrang: board {"agents":[…],"tasks":[…]}
jonggrang: event {"kind":"task.done",…}
```

The pairing lives in NVS (namespace `jonggrang`), so later builds need no
ticket or code; erase the flash (`espflash erase-flash`) to pair again.

| Build variable | What |
|---|---|
| `WIFI_CONFIG` | `SSID:PASSWORD` (required to run; empty password: open network) |
| `JG_TICKET`, `JG_PAIR_CODE` | the ticket and one-time code from `jonggrang tunnel pair` (first boot only) |
| `JG_DEVICE_NAME` | the name the host shows (default `esp32-iroh`) |
| `JG_EVENT_KINDS` | comma-separated event kinds or prefixes, e.g. `task,review` (default: all) |
| `JG_PROJECT` | only events of this project |

Without `WIFI_CONFIG` the firmware still builds (the gate does that) but
stops at boot.

## Flash and versions

The image is ~4.0 MB: 97.5% of the 3.9 MB factory app in `partitions.csv`
on the C6, 98% on the S3 (iroh pulls in its HTTP stack for the relay,
rustls and the RustCrypto suites). iroh's `tracing` is compiled out for the
chip to get there (`max_level_off` in `Cargo.toml`). There is no room for
OTA on a 4 MB flash; on an 8 MB board, grow the factory partition (and
`CONFIG_ESPTOOLPY_FLASHSIZE`) after checking `espflash board-info`.

Local network discovery (mDNS, finding the host on the LAN by its
endpoint id: [docs/sdk.md](../../docs/sdk.md#local-network-discovery-mdns))
is off here. `cargo build --release --features mdns` builds for the C6, but
the image grows by ~300 KB (4.03 MB to 4.33 MB) and no longer fits the
factory app: use it only on an 8 MB board with a bigger partition. It has
not run on hardware yet.

Pinned on purpose:

- **ESP-IDF v5.3.3 with esp-idf-svc 0.51**, as n0's examples use.
  ESP-IDF v5.5 (esp-idf-svc 0.54) fails in esp-idf-sys's libc checks:
  its newer newlib declares `flock`, which the libc crate does not have
  for espidf.
- **espup's `esp` toolchain** rather than stock nightly: nightly
  2026-12-28's std no longer builds for espidf (`st_mtime` errors).

## Memory

The ESP32-C6 has ~512 KB of SRAM and no PSRAM. `sdkconfig.defaults` carries
n0's memory cuts (Wi-Fi and lwIP buffers, no IPv6, no mbedTLS TLS) and a
64 KB main task stack: tokio's current-thread runtime runs QUIC, TLS, the
relay client and the operator calls on it. n0's own C6 example drops the
relay to fit; this one keeps it (it is what makes "no open port" work), so
the heap is tight. If it runs out on your board, use one with PSRAM (an
ESP32-S3 with PSRAM), or LAN-only: pair against a host whose ticket has its
direct addresses and run the host without a relay.

## Host test

The firmware's logic is chip-independent (`src/lib.rs`: pair once, connect,
board, events; `src/dns.rs`: the getaddrinfo resolver). `tests/host.rs` runs
it on the PC, with the same jonggrang-sdk features, against the real host
daemon that `jonggrang tunnel up` runs, in-process in a temp dir (never your
tunnel keys or session), relays off, with a stand-in operator server
(python3):

```bash
cd sdk/esp32-iroh
cargo +stable test --target x86_64-unknown-linux-gnu   # your host's triple
```

The same binary also runs on a PC as a client (a directory stands in for
NVS, default `./esp32-iroh-store`, or `JG_ESP32_STORE`):

```bash
JG_TICKET='jgt…' JG_PAIR_CODE='ABCD-EFGH' cargo +stable run --target x86_64-unknown-linux-gnu
```

## ESP32-S3 (Xtensa)

Same code, the Xtensa target and the `esp` toolchain:

```bash
. ~/export-esp.sh          # espup's environment: esp-clang for bindgen
MCU=esp32s3 WIFI_CONFIG='MySSID:password' cargo build --release --target xtensa-esp32s3-espidf
```

The S3 has PSRAM on most modules, which gives the relay path room; this
example does not turn PSRAM on (`CONFIG_SPIRAM=y` in `sdkconfig.defaults`
for your module).

## Files

| File | What |
|---|---|
| `src/main.rs` | ESP32: Wi-Fi, SNTP (TLS needs the clock), NVS store, the tokio runtime; on a PC: the same loop from environment variables |
| `src/lib.rs` | pairing, the session (board, events), the reconnect loop, the `Store` trait |
| `src/dns.rs` | DNS over the platform's `getaddrinfo` (ESP-IDF has no `/etc/resolv.conf`) |
| `tests/host.rs` | the host test |
| `.cargo/config.toml` | target, `build-std`, `MCU`, ESP-IDF version and install dir |
| `sdkconfig.defaults` | ESP-IDF settings (flash size, stacks, buffers) |
| `partitions.csv` | NVS plus one 3.9 MB app (the cargo runner passes it to espflash) |

# candi

candi is the agent runtime of **Jonggrang v2**: a terminal workspace manager
where coding agents (Claude Code, Pi, Codex, opencode, ...) each run natively in
their own pane, inside a persistent background server that keeps working when
you detach. Jonggrang drives it through candi's JSON socket API and CLI.

## Relation to herdr and Jonggrang

candi is a fork of [herdr](https://github.com/herdrdev/herdr) (Apache-2.0),
rebranded so that it can be installed and run next to herdr on the same machine.
The JSON API wire format (method names, params, events) is unchanged from herdr
0.9.5, so herdr API clients work against candi once they point at candi's
socket. See [`NOTICE`](./NOTICE) for attribution and the list of modifications.

Within Jonggrang v2 (`../ARCHITECTURE.md`), `crates/jg-runtime` is the typed
client for candi's socket.

## Build

Requirements: the Rust toolchain pinned in `rust-toolchain.toml` (rustup fetches
it) and **zig 0.16.0** on `PATH` (used to build the vendored libghostty-vt).

```bash
cargo build --release              # -> target/release/candi
cargo test                         # full suite
install -m 0755 target/release/candi ~/.local/bin/candi
```

## Run

```bash
candi                              # attach to (or start) the default session
candi --session work               # named session
candi --session work server        # start a headless server for that session
candi --session work workspace list
candi --session work server stop
```

## Coexistence with herdr

candi shares nothing with an installed herdr:

| | herdr | candi |
|---|---|---|
| binary | `herdr` | `candi` |
| config / sessions | `~/.config/herdr/` | `~/.config/candi/` (`$XDG_CONFIG_HOME/candi`) |
| state | `$XDG_STATE_HOME/herdr` | `$XDG_STATE_HOME/candi` |
| sockets | `herdr.sock`, `herdr-client.sock` | `candi.sock`, `candi-client.sock` |
| log | `herdr-server.log` | `candi-server.log` |
| env | `HERDR_*` | `CANDI_*` |
| pane `TERM_PROGRAM` | `herdr` | `candi` |
| agent hooks | `herdr-agent-state.*` | `candi-agent-state.*` |
| plugin manifest | `herdr-plugin.toml` | `candi-plugin.toml` |

- candi never reads `HERDR_*`; it removes any inherited `HERDR_*` variables at
  startup and from pane environments, so running candi from inside a herdr pane
  cannot make it (or herdr's hooks in candi panes) talk to herdr.
- Update checks, self-update (`candi update`), release-note/announcement
  fetching, remote agent-detection manifest updates and release-binary
  downloads for SSH remotes are disabled: candi makes no network calls to
  herdr infrastructure. Remote hosts need `CANDI_REMOTE_BINARY=<local build>` or
  a manual install.

## License

Apache License 2.0, see [`LICENSE`](./LICENSE) and [`NOTICE`](./NOTICE).

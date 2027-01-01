# jonggrang documentation

The [README](../README.md) says what jonggrang is and has the Quickstart.
These pages hold the details, grouped by what you want to do.

## Get started

Install jonggrang, set it up and run your first team.

| Page | What it covers |
|---|---|
| [Installing](install.md) | the installer and its options, macOS, from source, harness CLIs, coming from the npm version |
| [Onboarding](onboarding.md) | `jonggrang onboard`, alias `setup`: the setup wizard. `--check` reports the machine |
| [Getting started](guide.md) | the first `up`, where harness config lives, tasks and plans, task statuses, starting and watching a team |
| [Updating](update.md) | `jonggrang update`: self-update from GitHub releases |

## Teams and tasks

Configure a team, move around candi, and work with the board, files and memory.

| Page | What it covers |
|---|---|
| [Teams](teams.md) | `jonggrang.yaml`, tabs and placement, compact mode, agents and profiles, autoscale, watchdog, automations, harnesses, the global team config |
| [Project config keys](config.md) | the `jonggrang.yaml` keys outside the team layout: `peer_tasks`, `peers.outbox_expiry`, and links to the keys on other pages |
| [Sessions](sessions.md) | the shared `default` session, one space per project. Switching: Sessions… (`ctrl+b S`), the attach picker, `-s/--session`. `jonggrang down`. Stopped and remote sessions. Recent projects (`jonggrang projects`) |
| [Branches](branches.md) | `jonggrang branch`: a second team on its own branch worktree |
| [Useful commands](commands.md) | the command overview, `--root`, `jonggrang report` |
| [Keybindings](keybindings.md) | candi terminal keys, the pane menu, board keys, viewer tabs, diff keys, sending text to the lead |
| [Files and git](files-and-git.md) | the read-only viewer, the `changes` and `issues` tabs, the diff viewer and diff review, the git UI, the embedded candi CLI |
| [Project memory](memory.md) | memory nodes, kinds, commands |
| [Agents: prompt queue](agents.md) | prompts for busy agents wait in a queue: delivery when idle, answers, send-now, cancel, the `agent.prompt` event |

## Safety

What keeps agents apart and away from your secrets.

| Page | What it covers |
|---|---|
| [How agents are guarded](guards.md) | hooks, leases, gates, waits, review lanes, secrets, the link bus |
| [Security](security.md) | what agents cannot reach (secrets, other tasks' files, other agents' rights), the red-team results, the limits |

## Integrations

Forges, issues, CI and notifications.

| Page | What it covers |
|---|---|
| [Forges](forges.md) | GitHub (gh) or GitLab (glab): detection from the remote, `forge:`, `task import --gitlab` and `--issues`, GitLab query syntax |
| [GitHub issues](github.md) | `task import --github`: issues as tasks, a comment on the issue when the task is done, `close_issues` |
| [Issues](issues.md) | the `issues` tab and `jonggrang issues`: list open issues, pickup (a branch team whose lead plans the issue), open the pull request |
| [Repository bot](bot.md) | `jonggrang bot`: a bot on its own forge account; the `bot:` config, the account and token setup, `bot login`, `bot run`, `bot status`, who may command it |
| [CI reactions](ci.md) | watch the CI runs of pushed commits with gh or glab, turn a failed run into a fix task, `jonggrang ci status`, `jonggrang ci watch` |
| [Notifications](notifications.md) | events, channels (candi toast, notify-send, osascript, terminal escape), the `notify:` config, `notify test`, the opt-in push webhook (`operator.webhook`) |

## Remote access

Reach a team on another machine, from a laptop or a phone.

| Page | What it covers |
|---|---|
| [Remote teams](remote.md) | attach to a team on another machine over SSH or the tunnel, saved machines |
| [Tunnel](tunnel.md) | `jonggrang tunnel`: remote access over iroh without sshd; quick start, `up`/`pair`/`join`/`revoke`/`mode`, the security model, ssh through the tunnel, relays (self-hosted), user service, port forwarding, file copy, lite devices, browser and embedded clients, troubleshooting |
| [Using jonggrang from a phone](phone.md) | SSH from a phone, `jonggrang attach`, `jonggrang compact on`, the keys that matter, what fits at phone sizes; phone apps on the SDKs (QR pairing) |
| [Peers](peers.md) | `jonggrang peer`, two-way links between jonggrang servers over iroh (mDNS, direct, relay) or lite (LAN/VPN); agent messages `name@peer` with store and forward, delegated tasks with `task_wait` and results, the combined board; security and threat model |
| [Local MCP servers](local-mcp.md) | `jonggrang machine mcp`: MCP servers kept on your machine for your remote teams' agents; add, list, import from Claude Code, test |

## Build on jonggrang

Drive jonggrang from your own agents, clients and devices.

| Page | What it covers |
|---|---|
| [Operator MCP](operator-mcp.md) | `jonggrang mcp --operator`: an outside agent (any MCP client) drives projects, sessions and team boards as the user; quick start, Hermes Agent and OpenClaw setup (local and over ssh), modes, confirm, log, security |
| [Agent control](agent-control.md) | every command and candi API method an agent can read and drive: `--json` coverage, team MCP and operator MCP tools, the JSON error shape, known limits |
| [Client protocol](protocol.md) | client protocol 1 for your own jonggrang clients (SDK): connect with a ticket, pairing, the operator stream (operator MCP JSON-RPC over the tunnel) and the term stream (candi UI in a pty), errors, versioning |
| [Agent transcripts](transcript.md) | an agent's harness session log (Claude Code, Codex, Pi) as structured, redacted events: which file is read, event kinds, caps, the cursor, watching for growth |
| [API reference](api.md) | every operator tool (parameters, result, modes, confirm, a JSON-RPC example) and the protocol constants, generated from the server; the spec JSON `docs/api/jonggrang-api.json` for SDK code generators |
| [Build a client](build-a-client.md) | write a jonggrang SDK in any language: architecture, iroh and lite transports, pairing, the operator JSON-RPC loop, `events_wait`, the term stream, errors and retries, key storage, a conformance checklist and test hosts |
| [SDKs](sdk.md) | the SDK family and which to pick: Rust `jonggrang-sdk` (iroh and lite; pair, typed methods, events, the terminal), C for ESP32 and POSIX, TypeScript, Python, the ESP32 firmware over iroh, the `no_std` core; versioning and tests |

## Customise

Colours and images in candi.

| Page | What it covers |
|---|---|
| [Themes](themes.md) | the candi theme (`[theme]` in candi's config.toml), the shared palette for jonggrang's screens, `JONGGRANG_THEME` |
| [Images in panes](images.md) | pane images (kitty graphics) in candi: per-client terminal detection, `terminal.kitty_graphics` (`auto`/`true`/`false`), `CANDI_IMAGE_PROTOCOL`, Pi, `jonggrang doctor` |

## Developing jonggrang

For contributors to jonggrang itself.

| Page | What it covers |
|---|---|
| [Architecture](architecture.md) | the ledger, hooks, link bus, MCP server and candi runtime |
| [End-to-end tests](e2e.md) | `jonggrang e2e run`, the sandbox, the fake harness, scenario files |
| [README demo](guide.md#regenerating-the-readme-demo) | `scripts/demo/record.sh` records the Quickstart GIF. `scripts/demo/publish-blobs.sh` uploads images to porcupine-md/blobs |
| [Releasing](release.md) | cutting a release, the asset contract, runners and toolchain |
| [Validation](validation.md) | an independent validation report of the 2026-12-22 build, kept as a record |
| [Threat model](threat-model.md) | the threat model the security review lane checks against: assets, trust boundaries, invariants and where each is enforced |

## Design notes

Why features work the way they do: goals, wire formats and decisions. Background for contributors; for how to use a feature, read its page above.

| Page | What it covers |
|---|---|
| [Design notes](design/README.md) | what the design notes are and the index of them |
| [Peers design](design/peers.md) | goals, reused tunnel pieces, the `jonggrang/peer/1` wire protocol, pairing, decisions behind [Peers](peers.md) |
| [Tunnel design](design/tunnel.md) | iroh stream kinds and ALPNs, the ssh-compatible shim, pairing and auth, decisions behind [Tunnel](tunnel.md) |

Agents working on this repository: read [AGENTS.md](../AGENTS.md) first.

# jonggrang

jonggrang runs a team of coding agents in one git checkout. A lead plans
the work as tasks. Workers claim tasks and edit only the files their task
leases. There are no worktrees and no per-agent branches.

- **Harness orchestration**: Claude Code, Pi, Codex and opencode work as
  one team. Any harness can be the lead, a worker or a reviewer.
  [Harnesses](docs/teams.md#harnesses).
- **Zero trust security**: every agent is untrusted by default. Hooks
  check each tool call against rules for secrets, leases and identity.
  [Security](docs/security.md) says what is covered and what is not.
- **Build your agent team in minutes**: one binary, `jonggrang onboard`,
  `jonggrang up`. The lead plans the work and sizes the team.
  [Getting started](docs/guide.md).

It is one binary. The terminal workspace, candi, is built in. candi is a
fork of herdr. Source: [github.com/porcupine-md/jonggrang](https://github.com/porcupine-md/jonggrang).

![Quickstart: install, onboard, then jonggrang up with its wizard (Team, Session with the shared default session preselected, Summary), attach, and a worker claiming a task until the board says all done](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/quickstart/quickstart.gif)

A real session: Claude Code, a lead and one worker, one small task.

## Quickstart

Install on Linux or macOS, no sudo:

```bash
curl -fsSL https://jonggrang.dev/install.sh | sh
```

Or install with Homebrew on macOS or Linux:

```bash
brew install porcupine-md/tap/jonggrang
```

Then set up the machine, start a team in your project and open the workspace:

```bash
jonggrang onboard               # once per machine; the installer offers to run it
cd my-project && jonggrang up   # first run opens a short wizard
jonggrang attach                # the board, the lead and the workers
```

Inside candi, `ctrl+b N` opens a project picker that starts the picked project's team for you; its **Clone from git…** clones a repository first ([Sessions](docs/sessions.md#clone-from-git)).
`jonggrang projects clone owner/repo` clones a repository into `~/workspaces` to start from ([Sessions](docs/sessions.md#clone-a-repository)).

Install options, macOS notes and building from source: [Installing](docs/install.md).
The full tour: [Getting started](docs/guide.md).

## How it works

```
              you ──▶ lead ──▶ task board (.jonggrang/state.db)
                                   │ claim: task + leased paths
               ┌───────────────────┼───────────────────┐
           worker-1            worker-2            reviewer
        edits only its      edits only its      approves tasks
        leased files        leased files        waiting in approval
               └──── hooks block other leases; link bus for messages ────┘
                                   │ task done: run the gate (accept)
                          pass ──▶ commit the task's files ──▶ done
                          fail ──▶ review (leases released)
```

- The lead plans the work as tasks. Each task has a goal, leased paths and
  a gate command.
- A worker claims a task and edits only its leased paths.
- When the worker is done, jonggrang runs the gate.
- A passing gate commits the task's files. A failing one sends the task to
  review.

## What you get

| Feature | What it does |
|---|---|
| Shared `default` session | every team opens as a space in one candi session, one space per project. `-s/--session NAME` picks another. [Sessions](docs/sessions.md) |
| `jonggrang down` | stops this project's team. Other teams keep running. [Stop one team](docs/sessions.md#stop-one-team-down) |
| Diff viewer | GitHub-style diffs: split or unified, file list, hunk jumps. [Diffs](docs/files-and-git.md#diffs) |
| `changes` tab | recent task commits with their diffs. [Changes](docs/files-and-git.md#changes) |
| Diff review | select lines in a diff, comment, send the comments to the lead. [Review a diff](docs/files-and-git.md#review-a-diff) |
| Quote to the lead | select text in any pane, right-click **Send to lead…**. [Point the lead at any text](docs/guide.md#point-the-lead-at-any-text) |
| Guards | hooks check every tool call: leases, secrets, identity. [Security](docs/security.md) |
| Remote teams | `jonggrang attach --remote` to a team on another machine, over SSH or `jonggrang tunnel` (iroh: no sshd, no open port; pair a device, then attach, ssh and local MCP go through it). [Remote teams](docs/remote.md), [Tunnel](docs/tunnel.md) |

## Add work

The lead adds tasks itself. You can add them too, one at a time or a whole
plan:

```bash
jonggrang task add \
  --title "Todo store" \
  --goal "Store class in todo/store.py plus tests" \
  --paths "todo/**,tests/test_store.py" \
  --accept "python3 -m unittest tests.test_store -v"

jonggrang task import examples/todo-demo/plan.yaml
jonggrang task list
```

Something looks wrong? Run `jonggrang doctor`. Disk filling up with build
output? `jonggrang clean --dry-run`, then `jonggrang clean`
([commands](docs/commands.md#clean)); the board also prunes build units
unused for 2h by itself once the disk is 85% full ([guards](docs/guards.md#disk)).

## Harnesses

| Harness | Status |
|---|---|
| Claude Code | used daily |
| Pi | used daily |
| Codex | built from its docs and tested on recorded payloads, not yet run with the real CLI |
| opencode | built from its docs and tested on recorded payloads, not yet run with the real CLI |
| Antigravity CLI (`agy`) | built from its docs; its hooks and MCP servers go into the project's `.agents/` at launch; not yet run with the real CLI |

Details: [Harnesses](docs/teams.md#harnesses).

## Documentation

All pages live in [docs/](docs/README.md), in the same groups as below.

### Get started

| Page | What it covers |
|---|---|
| [Installing](docs/install.md) | installer options, macOS, from source, the npm version |
| [Onboarding](docs/onboarding.md) | `jonggrang onboard`, the setup wizard |
| [Getting started](docs/guide.md) | first `up`, tasks and plans, starting and watching a team |
| [Updating](docs/update.md) | `jonggrang update` |

### Teams and tasks

| Page | What it covers |
|---|---|
| [Teams](docs/teams.md) | `jonggrang.yaml`, placement, autoscale, watchdog, harnesses, `team apply`, restarting agents |
| [Project config keys](docs/config.md) | `jonggrang.yaml` keys outside the team layout, e.g. `peers.outbox_expiry` |
| [Sessions](docs/sessions.md) | every team in the shared `default` session, one space per project; switching, the attach picker, `--session`, `down`, `jonggrang projects` (recent projects) |
| [Branches](docs/branches.md) | a second team on its own branch worktree |
| [Useful commands](docs/commands.md) | every command, `--root`, session reports, tokens and cost |
| [Keybindings](docs/keybindings.md) | terminal, pane menu, board, viewer and diff keys; rebinding them; sending text to the lead |
| [Files and git](docs/files-and-git.md) | the file viewer, the `changes` and `issues` tabs, the diff viewer and diff review, the git UI |
| [Project memory](docs/memory.md) | what agents learn, committed with the code |
| [Agents: prompt queue](docs/agents.md) | prompts to a busy agent wait until it is idle; send-now and cancel |

### Safety

| Page | What it covers |
|---|---|
| [How agents are guarded](docs/guards.md) | hooks, leases, gates, review lanes, secrets, messages |
| [Security](docs/security.md) | what agents cannot do, what was tested, what is not protected |

### Integrations

| Page | What it covers |
|---|---|
| [Forges](docs/forges.md) | GitHub through gh or GitLab through glab, picked from the git remote |
| [GitHub issues](docs/github.md) | import issues as tasks, comment on the issue when its task is done |
| [Issues](docs/issues.md) | the `issues` tab: open issues, pick one up for a branch team, open the pull request |
| [Repository bot](docs/bot.md) | a bot on its own forge account: assign it an issue or mention it on a pull request |
| [CI reactions](docs/ci.md) | a failed CI run on a pushed commit becomes a fix task |
| [Notifications](docs/notifications.md) | toast and OS notification when a gate fails, a task is rejected, the lead waits or all tasks are done; an opt-in signed webhook for needs-you events |

### Remote access

| Page | What it covers |
|---|---|
| [Remote teams](docs/remote.md) | attach to a team on another machine over SSH or the tunnel (iroh, no sshd) |
| [Tunnel](docs/tunnel.md) | `jonggrang tunnel`: remote access without sshd; up, pair and join, modes, revoke, ssh through it, port forwarding (`tunnel forward`), file copy (`tunnel cp`), relays, user service, troubleshooting |
| [From a phone](docs/phone.md) | SSH in from a phone, attach, compact mode, the keys that matter |
| [Peers](docs/peers.md) | two-way links between jonggrang servers: `peer invite\|add`, agent messages (`name@peer`), delegated tasks (`task_add {board: "@peer"}`, `peer accept`) and the combined board (`status --peers`) across servers |
| [Local MCP servers](docs/local-mcp.md) | MCP servers kept on your machine for your remote teams' agents |

### Build on jonggrang

| Page | What it covers |
|---|---|
| [Operator MCP](docs/operator-mcp.md) | `jonggrang mcp --operator`: let an outside agent (Hermes Agent, OpenClaw, any MCP client) drive your projects and teams as you would |
| [Agent control](docs/agent-control.md) | `--json` on every command, JSON errors, what agents and MCP tools can drive |
| [Client protocol](docs/protocol.md) | write your own jonggrang client: the operator API and the candi terminal over the tunnel |
| [API reference](docs/api.md) | every operator tool and protocol constant, generated from the server, with the spec JSON for SDK generators |
| [Build a client](docs/build-a-client.md) | write a jonggrang SDK in any language, with a conformance checklist |
| [SDKs](docs/sdk.md) | write your own client: Rust (`jonggrang-sdk`, iroh and lite), C for ESP32 and POSIX, TypeScript (browser, Node, Bun, Deno), Python (asyncio and sync) and an ESP32 firmware over iroh |

### Customise

| Page | What it covers |
|---|---|
| [Themes](docs/themes.md) | one colour theme for candi and jonggrang's screens, picked in candi's config |
| [Images in panes](docs/images.md) | images from Pi and other TUIs in candi panes, per terminal |

### Developing jonggrang

[Architecture](docs/architecture.md), [End-to-end tests](docs/e2e.md),
[Releasing](docs/release.md), [Validation report](docs/validation.md),
[Threat model](docs/threat-model.md). Coding agents start with
[AGENTS.md](AGENTS.md).

`jonggrang <command> --help` is the contract. If the docs and `--help`
disagree, trust `--help`.

## Coming from the npm version (0.20 and older)

From 0.30.0 jonggrang is one Rust binary. The npm line is no longer
developed. Uninstall the npm package, install the binary, then run
`jonggrang up` in each project. Steps: [Installing](docs/install.md#coming-from-the-npm-version-020-and-older).

## Contributors

- **[Eka Irawan (Ibnu)](https://github.com/anak10thn)** + **[Ahmad Anshorimuslim Syuhada (Ans)](https://github.com/ans-4175)**

Full credits and backstory: [AUTHORS.md](AUTHORS.md).

## License

MIT © Porcupine Team, see [LICENSE](LICENSE). `candi/` is a fork of
[herdr](https://github.com/herdrdev/herdr) and stays under Apache-2.0, see
`candi/LICENSE` and `candi/NOTICE`. Other vendored code keeps its own
license.

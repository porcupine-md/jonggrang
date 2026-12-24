# jonggrang

Many coding agents, one checkout. Jonggrang is a multi-agent orchestrator: a
task board, file leases, a link bus and guardrail hooks, all in **one binary**,
with the terminal workspace (candi, a rebranded fork of herdr) built in. There
are **no worktrees** and no per-agent branches: everyone edits the same tree,
and hooks keep them apart.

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

Four agent harnesses are wired up: Claude Code, Pi, Codex and opencode.
Claude Code and Pi are used daily. The Codex and opencode adapters were built
from those tools' documentation and tested against recorded payloads, but
**not yet run against the real `codex` and `opencode` CLIs**, so expect rough
edges there (see [Harnesses](docs/teams.md#harnesses)).

Source: [github.com/porcupine-md/jonggrang](https://github.com/porcupine-md/jonggrang).

## Quickstart

```bash
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh
jonggrang onboard          # the installer offers it: checks, harnesses, team; Next … Apply
cd my-project && jonggrang up    # first run: a short wizard (Default, Session, Apply)
jonggrang attach           # the workspace: board, lead and workers in candi
```

![Quickstart: install, onboard, up, and a worker claiming a task until the board says all done](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/quickstart/quickstart.gif)

<p>
<img src="https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/quickstart/quickstart-onboard.png" alt="jonggrang onboard, step 1 of 6: Checks" width="32%">
<img src="https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/quickstart/quickstart-up.png" alt="jonggrang up's wizard: the Session step" width="32%">
<img src="https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/quickstart/quickstart-workspace.png" alt="The workspace: lead and worker panes beside the board, the task done" width="32%">
</p>

A real session (Claude Code, a lead and one worker, one small task), recorded
with [scripts/demo/record.sh](docs/guide.md#regenerating-the-readme-demo).
Next: [Getting started](docs/guide.md).

## Install

Linux and macOS (x86_64 and arm64), no sudo:

```bash
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh
```

The installer downloads the release binary for your platform from
[GitHub releases](https://github.com/porcupine-md/jonggrang/releases), checks it
against the release's `SHA256SUMS` (it refuses to install on a mismatch) and
puts it in `~/.local/bin/jonggrang`. There is no separate candi install.

macOS binaries are signed (Developer ID) and notarized.¹

¹ Versions 0.30.x–0.31.2 shipped unsigned: if Gatekeeper blocks one of those
(for example after a browser download), run `xattr -d com.apple.quarantine
~/.local/bin/jonggrang` once ([details](docs/release.md#old-unsigned-versions-030x0312)).

```bash
# pin a version
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | JONGGRANG_VERSION=v0.30.0 sh
# install somewhere else
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | JONGGRANG_INSTALL_DIR=~/bin sh
```

Put the install directory on `PATH` (the installer tells you if it is not) so
agent hooks can call `jonggrang`. Windows is not supported yet.

On a terminal the installer then asks `Run onboarding now? [Y/n]` (also under
`curl | sh`: it reads the answer from `/dev/tty`) and on yes runs
`jonggrang onboard`. Without a terminal, or with `JONGGRANG_NO_ONBOARD=1`, it
only prints `Next: jonggrang onboard`.

**Update** later with `jonggrang update` (see [Updating](docs/update.md)).

**From source** (needs Rust `cargo`), in a checkout:

```bash
scripts/install.sh                  # builds --release, installs ~/.local/bin/jonggrang
PREFIX=/usr/local scripts/install.sh
```

`PREFIX` defaults to `~/.local`; the script copies the binary into
`$PREFIX/bin` atomically.

To run a team you also need the CLI of each harness you use on `PATH`
(`claude`, `pi`, `codex`, `opencode`). Check with `jonggrang --version`
(prints `jonggrang X (candi Y)`), `jonggrang onboard` (a setup wizard that
checks the machine, shows install commands for missing harnesses, and sets up
the team, candi integrations and preferences; see
[Onboarding](docs/onboarding.md)) and `jonggrang doctor` (candi socket, agent
CLIs, hooks, database, gitignore, and for the security lane git, node and the
security-audit skill).

Every command takes `--root DIR` (else `$JG_ROOT`, else the nearest ancestor
with `.jonggrang/`, else the git toplevel) and most take `--json`.

## Quick start

Once per machine (re-run any time; see [Onboarding](docs/onboarding.md)):

```bash
jonggrang onboard               # check dependencies, pick harnesses and team, candi integrations
```

Then from a git checkout, start the team:

```bash
cd your-project
jonggrang up                    # first run: a short wizard (team, session), then the team starts
# another terminal:
jonggrang attach
```

Running `up` again while the team runs starts nothing new: it attaches to
the team's session (a stopped one is restored first).

Add work, one task at a time or a whole plan (the board and the lead pick
it up):

```bash
jonggrang task add \
  --title "Todo store" \
  --goal "Store class in todo/store.py plus tests" \
  --paths "todo/**,tests/test_store.py" \
  --accept "python3 -m unittest tests.test_store -v"

jonggrang task import examples/todo-demo/plan.yaml
jonggrang task list
jonggrang doctor                # if something looks wrong
```

The first `up` in a project without its own `jonggrang.yaml` opens a short
wizard before anything is written. It asks for the team (Default or
Customize), the candi session (a new one or one already running), then
shows a summary; `w` starts the team. `--default` and `--no-interactive`
skip the wizard, `--setup` reopens it, and `--no-start` only sets the
project up (see [Getting started](docs/guide.md#the-first-run-wizard)).
With more than one candi session, `attach` (and `attach --remote <host>`)
first shows a session picker with this project's session preselected; `↵`
attaches, `q` quits; `--session NAME` skips it.
`up` starts a candi session and the agents of `jonggrang.yaml`. With no team
file the lead (claude) starts alone with the board beside it; the lead plans,
then adds workers sized to the work. Each agent claims a task, edits only its
leased paths, runs the gate and finishes; a passing gate commits the task's
files. Press `ctrl+b ?` for the terminal keys and `?` on the board.

Watch without the TUI: `jonggrang watch`, `jonggrang status --watch`,
`jonggrang events -f`. Afterwards, `jonggrang report` summarises the session.

Edited `jonggrang.yaml` while the team runs? `jonggrang team apply
--dry-run` shows which agents would restart, join or leave, and `jonggrang
team apply` makes the running team match (busy agents restart once idle).
Agents lost the thread? `jonggrang agent restart --idle` (or `--all`, tasks
and leases kept) gives them a fresh context; the space menu has **Restart
agents…** too.

Next: [Getting started](docs/guide.md) has the full tour, and
[Teams](docs/teams.md) shows how to shape the team.

## Documentation

All pages live in [docs/](docs/README.md).

- Using jonggrang
  - [Onboarding](docs/onboarding.md): `jonggrang onboard`, the setup wizard (alias `setup`)
  - [Getting started](docs/guide.md): first `up`, harness config, tasks and plans, starting and watching a team
  - [Teams](docs/teams.md): `jonggrang.yaml`, placement, compact mode, autoscale, automations, harnesses, global team config
  - [Keybindings](docs/keybindings.md): terminal, pane menu and board keys
  - [Branches](docs/branches.md): a second team on its own branch worktree
  - [Remote teams](docs/remote.md): attach to a team on another machine over SSH
  - [Files and git](docs/files-and-git.md): the viewer and the git UI
  - [How agents are guarded](docs/guards.md): hooks, leases, gates, review lanes, secrets, messages
  - [Project memory](docs/memory.md): what agents learn, committed with the code
  - [Useful commands](docs/commands.md): command overview and session reports
  - [Updating](docs/update.md): `jonggrang update`
- Developing jonggrang
  - [Architecture](docs/architecture.md) and [Roadmap](docs/roadmap.md)
  - [End-to-end tests](docs/e2e.md)
  - [Releasing](docs/release.md)
  - [Validation report](docs/validation.md) and [Threat model](docs/threat-model.md)
  - [AGENTS.md](AGENTS.md): instructions for coding agents working on this repository

`jonggrang <command> --help` is the contract. If the docs and `--help`
disagree, trust `--help`.

## Coming from the JavaScript/npm version (≤0.20)

From 0.30.0 jonggrang is one Rust binary (`jonggrang`) with the terminal
workspace built in. The JavaScript/npm line (up to 0.20.2, also shipped as a
Docker image) is no longer developed. To move over, uninstall the global npm
package (`npm uninstall -g <package>`) so the old `jonggrang` is not found
first on `PATH`, then install the new binary as shown in [Install](#install).
Run `jonggrang up` in each project to set up the new `.jonggrang/` state
(`up --no-start` sets it up without starting the team).

## Contributors

- **[Eka Irawan (Ibnu)](https://github.com/anak10thn)** + **[Ahmad Anshorimuslim Syuhada (Ans)](https://github.com/ans-4175)**

→ [Full credits & backstory](AUTHORS.md)

## License

MIT © Porcupine Team, see [LICENSE](LICENSE). `candi/` is a fork of
[herdr](https://github.com/herdrdev/herdr) and stays under Apache-2.0 (see
`candi/LICENSE` and `candi/NOTICE`). Other vendored code keeps its own license.

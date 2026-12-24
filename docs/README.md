# jonggrang documentation

The [README](../README.md) covers what jonggrang is, installing it and a
five-minute quick start. These pages hold the details.

## Using jonggrang

| Page | What it covers |
|---|---|
| [Onboarding](onboarding.md) | `jonggrang onboard` (alias `setup`): the setup wizard, re-runnable; `--check` reports the machine |
| [Getting started](guide.md) | the first `up`, where harness config lives, adding tasks and plans, task statuses, starting and watching a team |
| [Teams](teams.md) | `jonggrang.yaml`, tabs and placement, compact mode, agents and profiles, autoscale, automations, harnesses (Claude Code, Pi, Codex, opencode), the global team config and the team wizard |
| [Keybindings](keybindings.md) | candi terminal keys, the pane menu, board keys |
| [Branches](branches.md) | `jonggrang branch`: a second team on its own branch worktree |
| [Remote teams](remote.md) | attaching to a team on another machine over SSH, saved machines |
| [Files and git](files-and-git.md) | the read-only viewer, the git UI, the embedded candi CLI |
| [How agents are guarded](guards.md) | hooks, leases, gates, waits, review lanes (code, security, e2e), secrets, the link bus |
| [Project memory](memory.md) | memory nodes, kinds, commands |
| [Useful commands](commands.md) | the command overview and `jonggrang report` |
| [Updating](update.md) | `jonggrang update`: self-update from GitHub releases |

## Developing jonggrang

| Page | What it covers |
|---|---|
| [Architecture](architecture.md) | design of the ledger, hooks, link bus, MCP server and candi runtime |
| [Roadmap](roadmap.md) | milestones and their status |
| [End-to-end tests](e2e.md) | `jonggrang e2e run`, the sandbox, the fake harness, scenario files |
| [README demo](guide.md#regenerating-the-readme-demo) | `scripts/demo/record.sh`: re-record the Quickstart GIF and stills (real claude, or `--fake`) in a sandbox |
| [Releasing](release.md) | cutting a release, the asset contract, runners and toolchain |
| [Validation](validation.md) | an independent validation report of an earlier build |
| [Threat model](threat-model.md) | draft threat model used by the security review lane |

Agents working on this repository: read [AGENTS.md](../AGENTS.md) first.

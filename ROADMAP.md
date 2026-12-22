# Jonggrang v2 — Roadmap

Status legend: ⬜ not started · 🟨 in progress · ✅ done

| # | Milestone | Content | Try it |
|---|---|---|---|
| M0 | Foundation | Cargo workspace, herdr fork rebranded as `candi`, `jg-proto` contract, `jg-runtime` candi client | `jonggrang up` opens lead + workers in candi panes |
| M1 | Board | `jg-core` ledger, task import (YAML), `task list/get/next/done/retry`, leases | Board shows tasks, `next` claims + leases |
| M2 | Guardrails | `jg-hook`: v1 policies + lease-guard + change-capture, Claude + Pi adapters, installers | Two workers edit one repo without worktrees |
| M3 | Link | `jg-link` + `jg-mcp`: `link_send`, `link_inbox`, inbox-inject, stop-gate | Worker A asks worker B across panes |
| M4 | Done means done | Gate runner, commit per task, barrier test (the context gate was later dropped) | `jonggrang work` end to end |
| M5 | Preview | `jonggrang diff <task>`, anoa + pen.dev attached to tasks | Review a task's change and its page |
| M6 | TUI | Board, diff; built-in read-only file viewer (`jg-view`: tree, code, markdown preview, diffs): `jonggrang files`, `files` tab in `up`, board `f`/`D` | TUI |
| M7 | Teams | Agent ids + editable names, broadcast `*`, `jonggrang.yaml` (tabs, layout presets, agents, `max_agents`), global config, `agent add/stop/rename`, `jonggrang layout`, board agent keys, lead-only start with `agent_add`/`agent_stop` | `jonggrang up` starts the lead alone; it grows the team |
| later | | Codex/opencode adapters, task split/handoff, lease request negotiation, automations, bot reviewer, tunnels | |

Install everything (one `jonggrang` binary: runtime and file viewer included) with `scripts/install.sh` (`PREFIX` defaults to `~/.local`).

## Build order used for v2.0 (parallel)

```
coordinator: docs + jg-proto (contract) + crate stubs
   ├─ agent A: jg-core      (ledger, leases, changeset, gate, diff)
   ├─ agent B: jg-link      (inbox)
   ├─ agent C: jg-hook      (policies + claude/pi adapters + installers)
   ├─ agent D: jg-runtime   (candi client)
   └─ agent E: jg-mcp       (MCP stdio server)
then
   └─ agent F: jg-cli       (wiring + `up` + e2e)
then
   └─ validator agent: acceptance check per milestone, independent of builders
```

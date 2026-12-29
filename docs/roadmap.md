# Jonggrang — Roadmap

Status legend: ⬜ not started · 🟨 in progress · ✅ done

| # | Milestone | Content | Try it |
|---|---|---|---|
| M0 | Foundation | Cargo workspace, herdr fork rebranded as `candi`, `jg-proto` contract, `jg-runtime` candi client | `jonggrang up` opens lead + workers in candi panes |
| M1 | Board | `jg-core` ledger, task import (YAML), `task list/get/next/done/retry`, leases | Board shows tasks, `next` claims + leases |
| M2 | Guardrails | `jg-hook`: guardrail policies + lease-guard + change-capture, Claude + Pi adapters, installers | Two workers edit one repo without worktrees |
| M3 | Link | `jg-link` + `jg-mcp`: `link_send`, `link_inbox`, inbox-inject, stop-gate | Worker A asks worker B across panes |
| M4 | Done means done | Gate runner, commit per task, barrier test (the context gate was later dropped) | `jonggrang work` end to end |
| M5 | Preview | `jonggrang diff <task>`, anoa + pen.dev attached to tasks | Review a task's change and its page |
| M6 | TUI | Board, diff; built-in read-only file viewer (`jg-view`: tree, code, markdown preview, diffs): `jonggrang files`, `files` tab in `up`, board `f`/`D` | TUI |
| M7 | Teams | Agent ids + editable names, broadcast `*`, `jonggrang.yaml` (tabs, layout presets, agents, `max_agents`), global config, `agent add/stop/rename`, `jonggrang layout`, board agent keys, lead-only start with `agent_add`/`agent_stop` | `jonggrang up` starts the lead alone; it grows the team |
| M8 | Team lifecycle | Agent lifecycle: `agent restart` / `forget` / `prune` / `hide --all` and the lead's MCP tools for them; reviewer bot flow (`approval`, `review_next` / `review_approve` / `review_reject`, board shows `◇`); lease request negotiation (`lease_request` / `lease_release` / `lease_requests`); task split and handoff (`task_split` / `task_handoff`); `autoscale:` block (the board adds and stops workers by itself); lead board updates for all of it | Add a `reviewer`, watch a passed gate wait in `◇ approval`; turn on `autoscale:` and see workers come and go |
| M9 | Plan C | Harness registry (`jg-hook/src/harness/`, one module per agent CLI); Codex and opencode adapters (built from docs, recorded-payload tests; not yet run against the real CLIs), Codex per-run trust override, pre-run lease guard for multi-file edits (`apply_patch`), segment-wise lease overlap; `automations:` (gate_failed / task_blocked / every / all_done → add_task / message / run); `jonggrang report` (text, `--json`, `--html`) | `jonggrang report --html r.html` after a session; add an `automations:` rule and fail a gate twice |
| M10 | Plan D | Launch-time hooks: each harness's hooks + tools come from `.jonggrang/launch/<harness>/` via launch flags or env (`Spec::strategies`), never written to the repo or `~/`; `init --agents` keeps writing project files on purpose. Env guard: Bash secret guard normalises words and wrappers, blocks env dumps (`printenv`, `declare -x`, `/proc/*/environ`, inline interpreter dumps) and `.env` via inline code or git content commands. Env scrub: agent panes start without secret-looking variables (candi removes them at pane creation and in an exec wrapper), per-harness sign-in keys kept, `env_passthrough:`. One candi session per project (directory slug, claim file, hash on collision); `up` refuses a foreign `$JG_ROOT`. `jonggrang clone` / `clone list` / `clone close`: a second team on a `clone/<name>` worktree with its own ledger and session. Remote: `attach --remote <ssh-target>`, `jonggrang machine`, remote runs `jonggrang runtime`. candi self-update, release notes and announcements removed | `jonggrang clone try-x` then `clone close try-x --push`; `jonggrang attach --remote me@box` |
| M11 | Tunnel | `jonggrang tunnel` on iroh (`crates/jg-tunnel`): daemon (`up`/`down`/`status`, `--service`), pairing with approval on the host (`pair`/`join`), device allowlist and modes (`devices`/`mode`/`revoke`, expiry, `log`), `attach --remote` over iroh through the `ssh-shim`, ssh as a `ProxyCommand` (`tunnel connect --ssh`), dropped files and local MCP over fwd streams, self-hosted relays; e2e scenario `tunnel`. [Tunnel](tunnel.md) | `jonggrang tunnel up`, `tunnel pair`; on the laptop `tunnel join <ticket>` then `attach --remote buildbox` |
| later | | Codex/opencode (and their launch wiring) against the real CLIs, remote SSH end to end, web dashboard; tunnel machines in `jonggrang machine`, browser and embedded tunnel clients | |

Install everything (one `jonggrang` binary: runtime and file viewer included) with `scripts/install.sh` (`PREFIX` defaults to `~/.local`).

## Build order used for the Rust rewrite (parallel)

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

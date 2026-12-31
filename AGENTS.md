# Agent instructions for this repository

These instructions are for any coding agent (Claude Code, Pi, Codex, opencode,
…) working on jonggrang itself. User documentation starts at
[README.md](README.md) and [docs/](docs/README.md).

This file is the single instruction file for every harness. Do not add a
`CLAUDE.md`: Claude Code reads `AGENTS.md` when no `CLAUDE.md` exists, and a
`CLAUDE.md` would shadow this file.

## Rule: keep the docs and README up to date

**Every change that adds or changes behaviour, a command, a flag, config, a
keybinding or the install/release flow must update the matching page in
[docs/](docs/README.md) and, when it is user-facing, the [README](README.md)
in the same task/commit. A task is not done while its docs are stale. New
topics get a new docs/ page linked from [docs/README.md](docs/README.md) and
the README Documentation index.**

- Keep the README a short front page (at most 250 lines): details belong in
  docs/ pages, linked from it.
- Use relative links between pages and check them:
  `python3 .jonggrang/check-doc-links.py` (when present).
- `jonggrang <command> --help` is the contract: document only commands and
  flags that exist, and keep the docs consistent with `--help`.

## Rule: every feature ships with its API

**Every change that adds or changes a user-facing feature must, in the same
task, expose it in the operator API and its SDKs. A task is not done while
the API is missing.**

- Operator API: a tool in `crates/jg-mcp/src/operator*.rs` in the right
  mode: read-only for reads, control for actions, a confirm for destructive
  ones. Give it a `ToolDoc` in `operator_spec.rs` and a row in `FEATURES`
  there (the "Feature → API" table of [docs/api.md](docs/api.md)). Add tests
  for each new tool.
- Something that must never be done remotely (pairing, revoke, secrets …)
  gets a `FEATURES` row that says so and why.
- Regenerate the spec and every SDK whenever
  [docs/api/jonggrang-api.json](docs/api/jonggrang-api.json) changes:
  `JG_UPDATE_SPEC=1 cargo test -p jg-cli mcpspec`, then
  `python3 crates/jonggrang-sdk/gen/gen_api.py` (Rust and C),
  `cd sdk/ts && npm run gen` (TypeScript) and
  `python3 sdk/python/scripts/gen.py` (Python).
- docs/api.md is generated: never edit it by hand.

## Repository map

| Path | What |
|---|---|
| `crates/jg-cli` | the `jonggrang` binary: every command, the board, orchestrator, harness launch, e2e runner; agent playbook in `assets/skill/` |
| `crates/jg-core` | SQLite ledger: tasks, leases, changesets, agents, events, project memory |
| `crates/jg-hook` | the universal hook: normalise harness payloads, apply policies (leases, bash guard, secrets), render replies |
| `crates/jg-link` | durable link bus (agent messages) |
| `crates/jg-mcp` | MCP server over stdio (the `task_*`, `link_*`, `mem_*` … tools) |
| `crates/jg-proto` | shared contract types for every crate |
| `crates/jg-runtime` | candi socket client |
| `crates/jg-view` | read-only file viewer (`jonggrang files`) |
| `candi/` | the terminal workspace, a rebranded fork of herdr (Apache-2.0), linked in as a library |
| `e2e/` | end-to-end scenarios for `jonggrang e2e run` ([docs/e2e.md](docs/e2e.md)) |
| `docs/` | user and developer documentation ([index](docs/README.md)) |
| `scripts/` | `install.sh` (build and install from source), `test-install.sh` |
| `install.sh` | the `curl \| sh` release installer |
| `.github/workflows/` | `ci.yml` and `release.yml` |
| `examples/` | example plans (`todo-demo`) |
| `plans/backlog.yaml` | the project backlog |

## Build, test, lint

```bash
cargo build -p jg-cli                                   # ./target/debug/jonggrang
cargo test --workspace
cd candi && cargo test --lib                            # candi's own tests
cargo clippy --workspace --all-targets -- -D warnings
./target/debug/jonggrang e2e run                        # end-to-end scenarios (jonggrang e2e run)
```

- The Rust toolchain is pinned in the root `rust-toolchain.toml`; CI and
  release read it. Change the compiler there, nowhere else.
- Versioning and releases: [docs/release.md](docs/release.md). Self-update:
  [docs/update.md](docs/update.md).

## Conventions

- This repo dogfoods jonggrang: work arrives as tasks with leased paths and a
  gate; run `jonggrang skill` first and follow it.
- Project memory under `.jonggrang/memory/` is committed with the code; add
  to it through the jonggrang tools, never by editing it directly.
- Never mention luvus anywhere in the repository.

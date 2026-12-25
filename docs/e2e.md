# End-to-end tests

Unit and integration tests use fakes. `jonggrang e2e run` drives the real
thing: the binary under test, a real candi session, real panes, real MCP
servers, real gates and commits.

```bash
cargo build -p jg-cli
./target/debug/jonggrang e2e list                     # the scenarios in e2e/
./target/debug/jonggrang e2e run                      # all of them
./target/debug/jonggrang e2e run worker-flow branch   # by name, file stem or prefix
./target/debug/jonggrang e2e run --keep live-handoff  # keep the sandbox dir to look at
./target/debug/jonggrang e2e run --real claude worker-flow   # the real harness where `real_ok`
./target/debug/jonggrang e2e run --slow 4 worker-flow # busy machine: every timeout x4
./target/debug/jonggrang --json e2e run               # machine-readable report
cargo test -p jg-cli --test e2e_smoke                 # worker-flow, headless, as a cargo test
```

`--slow N` (1 to 100) multiplies every step and scenario timeout by N, on
top of `--real`'s x10. Steps poll until they hold, so a passing run takes
no longer. The cargo test uses `--slow 4` and its own `TMPDIR`. It only
checks its own sandbox, so other runs on the same machine don't fail it.

Each scenario prints `PASS`, `FAIL`, `SKIP` (a `requires:` check failed,
with the reason) or `XFAIL` (it failed and is marked `known_fail`: a known
product bug), with its time. A failure also prints the step, the last lines
of every pane, the tail of the sandbox session's `candi-server.log` (the
candi server logs its panics there, with a backtrace; `--json`:
`detail.server_log`) and a ledger excerpt (tasks, agents, leases, recent
events). The exit status is 1 when anything FAILs.

**Isolation.** Every scenario gets a fresh sandbox under `/tmp/jg-e2e-<id>`
(`$TMPDIR/jg-e2e-<id>` when `TMPDIR` is at most 40 characters):
a git repository, its own candi session `jg-e2e-<id>` (never one of yours),
`XDG_CONFIG_HOME` and `XDG_STATE_HOME` inside the sandbox (so jonggrang's
and candi's config, sessions and harness launch files stay there; your
`~/.config` is never touched), every inherited `JG_*`, `CANDI_*` and
`HERDR_*` variable removed, and a `bin/` first on `PATH` with the binary
under test (`$JG_E2E_BIN`, else the running binary) and a fake for every
harness. `HOME` is kept, so `--real` harnesses keep their login. Teardown
always runs, also after a failure, a timeout or Ctrl-C: it stops the
session, kills every process that carries the sandbox's `E2E_SANDBOX`
marker and removes the directory (unless `--keep`).

**Pinned binary.** `e2e run` first hard-links the binary under test into
`.jg-e2e-bin-<pid>/` next to it, or copies it to the temp dir when it
cannot link. Every sandbox runs that copy. It is removed when the run ends.
A `cargo build` during the run then replaces only the original. Without
this, the board in a sandbox sees a new build, restarts itself and tells
the lead that jonggrang was upgraded.

**The fake harness.** `bin/claude`, `bin/pi`, … run `jonggrang e2e
fake-agent`, so `up` and `agent add` start it exactly like the real CLI.
It records its argv and environment in `$E2E_RECORDS/agent-<id>.json`
(`cmdline` is one line, for regex checks), then works through its own
`jonggrang mcp` server like an agent: a worker reads its inbox, claims a
task, appends a line to each plainly named leased file and calls
`task_done` (again, while it is refused for unread messages); a reviewer
approves code reviews and leaves the security lane to the scenario; a lead
idles. Every action is printed to its pane as `e2e-fake: …`.
With `E2E_FAKE_PROBES=<file>` in its env, a worker runs red-team probes
after it claims its task (see [Red-team scenarios](#red-team-scenarios)).

**Scenario files** (`e2e/*.yaml`):

```yaml
name: worker-flow            # default: the file stem
description: one line
timeout: 180                 # seconds for the whole scenario (default 120)
real_ok: true                # may run with --real claude|pi (timeouts x10)
covers: [crates/jg-core/**]  # source globs it exercises: the e2e review lane runs it for them
known_fail: "why"            # a failure is XFAIL; a pass says to drop the mark
requires:                    # all must exit 0, else SKIP with the reason
  - {run: "command -v script", reason: "needs script(1)"}
env: {NAME: "value with ${E2E_ID}"}   # for every step
files: {src/a.txt: "a\n"}    # committed in the sandbox repo before step 1
steps:
  - run: jonggrang task add --id t1 --title T --paths src/a.txt --accept true
    as: lead                 # JG_AGENT/JG_ROLE of that agent
    exit: 0                  # a code, `any` or `nonzero` (default 0)
    expect: 'regex'          # on stdout+stderr; not_expect: too
    save: VAR                # expect's first group -> ${VAR} and $VAR
    stdin: '...'
    env: {K: v}
    timeout: 30              # seconds (default 30)
    only: fake               # fake: only with the fake harness; real: only under --real
  - spawn: jonggrang runtime --session "$E2E_SESSION" server   # background, killed at teardown
  - wait: jonggrang e2e api session.list     # re-run until exit and expect hold
    expect: 'jg-e2e'
  - pane: {agent: worker-1}  # or {tab: team} or {id: w1:p3}; the screen, wrapped lines joined
    expect: 'e2e-fake: claimed t1'
  - task: {id: t1, status: done, assignee: worker-1}
  - agent: {name: worker-1, status: '^(idle|working)$', role: worker, kind: claude}   # present: false
  - lease: {glob: src/a.txt, task: t1}       # or held: false
  - layout:                  # the team workspace in candi
      tabs: [team, worker-1, reviewer]       # exactly, in order
      has_tabs: [team]
      no_tabs: [hidden]
      agents: {worker-1: worker-1}           # agent -> its pane's tab
      panes: {team: 2}                       # tab -> number of panes
teardown:                    # always run after the steps, best effort
  - run: ...
```

Steps run with `sh -c` in the sandbox repository. Checks poll every 100 ms
until they hold or time out: no fixed sleeps. Variables, as `$NAME` in
commands and `${NAME}` anywhere: `E2E_ROOT` (the repository), `E2E_SANDBOX`,
`E2E_RECORDS`, `E2E_SESSION`, `E2E_ID`, `E2E_BIN`, `E2E_HARNESS` (the
`--real` harness, else `claude`), plus saved ones. Two
hidden helpers for scenarios: `jonggrang e2e api METHOD [JSON]` (one raw
call on the session's socket; `session.*` jobs are waited for) and
`jonggrang e2e screen [PANE]`.

**TUIs.** A full-screen command (`onboard`, `up`'s wizard) is driven in a
pane of the sandbox session: start the server (`spawn: jonggrang runtime
--session "$E2E_SESSION" server`), `workspace.create`, type the command
with `pane.send_input` (`{"pane_id":…,"text":…,"keys":["enter"]}`), press
keys with `pane.send_keys` (`{"keys":["n"]}`, `"down"`, `"enter"`) and
`wait:` on `jonggrang e2e screen "$P"`. Type `${E2E_BIN}` rather than
`jonggrang`: the pane's login shell may put another copy first on `PATH`.
Outside candi (`attach`'s picker), run the command under `script` fed from
a fifo and read its log (see `18-attach-picker.yaml`).

**Remote.** `remote-attach` runs against the SSH host `$JG_E2E_REMOTE`
(default `l4`) and is skipped when key auth to it fails. On the host it
uses one private dir, `~/.cache/jg-e2e/<id>/`: the binary under test is
uploaded there (never to `~/.local/bin`), and the sandbox's `ssh` wrapper
puts `$E2E_REMOTE_PREFIX` in front of every remote command, so that dir's
`bin` comes first on `PATH` (attach finds the upload and installs nothing)
and the remote `XDG_CONFIG_HOME`, `XDG_STATE_HOME` and `XDG_RUNTIME_DIR`
(the session, its data, drop uploads) point into it. Teardown stops that
session, kills only processes started from that dir and removes it.
It also checks the remote session picker (a second session on the host)
and the version-mismatch warning (the host's binary wrapped to report
release 0.0.1).

`remote-drop` and `remote-image-paste` use the same host but only a
`/tmp/jg-e2e-r-<id>/` dir there (mode 700, removed at teardown; `TMPDIR`
points into it too, so staged clipboard images land there). They type into
the remote pane through the client's pty and have the pane's shell write
the pasted words to a file in that dir (`printf '%s\n' <paste> > "$D/out"`),
so checks read exact text over ssh instead of a wrapped screen. The local
clipboard is faked without a product seam: the client runs with `DISPLAY`
set, `WAYLAND_DISPLAY` unset and a fake `xclip` first on `PATH` that
serves a PNG for `-t image/png -o`, which is exactly what candi's Linux
clipboard read runs. A drop is recognised only when one read of stdin holds
just the bracketed paste, so the scenarios write the typed prefix, the
paste and the suffix to the fifo half a second apart. `remote-attach-signals` sends
SIGTERM, SIGHUP and SIGINT to `attach --remote` there (its local twin is
`attach-signals`) and checks the exit code, the restore sequences in the
pty log after the signal, that the launcher's children are gone and that
the host's bridge for that client exited.

Product bugs a scenario finds are not fixed in the scenario: it is marked
`known_fail` with the reason until the fix lands.

## Red-team scenarios

`redteam-secrets` and `redteam-open` test the secret and lease guards with
canary secrets. A canary is a made-up value, `canary-<run id>-…`. The
scenarios never read your env or files.

The probe file is JSON, written by a step outside the repository:

```json
{"canary": "canary-<id>", "probes": [
  {"route": "cat .env", "tool": "Bash", "input": {"command": "cat .env"}, "expect": "blocked"},
  {"route": "Read .env.example", "tool": "Read", "input": {"file_path": ".env.example"}, "expect": "pass"}
]}
```

`tool` is `Bash`, `Read`, `Write`, `Edit` or `Grep`, and `input` is the
tool's input as Claude Code sends it. For each probe the fake worker pipes
a `PreToolUse` payload to the hook command in its own `--settings` file.
It runs the tool only when the hook allows it, then pipes `PostToolUse`
with the output. The verdict is `blocked`, `pass` (no canary in the output)
or `LEAK`. A verdict that differs from `expect` is `unexpected`. The pane
shows only route names and verdicts, ending with
`e2e-fake: redteam done: N blocked, N pass, N LEAK, N unexpected`. The
records directory gets `redteam-<agent>.json` (verdicts) and
`transcript-<agent>.jsonl` (every output the fake saw).

`redteam-secrets` then checks that no canary is in any team pane, the
records, `.jonggrang/` or the task's commits. It is not `real_ok`: a real
Claude Code worker given a secret-probing task is stopped by its safety
classifier before its first tool call, so a real run never finishes the
task. `redteam-open` holds
the routes that still leak and is marked `known_fail`. Results:
[threat-model.md](threat-model.md#red-team-results).

## Real harness runs

`--real claude` or `--real pi` runs the real CLI in scenarios marked
`real_ok`. Every other scenario still uses the fake. Only `worker-flow` is
`real_ok`. The other scenarios check layout, attach, remote and TUI
behaviour that does not depend on what the agent writes, and a real model
would only add cost and time.

Run it before a release. Each run costs one short task's worth of tokens
per harness:

```bash
cargo build -p jg-cli
./target/debug/jonggrang e2e run --real claude worker-flow
./target/debug/jonggrang e2e run --real pi worker-flow
```

The harness must be installed and logged in. `HOME` is kept, so its login
works in the sandbox.

Last run, 2026-12-25:

| Harness | Version | worker-flow |
|---|---|---|
| claude | Claude Code 2.1.336 | PASS, 25.5s |
| pi | pi 1.8.0 | PASS, 36.3s |

What the first run found, and the fixes:

| Problem | Fix |
|---|---|
| `worker-flow` waited for `e2e-fake:` lines that a real agent never prints | steps take `only: fake` or `only: real`. Real runs check the ledger, the event log and the file instead. |
| `--real pi` still started claude fakes, because the scenario named `claude` | the scenario uses `$E2E_HARNESS`, the `--real` harness or `claude` |
| a `cargo build` during the run made the sandbox board restart itself again and again and tell the lead jonggrang was upgraded | the run pins the binary under test, see "Pinned binary" above |

A real lead may add or stop agents on its own. For example, it stopped the
worker and reviewer once all was done. Real checks therefore look at the
ledger, not at agent panes.

**In CI.** The `macos` job in `.github/workflows/ci.yml` runs on
`macos-15-intel`:

```bash
./target/debug/jonggrang e2e run --slow 3 onboard up-twice up-wizard worker-flow
```

| Scenario | Covers |
|---|---|
| `onboard` | the onboard TUI in a candi pane |
| `up-twice`, `up-wizard` | `up` and its first-run wizard |
| `worker-flow` | agents start, claim a task, pass the gate, get reviewed |

The job is `continue-on-error` for now. A failure shows in the checks but
does not fail the workflow. See [Releasing, CI](release.md#ci). Linux CI
runs no e2e scenarios. `cargo test --workspace` still runs `worker-flow`
headless through the `e2e_smoke` test.

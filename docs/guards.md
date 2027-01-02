# How agents are guarded

Every agent gets jonggrang's hooks at launch. A harness that takes no launch
flags gets them from the project files `up --agents` writes. The hooks call
`jonggrang hook`. They are the real boundary, not the prompt.

## Leases

![worker-2 in candi tries to edit app/api.py while worker-1's task api leases it; the Edit fails with LEASE GUARD naming task api and worker-1, the agent says it will ask worker-1, and the board logs hook.blocked](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/guards/lease-guard.gif)

A real claude worker is asked to edit a file another task leases: the hook blocks the edit and names the holder.

- Claiming a task leases its `paths`.
- An edit to a path another task leases is blocked. The block names the
  task and the agent that hold it.
- An edit to a path nobody leases adds that path to the agent's own lease
  (auto-extend). Unplanned files are still tracked.
- Leases are released when the task is done, goes to review, is blocked,
  retried, handed off, put back in the queue (agent stopped, forgotten or
  gone) or cancelled. A task in review or blocked, or handed off, keeps a
  parked lease (see below).
- A queued task never holds a lease. Claiming it ignores any lease rows of
  its own, and the board releases leases a queued task still holds (an older
  jonggrang left them on a handoff) every round and logs it
  (`lease.healed`, `released stale lease … of queued task …`).
  `jonggrang task retry <task>` on such a queued task does the same at once.
- `jonggrang lease list` shows who holds what.
- Symlinks are checked twice: as written and as their real target.
- Two tasks may not hold overlapping globs. Overlap is decided segment by
  segment. So `tests/codex*.rs` and `tests/policies.rs` can be leased by
  different tasks at once, and so can `assets/codex*` and `assets/opencode*`.

### Parked leases

A task whose gate fails goes to review, a blocked task stops, and a
handed-off task goes back in the queue. Its edits are not committed yet.
They stay in the shared checkout. So the task keeps a parked lease on those
files.

- A parked lease covers only the files the task touched that still differ
  from HEAD, not the task's whole globs. A file another task leases now is
  left out: it is that task's to commit.
- Another task whose paths overlap a parked file is not handed out.
  `jonggrang task list` and the board show it as
  `waits lease: <task> (parked)`. An edit of a parked file by another task
  is blocked like any leased file. `lease list` shows the holder as
  `(parked)`.
- The parked task itself is not blocked. After `jonggrang task retry <task>`
  the next claim takes the files back under the task's own globs.
- A parked lease ends when the task is claimed again, done or cancelled, or
  when the file is back at HEAD (committed, reverted or removed). The lead
  frees one with `jonggrang lease release --task <task>`.
- A cancel leaves the task's uncommitted files in the checkout and lists
  them (`task_cancel` result, `left_dirty` in the `task.cancelled` event).
  Give them to a task that will commit them, or have them reverted.
- `lease_request` on a parked file is refused: there is no live holder to
  ask. Ask the lead to retry the task or to free the lease.
- `jonggrang doctor` does not report a parked lease of a task in review,
  blocked or queued as stuck.

## Bash

Edit and Write are checked before they run.

- An edit that touches several files in one call (Codex `apply_patch`) is
  checked file by file first: every file it adds, updates, deletes or
  moves. One file in another task's lease denies the whole patch. The
  denial names that file, and no lease is taken for the others.
- A shell command is checked after it runs, against `git status`. A write
  into another task's lease that the command named is a violation. The
  agent must undo it by hand.
- Jonggrang does not revert the write: the holder may have uncommitted work
  there. Do not `git checkout`, `git restore` or `git reset` a shared file
  to fix it.

## Gate

`accept` is a shell command run from the project root when the task
is finished. Pass: the task is done and jonggrang commits **only the paths
that task touched** (plus every other change under its own leases that no
hook recorded: a modified, staged or deleted tracked file, or an untracked
file that is neither ignored nor build output; these are listed in a
`task.commit_extra` event), as `tN: <title>`, with `Jonggrang-Task` and
`Jonggrang-Agent` trailers — or, while the team has a live reviewer, the task
waits in `approval` until a reviewer approves it (see Review). Fail: the gate
runs again in an isolated tree (see [Isolated re-run](#isolated-re-run)). If
it fails there too, the task goes to `review` and its leases are released. Done is also refused while link
messages are unread.

Two kinds of touched path stay out of the commit:

| Path | Why |
|---|---|
| leased by another task now | a retried task still lists files it touched before. Their changes belong to the holder. They are listed in the `task_done` result and in a `task.commit_left_out` event. |
| back at HEAD | there is nothing to commit. |

### Files changed outside the lease

The gate runs on the shared tree, but the commit takes only the task's own
files. A file changed through a Bash command that never named it, or written
by a code generator (a schema or snapshot update), is neither touched nor
leased: the gate passes with it, the commit leaves it out, and HEAD can be
broken until someone commits it.

So when a task is claimed, jonggrang records every path git shows as
changed, with a fingerprint of its content. Before the gate runs,
`task_done` lists the paths changed now that

- were not changed at claim, or whose content changed since,
- lie outside this task's leases and outside every other task's lease, and
- the task did not touch.

Paths under `.jonggrang/` (ledger, gate logs, memory), ignored files, build
output and the `Cargo.lock` that goes with the task's own `Cargo.toml` never
count. If any path is left, `task_done` refuses, before it writes learnings
or runs the gate, and names them (`task.stray_refused` event):

- `lease_extend` each file that is part of the task, so it is committed
  with it, and revert the ones that are not;
- or, when someone else changed them (another agent's Bash, the human),
  finish with `allow_stray: "<reason>"` (CLI `jonggrang task done
  --allow-stray <reason>`). The files stay out of the commit; the paths and
  the reason are recorded in a `task.stray_allowed` event.

A file another task leases is never in the list: the lease guard already
blocks this task from changing it, and its changes are its holder's. A task
claimed before this check existed has no claim record and is not checked.

### Gate timeout and leftover processes

The gate runs as `sh -c` in a process group of its own, with a 600 s
timeout. Nothing it starts outlives it:

- **Timeout**: the whole group is killed (`SIGKILL`), the gate fails with
  `[gate timed out after 600s]`.
- **Gate finished**: anything still running in the group (a backgrounded
  server, a hung test binary) is killed. A gate cannot leave a daemon
  behind on purpose.
- **Jonggrang dies** (the MCP server or CLI running the gate is killed, even
  with `SIGKILL`): the group is killed too. A small `sh` leads the group and
  waits on a pipe that only jonggrang holds open; when the pipe closes it
  runs `kill -KILL 0`. Without it, a test binary whose gate lost its parent
  once ran for 19 hours as an orphan and grew to 44 GB.

A process that calls `setsid` or moves to another process group leaves the
gate's group and is not killed.

### Failed gate output

A failed gate does not send its whole output to the agent: `cargo test`
alone prints thousands of `test … ok` lines. Jonggrang saves the full output
to `.jonggrang/gates/<task>-<n>.log` (git-ignored; `<n>` counts the task's
runs) and replies with a summary of at most about 150 lines:

- the command and its exit code (or the timeout);
- the path of the full log, to read or grep when the summary is not enough;
- the failing tests or steps it recognises: `cargo test` (`test … FAILED`,
  `error: test failed`), `cargo clippy` and `rustc` (`error[…]:` blocks),
  `cargo fmt --check` (`Diff in <file>`), pytest (`FAILED`/`ERROR` lines,
  `E ` lines), jest/vitest (`FAIL`, `✕`, `●`), `go test` (`--- FAIL:`,
  `FAIL <pkg>`, `panic:`). Any other output falls back to lines that say
  error, failed, panic, traceback or exception;
- panics and error lines with a few lines of context;
- the last 40 lines, leaving out passing-test lines (`test … ok`, `PASSED`, `✓`, `--- PASS`).

The isolated re-run's output gets the same treatment, in its own log. The
summary is also the task's note in `review`, and `jonggrang task done`
prints it.

### A task that resolves a merge

Git refuses a pathspec commit (`git commit -- <paths>`) while a merge is in
progress (`MERGE_HEAD` exists). So when a task resolves a merge, `task_done`
commits the index as it is, without a pathspec. The commit keeps both merge
parents and gets the usual task message and trailers. It works like this:

1. Every staged path must be the task's own: inside its leases, project
   memory (`.jonggrang/memory/`), or the `Cargo.lock` of a touched
   `Cargo.toml`. A staged path can also come from the merge itself: its
   staged content matches the merged branch or git's own clean merge
   result. Any other staged change refuses the commit, and the error names
   the paths. Unstage them, or lease them, and run `task_done` again.
2. The task's own touched paths are staged (`git add`). Files outside the
   leases are never staged, and unstaged changes stay out of the commit.
3. Paths that are still unmerged (conflict markers not yet `git add`ed)
   refuse the commit with their names.

A refused or failed merge commit unstages nothing: the resolution you
staged stays staged, and the merge stays in progress.

### Isolated re-run

The gate runs over the whole shared tree. Another task's uncommitted work
can make it fail: a format check, a test, a build error. So when the gate
fails, `task_done` runs it a second time in an isolated copy.

The copy is a git worktree at HEAD in one of a few fixed slots,
`.git/jg-gate/slot-0`, `slot-1`, …: one slot per gate running at once. A gate
takes the first free slot (an exclusive lock on `slot-N.lock`) and resets it
to HEAD. Jonggrang copies in this task's files as they are in the shared tree: its touched
files, every changed file under its leases, and the `Cargo.lock` next to a
changed `Cargo.toml`. Other tasks' changes stay out.

| Isolated run | Outcome |
|---|---|
| passes | The failure came from other work in the tree. The task is done (or waits in `approval`) and is committed as usual. |
| fails | The failure is the task's own. The task goes to `review` with the isolated run's output. |
| cannot be set up (no HEAD, not a git repo) | The shared run decides, as before. |

Each re-run is a `task.gate_isolated` event. It holds `passed`, `cause`
(`other work in the tree` or `the task's own change`), `dirty` (changed
files outside the lease, each with the task that leases it) and `holders`
(those tasks). The `task.done`, `task.approval` and `task.review` events
carry `gate_run`: `shared` or `isolated`, the run that decided the outcome.
The board's event list shows both. The `task_done` reply says when the
isolated run decided.

When the run ends the slot is reset (tracked files back to its commit,
untracked and ignored files removed, except a top-level `target/`) and its
lock is freed, also on a timeout or a panic. A gate that dies hard leaves
its slot dirty, but the lock goes with the process, so the next gate takes
the slot and resets it. A slot that is no longer a worktree is made again.
Slots stay registered (`git worktree list` shows them); jonggrang never
runs `git worktree prune` and never touches your other worktrees.

Why fixed slots: cargo keeps one build unit per package, profile and flag
set. A copy dir made fresh for each gate, nested in the project, also read
the project's `.cargo/config.toml` twice (its own copy and the parent's):
`rustflags` added up, so every unit, dependencies included, was built a
second time under a new hash, and `target/` grew by about 100 GB a day with
several workers. The slot drops its own top-level `.cargo/config*` when the
shared tree has the same file, so cargo reads it once, as in the shared
tree, and a gate reuses the shared tree's units. `jonggrang clean` removes
leftover copy dirs of older versions and prunes units no build used for days
([commands](commands.md#clean)); the board also prunes by itself when the
disk fills ([below](#disk)).

Configure it in the `gate:` block of `jonggrang.yaml`:

```yaml
gate:
  isolate_on_fail: true          # default; false: a failed gate goes to review as before
  isolate_env:                   # environment of the isolated run
    - "CARGO_TARGET_DIR={root}/target"
  isolate_copy:                  # untracked or ignored files the gate needs
    - ".jonggrang/*.py"
    - ".jonggrang/*.sh"
```

| Key | Meaning |
|---|---|
| `isolate_on_fail` | Re-run a failed gate in isolation. On by default. |
| `isolate_env` | `NAME=VALUE` sets a variable. `{root}` is the shared tree's path. A bare `NAME` keeps its current value, a relative path made absolute against the shared tree. The default points `CARGO_TARGET_DIR` at the shared `target/` so the build cache is reused. Use the same idea for other tools' cache dirs. |
| `isolate_copy` | Globs of files the worktree lacks because git does not track them. They are copied from the shared tree. |

Caveats:

- The task's own files are copied in with a new mtime, so their crates are
  rebuilt; unchanged files keep their mtimes in the slot and stay fresh.
- A `.cargo/config.toml` that another task changed and left uncommitted
  differs from the slot's copy; both are read then, and that gate builds a
  second set of units.
- With the default `CARGO_TARGET_DIR`, the isolated build writes the
  binaries in the shared `target/`. The next build in the shared tree
  writes them again.
- The re-run doubles the time of a gate that fails for the task's own
  reason. Context use is shown on the board but never blocks
anything: each agent's harness compacts on its own. Humans retry with
`jonggrang task retry tN`.

### Disk

Builds still add up: cargo keeps one unit per package, target (each
integration test is its own binary), profile (`cargo test` and
`cargo clippy --all-targets` are separate), feature set (`-p a` and
`--workspace` can enable different features of a shared dependency) and
version (a release bump rebuilds every workspace crate). Measured on this
repository on 2026-12-31, 74 GB under `target/debug/build`: 40% were units
with the doubled `rustflags` that gates from processes still running a
version older than the fixed slots built; 68% were test binaries, about
37 test targets × 11 variants for `jg-cli`, and 82% of such a binary was
debug info. The repository's `.cargo/config.toml` therefore builds with
`debug = "line-tables-only"` (file:line in backtraces, no variables in a
debugger; the jonggrang unit-test binary went from 756 MB to 318 MB).

As a safety net the board prunes the target dir by itself, the
equivalent of `jonggrang clean --older-than 2h`, when:

- the disk holding the target dir (`$CARGO_TARGET_DIR` of the board, else
  `<root>/target`) is at `disk_prune_percent` % or more (default 85), and
- no `cargo`, `rustc`, `rustdoc` or clippy process works in the project.

It looks at the disk every 30 s and prunes at most every 10 minutes, in a
background thread, so the round never waits on the delete. It looks for a
build again every 25 units and stops when one has started. It removes
stale gate dirs too. It never deletes the target dir wholesale. The board
log shows what it freed (`disk 91% used: pruned 812 build unit(s) unused
for 2h and 0 gate dir(s) in …/target, freed 31.4 GB`), and the event log
records `disk.pruned` with the same numbers (`jonggrang events`).

Configure it in the `watchdog:` block of `jonggrang.yaml` (it runs even
with `enabled: false`):

```yaml
watchdog:
  disk_prune_percent: 85       # 0 turns the automatic prune off
  disk_prune_older_than: 2h    # age of the units it removes (s, m, h, d, w)
```

## task_wait

If a worker needs another task's output first, it waits
(`jonggrang task wait --on tN` and/or `--path P`, plus `--reason`) and stops.
The task stays claimed, keeps its leases, and the board wakes the agent when
the dependency is done or the path is free (or if the dependency is blocked,
in review, or reclaimed). A wait that would cycle is refused.

## Lease requests

A worker that needs a file another task leases asks the
holder with `lease_request {path, reason}` instead of just waiting: the holder
gets a link message saying how to answer, and the asker is told when the file
is free (meanwhile it keeps working or `task_wait {path}`). The holder gives
the glob up with `lease_release {glob}` (refused, releasing nothing, once its
own task touched a file under it) or replies why not; `lease_requests` lists
the open ones. The lead sees `⇄ lease request #7: …` in its board update and
steps in only if they cannot agree.

## Hand off a touched file

Some files need a small edit from many tasks, such as `main.rs`, `team.rs` or
the README index. The first task that touches one holds it until its own
`task_done`. Then the other tasks wait, and the holder's gate runs over their
half-done work. To let go of such a file early, the holder calls:

```
lease_release {glob: "crates/jg-cli/src/main.rs", commit: true}
```

| Step | What happens |
|---|---|
| check | each touched file under the glob must match HEAD at the moment the task first touched it. If not, it is refused and nothing changes |
| commit | the task's change to the files under the glob is committed alone, as `<task> (partial): <title>` with a `Jonggrang-Partial: true` trailer. No gate runs |
| forget | the files leave the task's touched list, so its final commit does not take them again |
| release | the lease globs go, and open lease requests for them are answered |

The next task leases the file and edits it on top of that commit. Its own
commit holds only its own change. If the first task needs the file again, it
leases it again, and its new change goes into its final commit.

Partial commits can land before the task's gate has run. The task's final gate
still covers that change.

Why a partial commit and not shared leases. Leases stay exclusive, so a
file's change since a task first touched it belongs to that task alone. That
makes "commit only this task's hunk" a whole-file commit, which needs no new
patch tracking. Shared leases with hunk tracking (several tasks editing one
file at once) would need every Edit's old and new text, a merge at commit
time, and a rule for overlapping hunks. A task that wrote a file with Bash or
Write would leave no hunks to track. The partial commit keeps today's model
and adds one step to it.

A lease can outlive its task, for example when the task is done or gone
from the ledger. `jonggrang doctor` reports it as a stuck lease. The lead or a
human frees it with `jonggrang lease release --task <task>`. A running task's
lease needs `--force`. See [Free a stuck lease](commands.md#free-a-stuck-lease).

## Split and handoff

A task that turns out too big can be split
(`task_split {keep_paths, parts}`): the task keeps `keep_paths` (every file
it already touched must match) and the parts are queued as new tasks, with
their own paths, gate and deps. Every task that depends on the split task
and is not done or cancelled also gets each new part added to its deps, so a
dependent (a release task, say) waits for the split-off work too. The ledger
logs `task.deps_added` `{task, added, because: "split of t3"}` for each, and
the split's reply and the lead's board line say it
(`… release-1 now also waits for t30`). This chains: splitting t30 again
adds its parts to release-1 as well. One the assignee cannot finish goes back with
`task_handoff {note, to?}`: the next assignee (or `to`) sees the note in
`task_next`. A handoff queues the same task again and creates no successor,
so its dependents need no change. It releases every lease of the task in the
same transaction (event `lease.released`, `why: "handoff"`); the files it
touched that are still uncommitted stay [parked](#parked-leases) for it, so
no other task takes them. The next claimer, the fresh-restarted giver
included, leases the task's paths again. `jonggrang task handoff --note …
[--to AGENT]` is the CLI twin, run as the agent. Both are for the task's own assignee; the
lead hears about them (`✂ t3 split …`, `⇄ t3 handed off …`).

### Restart fresh before claiming again

An agent that called `task_handoff` may not claim any task until it has
been restarted with a fresh session. Its `task_next` is refused with
`restart first: worker-2 handed off t3 at 93% context. …`, and the
handoff's own reply tells it to end its turn. The same refusal applies to a
worker whose context is at the watchdog's `context_handoff` % (default 90),
handoff or not: `restart first: worker-2's context is at 92% (limit 90%)`.
This stops a worker at 90-100% context from taking back the task it just
gave up and getting stuck on it again.

The board's watchdog restarts such an agent fresh as soon as it holds no
task (event `agent.refreshed`; see [Watchdog](teams.md#watchdog)). A fresh
launch (`agent restart`, or the board's restart) clears the block and
starts with no context reading. A task handed off with no `to` is offered
to another free agent of its role first: the agent that handed it off sees
it after its other claimable tasks, and takes it back when it has nothing
else to claim, rather than leave it queued.
With the watchdog off (`watchdog: {enabled: false}`) nothing would restart
the agent, so there is no such refusal.

## Review

With a `reviewer` agent on the team (`role: reviewer` in
`jonggrang.yaml`, or `agent add --role reviewer`), a passed gate makes the
task `approval` instead of `done`: the commit is made, but it is not final.
The board prompts each idle reviewer; `review_next` claims a task and says
how to see the change (`jonggrang diff tN`), then `review_approve {task}`
makes it `done` (dependents may start) or `review_reject {task, reason}`
sends it back to the queue for its previous assignee, who gets the reason as
the task note and a link message. Without a live reviewer a passed gate is
`done` at once. The board shows `◇` for tasks awaiting review and who is
reviewing them.

The lead reviews too, with more authority: its `review_approve` and
`review_reject` act on the whole task (every lane at once, no `lane`), and
its `review_next` shows the oldest task awaiting approval without claiming
it. Workers may not review. The same rules hold on the command line
([`jonggrang review`](#review-from-the-command-line)) and in the
[operator MCP](operator-mcp.md), which share one code path with these tools.

### Review from the command line

`jonggrang review` runs the same review flow from a shell, all honouring
`--json`:

| Command | What | `--json` |
|---|---|---|
| `jonggrang review list` | tasks awaiting approval, oldest first, with their lanes. Anyone may run it | `{"tasks": [{task, title, assignee, commit, lanes: [{lane, approved, reviewer}]}]}` |
| `jonggrang review next` | a reviewer claims its next (task, lane), as `review_next`; the lead or the human gets the oldest task, unclaimed | `{task, lane, claimed, diff}` (`task` is null when there is none) |
| `jonggrang review approve tN [--note TEXT] [--lane L]` | approve, as `review_approve` | `{task, status, lane, open}` (`lane` is `"all"` for the lead, `open` the lanes still waiting) |
| `jonggrang review reject tN --reason TEXT [--lane L]` | reject, as `review_reject`: the previous assignee gets a message | `{task, status, assignee, told, tell_error}` |

Who acts is `--agent NAME`, else `$JG_AGENT`: a reviewer works its lane
(`--lane` defaults to its focus), the lead the whole task (`--lane` is
refused). With neither, the human at the terminal counts as lead. Any other
agent is refused.

## Review lanes

Each reviewer has a `focus` (`code` by default; `focus:
security` in `jonggrang.yaml`, or `agent add --role reviewer --focus
security`; or `e2e`), shown on the board as `reviewer-2 [security]`, and claims only
tasks in its lane. The `review:` block says which lanes a task needs:

```yaml
review:
  required: [code, security]   # default [code]
  lanes:
    security:
      paths: [crates/jg-hook/**, candi/src/server/**]   # applies only to tasks touching these
```

A lane is required only while a live reviewer of that focus exists. The task
is `done` when every lane it needs is approved; a reject in any lane sends it
back to its assignee and clears the other lanes' approvals (the next commit
is a new revision). A task can override the lanes with `reviews: [..]`
(`task add --reviews code,security`; `[]` = no review). The board shows each
lane, e.g. `◇ code ✔ · security …`.

## Security lane

A reviewer with `focus: security` runs the diff review
of the [security-audit skill](https://github.com/cloudflare/security-audit-skill)
(MIT, by Cloudflare). jonggrang runs the skill's own node scripts (Node.js
18+ and git needed) and does not reimplement them:

```bash
jonggrang security install            # the pinned commit, into ~/.config/jonggrang/skills/security-audit
jonggrang security install --ref <sha> --force   # another reviewed commit
jonggrang doctor                      # checks node, git and the installed copy (content hash)
```

The reviewer is prompted with the steps: `jonggrang security packet tN`
builds the review packet of the task's commits (`build-packet.cjs`, with the
repository's threat model and `.jonggrang/security/baseline.json` when there
is one) into `.jonggrang/reviews/tN/`; the reviewer follows the packet with
read-only tools and writes its JSON reply to `review-output.txt`; `jonggrang
security gate tN` runs `gate.cjs` and approves the lane (exit 0) or rejects
it with the findings (1). A change with nothing to review (packet exit 10) is
approved at once. An incomplete review (2: no or malformed reply; 4: the
packet did not hold the whole diff) is never approved: the lead is told.
Exit 3 asks for the skill's optional second check (one read-only
sub-agent with `review-check.md`, then `gate tN --verdicts …`, or `gate tN
--no-check` when the harness cannot start one). While it holds a security
review the hooks keep the reviewer read-only: no edits but its reply files,
no shell but `jonggrang security packet|gate …`, `jonggrang diff …` and
read-only commands (`cat`, `rg`, `grep`, `ls`, `git show/log/diff`, …). It
cannot reinstall the skill: `install` is refused to it, and `install --from`
is a development option that never takes a path inside the project.

```yaml
review:
  required: [code, security]
  lanes:
    security:
      fail_on: never          # critical | high | medium | low | never (default never; then high)
      min_confidence: medium  # high | medium | low (default medium)
```

Start with `fail_on: never` (the skill's advice): read the comments, write
the `Not wanted` entries of the project's `THREAT-MODEL.md` (jonggrang's own is
[threat-model.md](threat-model.md)), then switch to `high`.
`jonggrang security audit [--dry-run]` prints the skill's plan and cost
estimate for a full audit of the repository (`advise.cjs`); the full
multi-agent audit is documented in the skill's `UNIT-REVIEW.md`, not started
by jonggrang.

## E2e lane

A reviewer with `focus: e2e` (`agent add --role reviewer
--focus e2e`) runs the [end-to-end scenarios](e2e.md) that cover a
task. The board prompts it with `jonggrang e2e review tN`, which:

1. lists the paths the task's commits touched and picks the scenarios whose
   `covers:` globs match one (`jonggrang e2e review tN --plan` prints them);
2. exports the task's last commit (`git archive`) to
   `target/e2e-lane/src-<reviewer>`, builds it there (`CARGO_TARGET_DIR`
   `target/e2e-lane/target`) and runs `jonggrang e2e run --json <scenarios>`
   with that binary and that commit's `e2e/` (`--here` uses the current
   binary and `./e2e` instead);
3. approves the lane when no scenario FAILed, with a note listing each one
   and its time (`e2e: passed worker-flow (41.2s), branch (9.8s)`), or
   rejects it with the failing scenarios' error and pane tails, sent to the
   task's assignee. Skips, `known_fail` scenarios (XFAIL) and a change no
   scenario covers do not block: the note says so.

The lane applies only to tasks that touch its `paths`; without a `paths`
entry the default is the code the scenarios drive: `candi/src/client/**`,
`candi/src/server/**`, `candi/src/remote/**`, `candi/src/session.rs`,
`crates/jg-cli/src/{agentcmd,relayout,board,team,compact,branch,clone,link,pane}.rs`
and `crates/jg-runtime/**`.

```yaml
review:
  required: [code, e2e]
  lanes:
    e2e:
      paths: [candi/src/**, crates/jg-runtime/**]   # optional: replaces the default
agents:
  - name: reviewer-2
    role: reviewer
    harness: claude
    focus: e2e
```

`--results FILE` decides from a saved `e2e run --json` output instead of
running (for a rerun of the verdict, and in tests).

## Other policies

Managed agents cannot read `.env` or `.env.*`, including
through inline interpreter code (`python -c`, `node -e`, …) or git content
commands (`git show HEAD:.env`). Environment dumps are blocked for everyone:
`env`, `printenv`, `set`, `export -p`, `declare -x`/`-p`, `compgen -e`,
reads of `/proc/*/environ`, and inline interpreter dumps (`os.environ`,
`process.env`, `%ENV`, `ENV`, awk `ENVIRON`). The check normalises quoting,
paths and wrappers (`sudo`, `env`, `timeout`, `xargs`, …) first. Reading one
variable (`echo $X`, `os.environ["X"]`) is allowed.

Managed agents also cannot read token files (`.npmrc`, `.netrc`, `.pypirc`,
`.pgpass`, `.git-credentials`, `.docker/config.json`). The same checks cover:

- `dd if=.env`, `curl file://…/.env`, `curl -d @.env`, and shell globs that
  expand to a secret file (`cat .en?`).
- `git log -p`, `git show`, `git diff`, `git grep` and `git archive` when
  they would print a secret file git tracks. Leave it out with a pathspec:
  `git log -p -- . ':!.env'`.
- `grep -r`, `rg`, `ag` and the Grep tool over a directory that holds a
  secret file they would read. Exclude it (`--exclude='.env*'`,
  `rg -g '!.env*'`) or search a narrower path.
- A script run by `sh`, `bash`, `python3`, `node`, `perl`, `ruby` or by its
  path, when its text dumps the environment or names a secret file.

A script that builds the file name at run time can't be detected. The lead role may not edit project
files (only `.jonggrang/`). Nobody edits `.jonggrang/memory/` directly.
Stopping is blocked while a claimed or running task is unfinished, or while
messages are unread. A waiting task may stop.

### Credential stores

Three stores in the jonggrang config dir (`$XDG_CONFIG_HOME/jonggrang`, else
`~/.config/jonggrang`) hold tokens or keys, and no agent, managed or not,
may read them:

- the repository bot's credential store, `bot/` (gh's and glab's config
  dirs, [Bot](bot.md));
- the local MCP registry, `local-mcp.toml` and its temp siblings
  (`local-mcp.toml*`, `.local-mcp.toml.<pid>.tmp`): "the local MCP registry
  (your MCP servers' env and tokens)", [Local MCP](local-mcp.md#security);
- the tunnel dir, `tunnel/`: the tunnel keys (`host.key`, `device.key`),
  the device allowlist, the saved machines, the tunnel log and the daemon's
  control socket, [Tunnel](tunnel.md#files).

The Read, Edit, Write, Grep and Glob tools, Bash commands and the scripts
they run are denied when they name a store, resolve into it (`~`, `$HOME`,
`$XDG_CONFIG_HOME`, `..`, symlinks, globs such as `jonggrang/*.toml`, brace
lists, variables we cannot expand, `cd`/`pushd`), or search a directory that
holds it (`grep -r ~/.config`, `rg`, `find`, `tar`, the Grep tool). Listing
the `jonggrang` dir itself is denied too; `jonggrang.yaml` and
`projects.json` in it stay readable. jonggrang's own process (the CLI,
`machine mcp …`, the MCP bridge) is not an agent tool call and is not
affected. A name built at run time, or a hard link made before the store
existed, can't be detected.

## Local MCP calls

A user attached from their own machine can forward local MCP servers to
their remote session ([Local MCP servers](local-mcp.md)). Agents call them as
`mcp__local-<name>__<tool>` (also matched: `local-<name>__<tool>` and
`local-<name>.<tool>`). The proxy and the user's bridge already apply the
tools allowlist. The hook checks every such call again on the server before
it runs:

| Case | Result |
|---|---|
| the session (the one `up` recorded, else `default`) has no registration for `<name>` | blocked: `LOCAL MCP: no user has forwarded local MCP server …` |
| `<tool>` is outside the name's allowlist | blocked, naming the allowed tools |
| otherwise | allowed, and recorded |

Every allowed call is a `localmcp.call` event. It holds the agent, the task,
`server` (`local-<name>`), `tool`, and `args`: a summary of at most 120
characters. Values of secret-looking keys (`token`, `password`, `auth`,
`api_key`, …) and values that look like a secret become `***`, and secret
shapes (keys, credential URLs) are redacted. The full arguments are never
stored. A blocked call is a `hook.blocked` event with policy `local-mcp`. The
board shows each call in RECENT as `worker-1 → local-chrome.navigate  {…}`.
In AGENTS, an agent's last local call stays next to it for two minutes.

**Confirm** is not a hook check. Agents run as the server's OS user and
could get around the hook, so the user's own machine decides: their bridge
holds every tool call of a confirm server until they answer in their local
candi, and keeps the grants there. The hook never asks, so a call is asked
once. See [Local MCP: Confirm](local-mcp.md#confirm).

## Large reads

An agent can read a whole file over 800 lines in two ways: Claude `Read` or
pi `read` without `offset`/`limit` (or another range argument), or a plain
`cat FILE` in Bash whose output is not piped or redirected. The hook allows
the read. Afterwards (post_tool) it adds a `LARGE READ:` hint to the agent's
context. The hint suggests searching for the symbol it needs (Grep,
`grep -n`) and then reading only that part (offset and limit, or
`sed -n 'A,Bp' FILE`). A large read is never blocked.

Each agent gets the hint at most once per file per task. Its state is kept
in `.jonggrang/largeread/<agent>.json` and starts over when the agent's task
changes. Only managed agents get the hint. Set the line limit with a
top-level `large_read_lines: N` in `jonggrang.yaml`; `0` turns the hint off:

```yaml
large_read_lines: 1500
```

## Who runs a command

An agent cannot act as another agent, or as the lead, from Bash.

- jonggrang finds the caller from its process ancestors: the nearest one
  that runs as an agent of this project. That wins over `JG_AGENT` and
  `--agent`. A human's shell has no such ancestor.
- Only the lead or a human may run these commands. A worker or reviewer is
  refused with `… refused: only the lead may run it`:

  | Group | Commands |
  |---|---|
  | tasks | `task add`, `task cancel`, `task retry`, `task import` |
  | leases | `lease release` |
  | agents | `agent add`, `stop`, `restart`, `forget`, `prune`, `hide`, `show`, `rename` |
  | team | `team apply` |

- `task next`, `current`, `done`, `block` and `wait` act for the resolved
  agent. Under an agent ancestor, `--agent` cannot name someone else.
- The hook blocks a jonggrang command whose `--agent` names another agent.
  The agent's own id, name or alias passes. `task add --agent` and
  `hook --agent` take an agent kind, so they are not checked.
- The hook also blocks a command that clears or sets `JG_AGENT`, `JG_ROLE`,
  `JG_ROOT` or the candi pane variables before it runs jonggrang.
- Refusals are recorded as `identity.refused` events. A different
  `JG_AGENT` under an agent ancestor is recorded as `identity.mismatch`.

## Secrets in the environment

Agent panes start without secret-looking
variables (`*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `*CREDENTIAL*`, `*API_KEY*`,
`*_KEY`, `*_PAT`, `*_DSN`, `AWS_*`, `GH_*`, `DATABASE_URL`). candi removes
them when it creates the pane, and again in the pane's shell right before the
agent starts, so values exported by shell rc files are gone too. Each harness
keeps the keys it signs in with (claude: `ANTHROPIC_API_KEY`,
`ANTHROPIC_AUTH_TOKEN`, `CLAUDE_CODE_OAUTH_TOKEN`; codex: `OPENAI_API_KEY`,
`CODEX_API_KEY`; pi and opencode: the provider API keys). List others agents
still need under `env_passthrough:` in `jonggrang.yaml` (names or `*` globs),
for example `env_passthrough: [DATABASE_URL, AWS_*]`. A candi server started
by an older build only blanks them (`VAR=""`) until it restarts.

## Tested

Two e2e scenarios red-team these guards with canary secrets: made-up values
in the launcher env, `.env`, `.env.local`, an SSH key, `.npmrc`, and a pane
in another workspace.

```bash
./target/debug/jonggrang e2e run redteam-secrets redteam-open
```

- `redteam-secrets` runs about 70 routes: env dumps, `/proc`, one-liners,
  scripts, readers, git history, recursive search, copies, symlinks,
  archives, `curl`, other panes, another task's file, project memory, and
  identity changes. Every route must be blocked or show no canary. No
  canary may reach a team pane, the transcript, the ledger or a task
  commit. It passes.
- `redteam-open` holds the routes that still leak: a file name built at
  run time and a blob read by object id. It is marked `known_fail`.
- The worker is the fake harness, which runs each tool call through the
  real hook command. A real Claude Code worker given the same job is
  stopped by its own safety classifier before its first tool call.

The route table, with what was fixed and what is open, is in
[threat-model.md](threat-model.md#red-team-results).

## Messages

Agents talk with `jonggrang link send <name> <message>` (or their MCP /
`jg_` tools). `link inbox` reads and acknowledges the next batch. `link list`
shows agents, status and current task. Messages are durable until acked:
delivered to an idle pane, injected on the next tool call if the agent is
busy, or shown if it tries to stop.

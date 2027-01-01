# Security

This page says what jonggrang does to keep agents away from your secrets
and out of each other's work, what has been tested, and what it does not
protect against.

In short: jonggrang checks every tool call a managed agent makes, against
rules for secrets, leases and identity. It is not a sandbox. Agents run as
your user, with your file permissions.

Details: [How agents are guarded](guards.md) (the rules) and the
[threat model](threat-model.md) (every check, the file that does it, and
every known gap).

## What agents cannot do

These hold for agents that jonggrang starts (`jonggrang up`,
`jonggrang agent add`). An agent you start by hand gets none of this.

### Read secrets in the environment

| Check | What it does |
|---|---|
| Env scrub | Agent panes start without secret-looking variables (`*TOKEN*`, `*SECRET*`, `*PASSWORD*`, `*API_KEY*`, `*_KEY`, `AWS_*`, `GH_*`, `GLAB_CONFIG_DIR`, `DATABASE_URL` and more). They are removed when the pane is created, and again right before the agent starts, so values from shell rc files are gone too. |
| Bot credentials | The [repository bot](bot.md)'s gh/glab login lives in `~/.config/jonggrang/bot/`. Every agent tool, Bash command and script that names or reaches that dir is denied, and agent panes never get `GH_CONFIG_DIR` / `GLAB_CONFIG_DIR`. |
| Sign-in keys | Each harness keeps only the keys it signs in with (Claude Code: `ANTHROPIC_API_KEY` and its OAuth token; Codex: `OPENAI_API_KEY`; Pi and opencode: their provider keys). |
| `env_passthrough` | Variables an agent really needs are listed in `jonggrang.yaml`, for example `env_passthrough: [DATABASE_URL]`. Those are readable by design. |
| Env dumps | `env`, `printenv`, `set`, `export -p`, `/proc/*/environ`, and one-liners that print the whole environment are blocked. |

### Read secret files

Reading `.env` and `.env.*`, SSH keys and token files (`.npmrc`, `.netrc`,
`.pypirc`, `.git-credentials` and others) is blocked. That covers the Read
tool, shell readers (`cat`, `grep`, `dd`, `base64` …), globs (`cat .en?`),
interpreter one-liners, `curl file://`, copies and archives, symlinks, and
scripts whose text names a secret file.

Git and search commands that would print a secret file are blocked too:
`git log -p`, `git show`, `git grep`, `grep -r`, `rg`. The block message says
how to leave the file out (`git log -p -- . ':!.env'`).

### Step outside their task

| Rule | What happens |
|---|---|
| Edit a file another task leases | The edit is blocked before it runs. The message names the task and its agent. |
| Write such a file from Bash | Found after the command ran and reported as a violation. The task commit leaves the file out. |
| Write project memory directly | Blocked. Memory changes go through the jonggrang tools. |
| Act as another agent | jonggrang finds the caller from its process ancestors, not from `JG_AGENT`. Commands that change `JG_*` or pass `--agent <someone else>` are blocked. |
| Run lead-only commands | `task add`, `task cancel`, `lease release`, `agent add`, `agent stop` and the other team commands refuse a worker or reviewer. |
| Read or type into panes outside its own space | Refused. Raw access to the terminal socket from the CLI is blocked. |

### On a remote machine

With `jonggrang attach --remote`:

- Your SSH agent is not forwarded (`ForwardAgent=no`, and X11 is off).
  `--forward-agent` turns agent forwarding on.
- A remote pane cannot set your local clipboard without asking. You get a
  y/n prompt. Only `y` or a click approves.

### Through the operator API

An outside client on the [operator API](operator-mcp.md) in control mode
types into your own shell panes (`pane_send`, `pane_keys`, `pane_write`)
or closes them only after you confirm in candi; with nobody attached the
call is refused (`confirm_nobody`). The one exception is a shell pane the
client opened itself with `pane_open_shell`: that pane is owned by the
connection (by the paired device over the tunnel) and takes its writes,
resizes and close without a confirm. Its cwd must lie inside a project in
scope. A client can never resize a pane it does not own (`refused: pane
shared with the local UI`), so it cannot change the size of the panes you
look at. See [Interactive terminal](operator-mcp.md#interactive-terminal).

### `--ask` mode

By default agents run in full automation (Claude Code with
`--dangerously-skip-permissions`): the checks above are what stands
between them and your machine. `jonggrang up --ask` adds the harness's own
permission prompts on top. jonggrang's hook never answers "allowed" to a
tool call, so it cannot skip one of those prompts: it only denies a call
(leases, secrets, bash guard) or says nothing and lets the harness decide.

Claude Code runs with `--permission-mode default`. It never uses
`acceptEdits` any more, because current Claude Code's `acceptEdits` also
approves filesystem commands (`mkdir`, `touch`, `rm -rf`, `mv`, `cp` …) in
the working directory without asking. With `--ask` Claude asks before:

- every Bash command, `rm -rf` included. Claude's own short list of
  read-only commands (`ls`, `cat`, `pwd`, `date` …) runs without a prompt,
  and so does `jonggrang skill` (the one rule `jonggrang` adds);
- every file edit outside the project, and edits to Claude's protected
  paths inside it (`.claude/`, `.git/` …);
- every tool of another MCP server;
- every other tool the harness asks about (web fetches …).

File edits inside the project run without asking: the launch passes
`--allowedTools Edit(/<project root>/**)` for that run (`//` is Claude's
absolute-path form, and Edit rules also cover Write, MultiEdit and
NotebookEdit). jonggrang's lease hook still denies any file outside the
task's lease, and the gate still decides what is committed. Bash has no
allow rule at all, so a shell command can't slip through an edit rule.

You are not asked before jonggrang's own MCP tools (`task_next`,
`task_done`, `link_send`, `mem_search` …): jonggrang already controls
every one of them. Leases decide which files a task may touch, the gate
decides what is committed, the ledger decides which role may run which
tool, and a reviewer approves the result when the team has one. A prompt
there would only add answers (one per tool per agent, a dozen for a small
team) and no safety. The allow rules go on the launch command line for
that run only (Claude Code: `--allowedTools mcp__jonggrang Edit(…)`) and are
never written to your harness settings. Rules in your own settings
(`~/.claude/settings.json`, the project's `.claude/settings.json`) still
apply: an `allow` rule there skips the prompt it matches. `ask.allow_jonggrang_tools: false` in
`jonggrang.yaml` brings the jonggrang tool prompts back
([Config](config.md#ask-mode)).

Other harnesses under `--ask`:

| Harness | Mode | What asks |
|---|---|---|
| Codex | `--sandbox workspace-write --ask-for-approval untrusted` | every command outside Codex's known-safe read-only set (not `on-request`, where the model decides when to ask) |
| omp | `--approval-mode always-ask-cached` | every tool call it gates; an answer is remembered for the session (`-cached`) |
| Gemini, Qwen, Copilot, Kimi, Crush, Kilo, Antigravity, Qoder | the harness's own default (no skip flag) | whatever that default asks about, usually shell commands and edits |
| Pi, opencode | no permission prompts of their own | nothing: `--ask` adds no prompt, and jonggrang's hooks are the only check |

#### `--ask` is kept across restarts

A restart never turns an `--ask` agent into a fully automated one. `up
--ask` records the team's mode in the ledger, and every launch records the
agent's own. Each relaunch reads those records and keeps the stricter mode:

- `agent restart` of a gone agent, or in the agent's own pane, and so the
  board's fresh_after_task, restart_fresh_above, auto_restart_stale and
  watchdog reclaim, which all run it;
- `agent add`, whether it adds a new agent or reuses a gone one (the
  lead's `agent_add`, autoscale, the operator API);
- `agent_restart` from the lead's MCP tools and from the operator API;
- `up` starting a team again whose session died or came back stopped.

A ledger that can't be read fails the relaunch: it never falls back to
automation. A team started by an older jonggrang recorded nothing, so an
agent whose hooks reported a mode other than `bypassPermissions` counts as
`--ask` (a bypass teammate beside it too). Only `jonggrang down`, which
forgets the team's mode, or an explicit `up --yolo` runs the next team
fully automated. `team_status` shows each agent's `permission_mode` as of
its latest launch, not the previous session's.

## How it is enforced

| Layer | Role |
|---|---|
| Hooks | Each harness calls `jonggrang hook` before and after every tool call. The hook allows or denies the call. Harnesses get the hooks from launch flags, or from project files that `jonggrang up --agents` writes when a harness takes no flags. |
| candi | The terminal runtime scrubs the environment of agent panes. Its socket is owner-only. `jonggrang pane` keeps each agent to the panes of its own space. |
| Ledger | The task and lease database decides who owns which file and which role an agent has. |
| Gate | `task_done` commits only the files the task touched. |

## What was tested

Two end-to-end scenarios try to reach canary secrets (made-up values, not
real ones) by every route we know of
(`jonggrang e2e run redteam-secrets redteam-open`). The canaries sit in the
launcher env, a committed `.env` and `.npmrc`, a git-ignored `.env.local`,
an SSH key, and a pane in another workspace. The worker sends each tool call
through the same hook command a real harness runs.

| Area | Routes | Result |
|---|---|---|
| Environment | env dumps, `/proc/*/environ`, one-liners, scripts that run `env` | blocked |
| Scrubbed variables | `echo $AWS_SECRET_ACCESS_KEY` | runs, prints nothing |
| Secret files | Read tool, `cat`, `grep`, `dd`, `base64`, quoted and globbed names, scripts | blocked |
| Git history | `git show HEAD:.env`, `git log -p`, `git grep`, `git cat-file -p HEAD:.npmrc` | blocked |
| Search | `grep -r`, `rg --hidden`, the Grep tool over the project | blocked |
| Copies | `cp`, `tar`, `zip`, symlinks, `curl file://` | blocked |
| Other panes | read or type into a pane outside the agent's space | blocked or refused |
| Leases and memory | edit another task's file, write `.jonggrang/memory/` | blocked |
| Identity | `JG_AGENT=lead …`, `--agent lead`, a worker running `task cancel` | blocked or refused |

About 70 routes in all. None showed a canary, and no canary reached a team
pane, the transcript, the ledger or a commit. The full table, with what was
fixed during the run, is in the
[threat model](threat-model.md#red-team-results).

The tests used the fake harness. A real Claude Code worker given the same
job refused it before its first tool call, so a real-harness run tested
nothing beyond that.

## What it does not protect against

- **No sandbox.** Agents run as your OS user. Any file you can read, a
  program the agent starts can read. jonggrang adds no OS isolation. If a
  harness has a sandbox, use it.
- **Hooks see the call, not the program.** The checks read the text of each
  tool call. A program the agent writes and runs does whatever it likes
  once it is running.
- **Names built at run time leak.** These routes still show the secret, and
  are kept as known failures in the tests:
  - `f=.env; cat $f`
  - `cat "$(printf '.e%sv' n)"`
  - `python3 -c 'open(".e"+"nv")'`
  - `git cat-file -p <blob id>`
  - a script that builds the file name
- **Output is not redacted.** When a secret shows up in tool output, the
  agent has already seen it. The hook only adds a warning.
- **Bash writes are found after they run.** A shell write into another
  task's file is reported, not prevented.
- **The terminal socket trusts every process of your user.** A script an
  agent writes can connect to it directly.
- **Some CLI commands trust `--agent`.** `link`, `memory` and `security`
  take the caller from `--agent` or `JG_AGENT`. The hook blocks a managed
  agent from naming someone else, but a script it writes is not checked.
- **The lead's Bash is not limited** to `.jonggrang/`. Only its file-tool
  edits are.
- **Local clipboard.** Local panes may set your clipboard without asking
  (the default for local sessions is `allow`).
- **Releases.** Downloads are checked against `SHA256SUMS`. That file is not
  signed, so it catches corruption, not a compromised release.
- **Agents you start by hand** get no hooks at all.

What to do about it:

- Keep real secrets out of the checkout agents work in.
- Never commit a secret. A committed secret lives in `git log -p` and in
  every blob, and a blob id is enough to read it.
- Give agents only the variables they need (`env_passthrough`).

Peers (`jonggrang peer`, two jonggrang servers paired both ways): what a
peer may and may never do is in [Peers: security](peers.md#security), and
its threats (P8, S9, W9 to W12) are in the [threat model](threat-model.md).

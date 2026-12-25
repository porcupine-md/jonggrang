# Onboarding: `jonggrang onboard`

![jonggrang onboard in a candi pane: Next through Checks and Harnesses, Enter on the Reviewer row opens the harness list and then claude's model list, claude@high is picked, Back from Integrations to Team, then Next to the Summary diff and Apply, which writes the team file](https://raw.githubusercontent.com/porcupine-md/blobs/main/jonggrang/onboarding/onboard-walkthrough.gif)

The wizard in a candi pane, step by step: Next, the harness list on `↵`, Back, then Apply.

`jonggrang onboard` sets up a machine for jonggrang. `jonggrang setup` is the
same command. You can run it again at any time. On a terminal it opens a
full-screen wizard with six steps:

| Step | What it sets |
|---|---|
| 1. **Checks** | nothing: it shows what this machine has |
| 2. **Harnesses** | what the lead, the workers and the reviewer run |
| 3. **Team** | worker count, review lanes, autoscale, placement |
| 4. **Integrations** | candi's agent-state hooks for installed harnesses |
| 5. **Preferences** | candi theme and prefix key, session upgrades, stale-agent restarts, notifications, a saved SSH machine |
| 6. **Summary** | the diff of every file that would change. Apply (or `w`) writes it |

New here? Press `↵` on **Next** through every step, then on **Apply**. The
defaults work. See [The screen](#the-screen).

Each step starts from what is already there:

- the global team file `~/.config/jonggrang/jonggrang.yaml` (under
  `$XDG_CONFIG_HOME` when set)
- candi's `config.toml`
- candi's installed integrations

You can change or skip any step. Skipping a step keeps what is there and
undoes your edits on that step. Nothing is written before the Summary.
Quitting writes nothing. The step bar marks a step with changes `•`. A
changed value shows `(was …)`.

```bash
jonggrang onboard                     # the wizard
jonggrang onboard --check             # step 1 only, as text (exit 1 if a required tool is missing)
jonggrang --json onboard --check      # the same as JSON
jonggrang onboard --lead claude:opus@max --workers 2 --yes # no wizard: flags edit the global team file
```

## First run and re-running

After installing, run `jonggrang onboard` before the first `jonggrang up`.
Until the global team file exists, `up`, `attach` and `branch` print one
reminder line on a terminal:

```
First time? Run `jonggrang onboard` to check dependencies and set up your team.
```

The reminder goes to stderr, at most once per run. It stops once the file
exists. It never shows:

- without a terminal (scripts, CI, agents)
- for `--help`, `--version` or `update`
- in the hook or the MCP server

Run `jonggrang onboard` again whenever something changes. For example:
after you install another harness, when candi integrations are outdated, or
to resize the team. Every step opens with the current values, so you can
skip through to the one you want.

`onboard` is once per machine. Each project has its own short wizard. The
first `jonggrang up` in a project without a `jonggrang.yaml` asks for that
project's team and candi session. See
[Getting started](guide.md#the-first-run-wizard).

## The screen

Each step opens with a header, `Step N of 6 · <Title>`. Under it, one or two
sentences say what the step is for and what most people should do. Usually
that is: keep the defaults and press Next.

Under the step's rows, a hint line says what `space` and `↵` do on the
selected row. For example: `↵: choose from list · space: next (claude → pi → …)`.
When a button has the focus, the hint says what `↵` does there. The bottom
line shows only the keys that matter now. `?` lists them all.

**Quick path.** **Next ›** has the focus when the wizard opens. Press `↵`
on every step, then `↵` on **Apply**, and you are set up with the defaults.
The first step's **Use defaults** button goes straight to the Summary.

The **Summary** says in one line that nothing is written until Apply. It
also says what Apply writes: the file paths (the global team file, candi's
`config.toml`) and how many commands it runs. When the values do not make a
valid team, the error names the step to fix, for example `error: Team: …`.
The left button then becomes **‹ Go to Team**, which goes straight there.

## Keys

Every step has a **‹ Back** and a **Next ›** button under its rows:

- The first step (Checks) has **Use defaults** instead of Back.
- On the Summary, Next is **Apply**. It writes, like `w`.
- `tab` focuses the left button, then Next, then the rows again.
  `shift+tab` goes the other way.
- `↵` presses the focused button. A mouse click presses a button directly.
- After a press the focus stays on the button, so `↵` again keeps going.
- `↑` / `↓`, `n`, `b` and `s` return the focus to the rows. There `↵`
  edits the row. On the harness rows it opens a list, see below.

| Key | What |
|---|---|
| `↑` `↓` / `j` `k` | move (on the Summary: scroll) |
| `space` | change the selected value: cycle a harness, theme or placement; toggle a lane, autoscale or integration |
| `↵` | the lead, workers and reviewer rows: choose from a list (see Harnesses). Other rows: edit as text (the worker count, the prefix key, an SSH target) |
| `+` / `-` | the worker count |
| `s` | skip the step (keep what is there) |
| `n` / `→` | next step |
| `b` / `←` | previous step |
| `tab` / `shift+tab` | focus the buttons (‹ Back or Use defaults, Next ›); `↵` or a click presses one |
| `r` | Checks: check again (after installing something) |
| `c` | Checks: copy the selected row's install command (OSC 52) |
| `w` | Summary: write (the Apply button) |
| `q` / `esc` | quit without writing (asks first if there are changes) |
| `?` | help |

## The steps

### Checks

- Required tools: git and a shell.
- Recommended tools: ssh for [remote teams](remote.md), and node 18 or later
  for the security review lane.
- Each harness jonggrang supports: installed or not, its version, and its
  candi integration state. A missing harness shows its official install
  command, such as `npm i -g @anthropic-ai/claude-code`.
- Whether the global team file exists.
- Whether the `jonggrang` on `PATH` is the copy you are running.

### Harnesses

`↵` on the lead, workers or reviewer row opens a list of the harnesses
installed on this machine, for example `claude`, `pi` and `codex`:

- The row's current harness is marked `●` and highlighted.
- A harness the team names that is no longer installed is still listed,
  marked `(not installed)`.
- The reviewer's list ends with `none` (no reviewer).
- Move with `↑` / `↓` or `j` / `k`. Pick with `↵` or a mouse click. Cancel
  with `esc`.

Picking a harness opens a second short list: its model and effort.

1. The first entry keeps the harness default, so one more `↵` finishes.
2. Next come the selections your team already uses with that harness: its
   agents and profiles, such as `claude:opus@max`. Onboard lists only models
   your team file already names.
3. Then each effort the harness takes, such as `claude@high`.
4. The last entry, `Custom…`, opens a text box for a full SPEC
   (`KIND[:MODEL][@EFFORT]`, for example `pi:openai/gpt-5.5@high`). A bad
   SPEC is refused and the step says why.

`space` still cycles the row through the installed harnesses. Changing what
the workers run applies to every starter worker.

### Team

The Team step sets the number of starter workers. A team has at most 10
agents, the lead and reviewers included. It can have more when the file's
`max_agents` is already higher. The count stops at what fits: 9 with no
reviewer, fewer with each review lane. Turning a lane on lowers a count that
no longer fits, and the step says so.

`max_agents` adjusts itself. When the lead, workers and reviewers outnumber
it, the Summary raises it to fit and shows a line such as
`max_agents 6 → 10 (fits the 10 agents chosen)`. A larger `max_agents` is
never lowered.

The step has one row per review lane: `code`, `security` and `e2e`.

- Each lane is a reviewer agent with that `focus`. Every lane runs the
  reviewer's harness.
- Turning the last lane off removes the reviewer.
- Turning a lane on with no reviewer adds one, running the lead's harness.

The step also sets `autoscale.enabled` and `placement` (`tab`, `role` or
`pane`). See [Teams](teams.md).

### Integrations

For each installed harness that candi can hook, choose whether to run
`jonggrang runtime integration install <harness>`. Each row shows candi's
state (installed, outdated or missing) and the file the install writes.

### Preferences

This step edits candi's `config.toml`:

- `[theme] name`
- `[keys] prefix`
- `[session] auto_upgrade`

One more key in the same `[session]` table is not in the wizard. Add it by
hand to keep one candi session per project instead of the shared `default`
session:

```toml
[session]
per_project = true
```

With it, `up` uses a session named after the project's directory when
nothing else names one, and the wizard preselects New session. Projects
that already recorded a session keep it. `up --session NAME` picks a
session for one run. See [Sessions](sessions.md).

It also sets two keys of the team file:

- `auto_restart_stale`
- `notify: enabled`, the **Notifications** row. On by default. See
  [Notifications](notifications.md).

It can save an SSH machine (`jonggrang machine add <target>`).

### Summary

The Summary shows a unified diff of the team file and of candi's
`config.toml`, then the commands that would run. Press `w` or the Apply
button to write.

## What gets written

- **The team file** is edited in place, the same way the team wizard does it
  (see [Teams](teams.md#global-team-config)). Only the top-level keys whose
  value changed are rewritten. Comments, key order and other keys stay as
  they are. If a rewritten key loses comments, the old file is kept as
  `jonggrang.yaml.bak`. Onboard also manages `autoscale:` (only `enabled`
  changes), `auto_restart_stale:` and `notify:` (only `enabled` changes).
- **candi's `config.toml`** is edited key by key. Its path is
  `$CANDI_CONFIG_PATH`, else `~/.config/candi/config.toml`. Other lines and
  comments are kept. A key you set back to candi's default is left out. A
  `config.toml` that does not parse is left alone, and the candi
  preferences are hidden.
- **Integrations and the SSH machine** run after the files are written, as
  `jonggrang runtime integration install <harness>` and
  `jonggrang machine add <target>`. A failing command is reported along with
  the command to retry.

## Without a terminal

With no terminal, or with `--yes`, `--print` or `--json`, `onboard` uses the
flag-driven team wizard:

- the flags edit the global team file
- `--yes` writes it
- `--print` shows the result and writes nothing

The flags are listed in [Teams](teams.md#global-team-config). On a terminal
the same flags pre-fill the wizard. For example, `jonggrang onboard --workers 3`
opens with three workers.

## After `curl … | sh`, and macOS

With `curl … | sh`, the installer's stdin is the script. When you answer yes
to "Run onboarding now?", it starts `jonggrang onboard` with stdin taken from
your real terminal device. That is for example `/dev/ttys003` on macOS or
`/dev/pts/3` on Linux. It falls back to `/dev/tty`.

jonggrang's terminal UIs read keys with a backend that also works on
`/dev/tty` on macOS, whose kqueue cannot poll that device. These UIs are
onboard, the `up` wizard, the `attach` picker, the board and candi.

If a wizard still cannot read the terminal, it restores the screen and exits
non-zero with "could not read the terminal (…); run `jonggrang onboard` from
your shell" (or `jonggrang up` / `jonggrang attach`). Run that command
directly in your shell.

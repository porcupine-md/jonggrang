# Onboarding: `jonggrang onboard`

`jonggrang onboard` (also `jonggrang setup`) sets up a machine for
jonggrang. You can run it again at any time. On a terminal it opens a
full-screen wizard with six steps:

1. **Checks**: what this machine has
2. **Harnesses**: what the lead, the workers and the reviewer run
3. **Team**: worker count, review lanes, autoscale, placement
4. **Integrations**: candi's agent-state hooks for installed harnesses
5. **Preferences**: candi theme and prefix key, session upgrades, stale-agent
   restarts, a saved SSH machine
6. **Summary**: the diff of every file that would change; Apply (or `w`)
   writes

New here? Press `↵` on **Next** through every step, then on **Apply**: the
defaults work (see [The screen](#the-screen)).

Each step starts from what is already there: the global team file
`~/.config/jonggrang/jonggrang.yaml` (`$XDG_CONFIG_HOME`), candi's
`config.toml` and candi's installed integrations. You can change or skip any
step. Skipping a step keeps what is there and undoes any edits you made on
it. Nothing is written before the Summary, and quitting writes nothing. A step
with changes is marked `•` in the step bar, and a changed value shows
`(was …)`.

```bash
jonggrang onboard                     # the wizard
jonggrang onboard --check             # step 1 only, as text (exit 1 if a required tool is missing)
jonggrang --json onboard --check      # the same as JSON
jonggrang onboard --lead claude:opus@max --workers 2 --yes # no wizard: flags edit the global team file
```

## First run and re-running

After installing, run `jonggrang onboard` before the first `jonggrang up`.
Until the global team file exists, `up`, `attach`
and `branch` print one reminder line on a terminal:

```
First time? Run `jonggrang onboard` to check dependencies and set up your team.
```

This reminder goes to stderr, at most once per run. It never shows without a
terminal (scripts, CI, agents) or for `--help`, `--version`, `update`, the
hook or the MCP server. It stops once the file exists.

Run `jonggrang onboard` again whenever something changes, for example after
installing another harness, when candi integrations are outdated, or to
resize the team. Every step opens with the current values, so you can skip
through to the one you want.

`onboard` is once per machine. Each project has its own short wizard: the
first `jonggrang up` in a project without a `jonggrang.yaml` asks for that
project's team and candi session (see
[Getting started](guide.md#the-first-run-wizard)).

## The screen

Each step opens with a header, `Step N of 6 · <Title>`, and one or two
plain sentences: what the step is for and what most people should do
(usually: keep the defaults and press Next). Under the step's rows a hint
line says exactly what `space` and `↵` do on the selected row, for example
`↵: choose from list · space: next (claude → pi → …)`. While a button has the focus, the hint says what `↵`
does there. The bottom line shows only the keys that matter now; `?`
lists them all.

**Quick path.** **Next ›** has the focus when the wizard opens, so `↵` on
every step, then `↵` on **Apply**, sets you up with the defaults. The
first step's **Use defaults** button goes straight to the Summary.

The **Summary** says in one line that nothing is written until Apply, and
what Apply writes: the file paths (the global team file, candi's
`config.toml`) and how many commands it runs. When the values do not make
a valid team, the error names the step to fix (for example `error: Team:
…`), and the left button becomes **‹ Go to Team**, which goes straight
there.

## Keys

Every step has a **‹ Back** and a **Next ›** button under its rows. The
first step (Checks) has **Use defaults** instead of Back. On the Summary,
Next is **Apply**, which writes like `w`. `tab` focuses the left button,
then Next, then the rows again (`shift+tab` goes the other way). `↵`
presses the focused button, and a mouse click presses a button directly.
After a press the focus stays on the button, so `↵` again keeps going.
`↑` / `↓`, and moving with `n`, `b` or `s`, return the focus to the rows,
where `↵` edits as before (a list on the harness rows, see below).

| Key | What |
|---|---|
| `↑` `↓` / `j` `k` | move (on the Summary: scroll) |
| `space` | change the selected value: cycle a harness, theme or placement; toggle a lane, autoscale or integration |
| `↵` | the lead, workers and reviewer rows: choose from a list (see Harnesses); else edit as text: the worker count, the prefix key, an SSH target |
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

**Checks** lists the required tools (git and a shell) and the recommended
ones (ssh for [remote teams](remote.md), node 18 or later for the security
review lane). It shows each harness jonggrang supports: whether it is
installed, its version and its candi integration state. A missing harness
shows its official install command, such as
`npm i -g @anthropic-ai/claude-code`. The step also shows whether the global
team file exists and whether the `jonggrang` on `PATH` is the copy you are
running.

**Harnesses**: `↵` on the lead, workers or reviewer row opens a list of
the harnesses installed on this machine, for example `claude`, `pi`,
`codex`. The row's current harness is marked `●` and highlighted. A
harness the team names that is no longer installed is still listed, marked
`(not installed)`. The reviewer's list ends with `none` (no reviewer).
Move with `↑` / `↓` or `j` / `k`, pick with `↵` or a mouse click, cancel
with `esc`.

Picking a harness opens a second short list: its model and effort. The
first entry keeps the harness default, so one more `↵` finishes. Then come
the selections the team already uses with that harness (its agents and
profiles, such as `claude:opus@max`), and each effort the harness takes
(`claude@high`). Onboard lists only models your team file already names. The
last entry, `Custom…`, opens a text box for a full SPEC
(`KIND[:MODEL][@EFFORT]`, for example `pi:openai/gpt-5.5@high`). A bad SPEC
is refused and the step says why.

`space` still cycles the row through the installed harnesses. Changing what
the workers run applies to every starter worker.

**Team**: sets the number of starter workers. A team has at most 10 agents,
the lead and reviewers included (or more when the file's `max_agents` is
already higher), so the count stops at what fits: 9 with no reviewer, fewer
with each review lane. Turning a lane on lowers a count that no longer
fits, and says so. `max_agents` adjusts automatically: when the lead,
workers and reviewers outnumber it, the Summary raises it to fit, showing
a line such as `max_agents 6 → 10 (fits the 10 agents chosen)`. A larger
`max_agents` is never lowered. The step has one row per
review lane (`code`, `security` and `e2e`). Each lane is a reviewer agent
with that `focus`, and every lane runs the reviewer's harness. Turning the
last lane off removes the reviewer. Turning a lane on with no reviewer adds
one, running the lead's harness. The step also sets `autoscale.enabled` and
`placement` (`tab`, `role` or `pane`; see [Teams](teams.md)).

**Integrations**: for each installed harness that candi can hook, choose
whether to run `jonggrang runtime integration install <harness>`. Each row
shows candi's state (installed, outdated or missing) and the file the
install writes.

**Preferences**: edits candi's `config.toml`:
- `[theme] name`
- `[keys] prefix`
- `[session] auto_upgrade`

It also sets the team file's `auto_restart_stale` and can save an SSH
machine (`jonggrang machine add <target>`).

**Summary**: shows a unified diff of the team file and of candi's
`config.toml`, then the commands that would run. Press `w` (or the Apply
button) to write.

## What gets written

- **The team file** is edited in place, the same way as by the team wizard
  (see [Teams](teams.md#global-team-config)). Only the top-level keys whose
  value changed are rewritten. Comments, key order and other keys stay as
  they are. If a rewritten key loses comments, the old file is kept as
  `jonggrang.yaml.bak`. Onboard also manages `autoscale:` (only `enabled`
  changes) and `auto_restart_stale:`.
- **candi's `config.toml`** (`$CANDI_CONFIG_PATH`, else
  `~/.config/candi/config.toml`) is edited key by key. Other lines and
  comments are kept. A key you set back to candi's default is left out. A
  `config.toml` that does not parse is left alone, and the candi
  preferences are hidden.
- **Integrations and the SSH machine** run after the files are written, as
  `jonggrang runtime integration install <harness>` and
  `jonggrang machine add <target>`. A failing command is reported along with
  the command to retry.

## Without a terminal

When there is no terminal, or with `--yes`, `--print` or `--json`,
`onboard`/`setup` uses the flag-driven team wizard:
- the flags edit the global team file;
- `--yes` writes it;
- `--print` shows the result and writes nothing.

The flags are listed in [Teams](teams.md#global-team-config). On a terminal,
the same flags pre-fill the wizard. For example, `jonggrang onboard --workers 3`
opens with three workers.

## After `curl … | sh`, and macOS

With `curl … | sh` the installer's stdin is the script, so when you answer
yes to "Run onboarding now?" it starts `jonggrang onboard` with stdin taken
from your real terminal device (for example `/dev/ttys003` on macOS or
`/dev/pts/3` on Linux), falling back to `/dev/tty`. jonggrang's terminal
UIs (onboard, the `up` wizard, the `attach` picker, the board and candi)
read keys with a backend that also works on `/dev/tty` on macOS, whose
kqueue cannot poll that device.

If a wizard still cannot read the terminal, it restores the screen and
exits non-zero with "could not read the terminal (…); run `jonggrang
onboard` from your shell" (or `jonggrang up` / `jonggrang attach`): run
that command directly in your shell.

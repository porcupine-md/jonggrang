# Notifications

The board tells you when the team needs you or has finished. Each
notification is a candi toast with a sound, and an OS notification.
They are on by default.

## Events

| Event | When it fires | Sound |
|---|---|---|
| `all_done` | every task is done or cancelled. Once per batch of tasks | done |
| `gate_failed` | a task's gate failed and the task went to `review` | request |
| `rejected` | a reviewer rejected a task | request |
| `lead_waiting` | the lead asks you something, or it is idle with no open task. It must wait 20 seconds first | request |
| `ci_failed` | a CI run failed (the `ci.failed` event) | request |
| `stuck` | the watchdog found a stuck agent (the `agent.stuck` event) | request |

The title is short: `jonggrang · <project>: gate failed: <task id>`. The
body is one line: the task title, or the first line of the reviewer's
reason. Gate output and logs never go into a notification. Secrets are
redacted.

## Limits

- One notification per event kind per task. A task that fails its gate
  twice notifies once.
- At most one notification every 10 seconds. Events in that window are
  grouped into one: `jonggrang · <project>: 3 events`.
- Nothing for events a human caused from the CLI. Their actor is `human`.
- No `lead_waiting` while the lead's pane is focused.
- With several boards on one team, each event is notified once.

## Channels

| Channel | What it does | Where it shows |
|---|---|---|
| toast | candi's `notification.show`, with the `done` or `request` sound | the attached candi client |
| OS | `terminal-notifier`, else `osascript` on macOS. `notify-send` on Linux | the machine the board runs on |
| OS fallback | an OSC 777 and an OSC 9 escape to the terminal | the terminal, when the board runs outside candi |

The OS channel is picked in that order from the commands on `PATH`.
Inside candi the escape fallback is skipped: the toast covers it.

candi's own settings still apply to the toast: `[ui.toast]` and
`[ui.sound]` in candi's `config.toml`. With `[ui.toast] delivery =
"system"`, candi shows the toast as a desktop notification on the machine
of the attached client.

## Remote teams

The board runs on the host. With `jonggrang attach --remote`:

- the toast and its sound go to your attached client, so they show on
  your machine
- the OS notification runs on the host. On a headless host there is
  usually no `notify-send`, so set `os: false` there

## Config

Put a `notify:` block in the global team file,
`~/.config/jonggrang/jonggrang.yaml`. A project's `jonggrang.yaml` can
override it, field by field.

```yaml
notify:
  enabled: true      # false turns every notification off
  os: true           # OS notification
  toast: true        # candi toast
  sound: true        # the toast's sound
  events: [all_done, gate_failed, rejected, lead_waiting, ci_failed, stuck]
```

Every field is optional. A missing field keeps the global value, else
the default: on, with every event.

## Commands

| Command | What it does |
|---|---|
| `jonggrang notify test` | sends one sample through every channel, whatever the config says, and prints what each did |
| `jonggrang notify show` | prints the settings in effect and the OS channel |
| `jonggrang doctor` | the `notifications` line says whether they are on and which OS channel is used |

Each notification the board sends is logged as a `notify.sent` event, with
the result per channel: `jonggrang events | grep notify.sent`.

## Program status (OSC 7501)

Any program running in a candi pane can tell candi what it is doing with
OSC 7501, the open "Program Status Protocol" from the Rex terminal
([spec](https://www.superlogical.com/rex/docs/build/program-status)). TUI
toolkits such as Bubble Tea and Ratatui and terminals such as Kitty already
speak it. candi shows these statuses the way it shows its own agents'.

**What a program sends.** One escape sequence per status, ended by ST
(`ESC \`) or BEL:

```
ESC ] 7501 ; state=<state>[:kind=<kind>][:app=<name>][:progress=<0-100>][:id=<a/b>][:msg=<base64>][:title=<base64>] ST
```

- `state`: `idle`, `working` (with an optional `progress`), `blocked` (with
  an optional `kind`: `permission`, `question` or `auth`), `done`, `error`
  (`failed` is accepted as the same), or `clear`, which removes the record
  and all its children.
- `id` addresses one record. No id is the root record; children use
  slash-separated names such as `build/test`. A program can report several
  jobs at once this way.
- `msg` and `title` are UTF-8 text, base64 encoded.
- `ESC ] 7501 ; ? ST` asks whether the terminal supports the protocol. candi
  answers `ESC ] 7501 ; ?:states=idle,working,done,blocked,error:kinds=permission,question,auth`
  with the same terminator.

**What candi shows.** The pane's most urgent record (blocked, then error,
working, done, idle) drives its agent state, in the tab bar and the sidebar:
working shows the working spinner, blocked shows "needs you", done and error
show the finished badge until you look at the pane. The `app` name labels the
pane when it is a known agent. Every record, with its progress and message,
is readable through the socket API
([agent-control.md](agent-control.md#program-status-osc-7501)).

**Notifications.** blocked raises the "needs attention" toast and done
raises "finished" (error says "failed"). The toast names the record's `app`
and carries its message, and a blocked toast adds its kind, for example
`cargo needs attention (permission): allow rm?` or `cargo finished: built ok`.
A program a candi agent hook already reports keeps the agent's toast. They go
through the same toast, sound and terminal notification path and the same
`[ui.toast]` and sound settings as agent states. Sending the same status
again changes nothing, so it does not notify twice.

**Lifetimes.** working, blocked and idle records end when the program exits
or when the shell prints its next prompt (OSC 133 A). done and error records
stay until you see the pane (it is visible in the active tab).

**Precedence.** candi's agent hooks win: when an agent reports its state
through candi's hooks (as jonggrang's agents do) and also sends OSC 7501, the
hook state decides the pane. OSC 7501 beats candi's screen-based detection.

**Limits.** A sequence longer than 4096 bytes, an unknown state or kind, a
progress outside 0 to 100, a malformed id (empty segments, characters other
than letters, digits, `-`, `_`, `.`, deeper than 8 levels or longer than 128
bytes), an `app` longer than 64 bytes, or a `msg`/`title` that is not valid
base64 of UTF-8 text without control characters (at most 512 characters) is
ignored as a whole. A pane keeps at most 256 records; reports for new ids
beyond that are dropped. Unknown keys are ignored, for later versions of the
protocol.

## For other features

A feature that wants a notification emits a ledger event. The board maps
these kinds:

| Event kind | Data |
|---|---|
| `task.review` | none needed. The task id is the subject |
| `task.rejected` | `rejected_by`, `reason` |
| `ci.failed` | `workflow`, `branch`, `run` |
| `agent.stuck` | `reason`. The agent and the task id are the subject |

Keep log text out of the data. The mapping is in
`crates/jg-cli/src/notify.rs`.

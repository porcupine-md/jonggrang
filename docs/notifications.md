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

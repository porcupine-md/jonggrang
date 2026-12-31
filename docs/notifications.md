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

## Webhook

An opt-in push for when you are away from the machine, for example to
wake a phone app. jonggrang POSTs one signed JSON payload to a URL you
own on each needs-you event. It is off unless you configure it, and no
third-party push service is bundled: point it at your own relay, or at
a service you choose.

### Config

Put a `webhook:` block in the `operator:` block of the global team file,
`~/.config/jonggrang/jonggrang.yaml`:

```yaml
operator:
  webhook:
    url: https://push.example.test/jonggrang   # http:// or https://
    secret_env: JG_WEBHOOK_SECRET   # or secret: "…"; at least 16 characters
    timeout: 5        # seconds per attempt, 1-120 (default 5)
    retries: 3        # attempts after the first, 0-10 (default 3)
    events: [task.blocked, task.done, task.failed, confirm.pending,
             program.blocked, program.error]   # default: all
    enabled: true     # false turns it off and keeps the block
```

A secret is required. Prefer `secret_env`, which names an environment
variable, so the secret is not in the file. Credentials in the URL are
refused. A bad block is an error for `jonggrang mcp --operator`. An
agent's MCP server prints a warning and runs without the webhook.

`http://` is sent directly. `https://` goes through `curl`, which must be
on `PATH`. The URL and the body go to curl on its standard input, not on
its command line.

### Events

| Event | Sent by | When |
|---|---|---|
| `task.blocked` | the agent's MCP server | an agent called `task_block` |
| `task.done` | the agent's MCP server | `task_done` passed its gate (`task.status` is `done` or `approval`) |
| `task.failed` | the agent's MCP server | `task_done` failed its gate. The task went to `review` |
| `confirm.pending` | the operator server | a control-mode action waits for your confirm in candi |
| `program.blocked`, `program.error` | the operator server, while a client watches events (`events_wait`, `events/subscribe`) | a pane's program status turned blocked or error (OSC 7501 or the agent's status). Once per change per pane |

Tasks changed from the CLI (`jonggrang task …`) send nothing.

### Delivery

- The caller never waits. Each delivery runs on its own thread, and at
  most 16 run at once. Beyond that, events are dropped with a line on
  stderr.
- A 2xx reply is success. A 4xx reply other than 408 and 429 is final.
  Anything else, a timeout or a connection error is retried after 1 s,
  then 2 s, 4 s and so on, up to 60 s.
- A delivery that still fails is reported on stderr. Nothing is queued
  on disk.

### Payload

```json
{
  "version": 1,
  "id": "18f3c2a1b7e-3039-0",
  "event": "task.blocked",
  "at_ms": 1798728860569,
  "project": {"root": "/home/me/code/app", "name": "app"},
  "task": {"id": "t3", "title": "parser: emit paths", "status": "blocked"},
  "agent": "worker-1"
}
```

`confirm.pending` carries `confirm {id, tool, why, client, secs,
device?}` and `project` when known. `program.*` carries `pane`,
`workspace`, `program {state, source, app?, kind?}` and `project` when
known.

Titles, app names and clients are redacted the same way as the toasts,
cut to one line of at most 120 characters. Block reasons, messages,
program messages, gate output and tool arguments are never sent.

### Verifying the signature

Each request has these headers:

| Header | Value |
|---|---|
| `X-Jonggrang-Event` | the event |
| `X-Jonggrang-Delivery` | the payload's `id`. The same id means the same delivery retried |
| `X-Jonggrang-Timestamp` | unix seconds when this attempt was signed |
| `X-Jonggrang-Signature` | `sha256=` and the hex HMAC-SHA256 of `<timestamp>.<raw body>`, keyed with the secret |

To verify a request, recompute the HMAC over the raw body and compare it
in constant time. Reject timestamps more than a few minutes old.

```python
import hmac, hashlib, time
def ok(secret: bytes, ts: str, body: bytes, sig: str) -> bool:
    mac = hmac.new(secret, ts.encode() + b"." + body, hashlib.sha256).hexdigest()
    return hmac.compare_digest("sha256=" + mac, sig) and abs(time.time() - int(ts)) < 300
```

The API reference has the same contract in its [Webhook](api.md#webhook)
section.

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

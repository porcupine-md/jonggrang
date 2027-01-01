# Agents: prompt queue

A prompt for a busy agent waits in a queue. It is never typed while the
agent is in the middle of a turn. Every agent has its own queue. The
queue is stored in the ledger (table `prompt_queue`), so it survives
restarts of the board. The board is the process that watches the agents:
the `jonggrang status` TUI or `jonggrang watch`. It types the next prompt
once the agent is free.

The library API is `jg_core::promptq`. The operator API exposes it
separately (see [Operator API](api.md)).

## Life of a prompt

| Status | Meaning |
|---|---|
| `queued` | waiting. `enqueue` returns the prompt's `id` and its `position` in the agent's queue (1 is next) |
| `delivering` | a board claimed it and is typing it |
| `delivered` | typed into the agent's pane |
| `cancelled` | `cancel(id)` took it out before delivery |
| `dropped` | its agent was removed before the prompt was delivered |

## When a prompt is delivered

Each board round looks at the first prompt of every agent's queue. The
prompt is delivered when:

- the agent's [state](architecture.md#agent-state) is `idle` or `blocked`
  (a blocked agent waits at its prompt too, often for exactly this prompt)
  and its pane waits at the prompt, or
- the agent is `needs_input` and the prompt is flagged as an **answer**, or
- the prompt was sent with **send-now**.

An agent with no recorded state yet counts as free when its pane waits at
the prompt. A prompt is typed the way `agent_prompt` types it: with
`agent.prompt` when candi says the agent is ready. If candi's start of the
agent is stuck, the prompt is sent as raw input. An answer, or a send-now
prompt to a busy agent, is also sent as raw input, followed by Enter.

After a delivery, the agent gets no second prompt until its state has
changed. A state left over from before the delivery does not count.
Without a state change, the next prompt waits 5 seconds. So each turn
gets one prompt.

## Send now and cancel

- `send_now(id, interrupt)` moves a queued prompt to the front of its
  agent's queue. The board types it in its next round, whatever the
  agent's state. With `interrupt`, it presses esc first, the same key
  `pane_keys ["esc"]` sends. Esc stops a running turn.
- `cancel(id)` takes a queued prompt out of the queue. Once delivery has
  started, cancel and send-now are refused.

## Guarantees

- **Order**: each queue is first in, first out. Send-now prompts go first,
  in the order they were sent.
- **One delivery**: a board claims a prompt in one atomic step
  (`queued` → `delivering`) before it types anything. Two boards can never
  type the same prompt. A board can die while it types a prompt. That
  prompt stays `delivering`, and 60 seconds later the next board marks it
  `delivered` with a note. It is never typed twice. When typing fails
  before anything reached the pane, the prompt goes back to `queued` in
  its old place.
- **Redaction**: events show the prompt body redacted (secrets masked) and
  cut to 200 characters. The agent gets the full prompt as written.
- **Removal**: when an agent is removed (`agent forget`, or pruned after
  `prune_gone_after`), its queue is dropped. If the sender is an agent, it
  gets a message from `jonggrang` that names the dropped prompt.

## Events

Every change emits `agent.prompt`, with the agent as the event's agent
and `data`:

| Key | Value |
|---|---|
| `id` | the prompt's id |
| `status` | `queued`, `delivered`, `cancelled` or `dropped` |
| `sender`, `answer`, `now` | who queued it, the answer flag, whether it was sent with send-now |
| `body` | the redacted preview |
| `position` | `queued` only: its place in the queue |
| `via` | `delivered` only: `agent.prompt`, `typed` or `typed (launch pending)` |
| `uncertain` | `delivered` after a board died while it typed the prompt |

The board's log line for each delivery reads
`delivered queued prompt #N to <agent>`.

## What an agent waits on (`needs_input`)

While an agent's [state](architecture.md#agent-state) is `needs_input`,
`team_status` (and each agent's `agent.state` event, in `detail`) tells a
client what the question is and how to answer it:

| Key | Value |
|---|---|
| `kind` | `permission` (a tool permission prompt), `question` (a free-form question, an MCP elicitation, a turn that ended on `?`, a startup dialog other than trust) or `trust_folder` (Claude Code's "Do you trust the files in this folder?" at startup) |
| `text` | the question (redacted, at most 600 characters) |
| `tool`, `target` | for a permission prompt: the tool (`Bash`, `Edit` …) and what it acts on (the command's first line, or the file path; redacted, at most 200 characters). They come from the agent's last `PreToolUse`, which Claude Code runs just before it asks. `null` when unknown |
| `options` | `[{key, label}]`: the answers the prompt offers, as its rows show them (Claude Code's Bash prompt: `1` Yes, `2` Yes and don't ask again …, `3` Yes and switch to auto mode, `4` No …). Empty for a free-form question |
| `options_source` | `pane` (read from the agent's pane) or `fallback` (the harness's usual keys: Claude Code's `1`/`2`/`3`, until the pane has been read) |
| `dialog` | `trust`, `bypass` or `mcp` for a startup dialog found on the pane, else `null` |
| `pending` | for a permission prompt whose tool calls the hooks name (`tool_use_id`): how many calls wait on an answer, at least 1 (parallel tool calls stack their prompts; the harness shows one at a time). Absent otherwise. Carried in the `agent.state` event's `detail` |
| `answer_keys` | deprecated: the keys of `options`, for older clients |

To answer, type an option's `key` into the agent
(`agent_prompt {answer: true}` or the pane's keys).

How it is filled in:

- The harness hook (Claude Code's `Notification`) reports the permission
  prompt with the fallback keys and the pending tool call.
- Each board round reads the pane of every agent that waits on a
  question, that no hook has reported yet, or whose terminal is not busy.
  The numbered menu nearest the bottom of the pane gives `options`, a row
  wrapped over several lines read as one, the `❯` cursor ignored. The
  state then changes again with `options_source: "pane"`: a client sees
  the fallback first and the pane's options a round later.
- A blocking startup dialog comes before any hook: the board finds it on
  the pane (its menu must be the last thing there, below it at most a key
  hint) and reports `needs_input` with `kind: "trust_folder"` (or
  `question`) and `dialog`. Once the dialog is gone, the agent is `idle`
  again. A state the hooks reported in the last 20 seconds is never
  replaced by a dialog on screen.
- A stalled agent: `working` with no hook activity for 20 seconds (a
  prompt whose notification never came). The board reads its pane, at
  most once per agent every 10 seconds; a permission prompt or question
  at the bottom of the pane (a numbered menu from `1.` with the `❯`
  cursor on a row, a question ending in `?` just above it, below it only
  a key hint) makes it `needs_input` with `options_source: "pane"`. Output
  that merely contains a numbered list does not count.

### Stacked prompts (parallel tool calls)

A Claude turn can make several tool calls at once. Each runs its
`PreToolUse` hook, and each call that needs permission gets its own
prompt, shown one after the other. When the hook payloads name their call
(`tool_use_id`; Claude Code and Codex send it, Pi sends `tool_call_id`),
the ledger keeps the calls in flight and:

- a permission prompt waits on the calls that started at most 10 seconds
  before it (and on those it already waited on): `pending` counts them,
  `tool` and `target` name the oldest one whose tool the notification
  names;
- another call's `PreToolUse` while the prompt waits does not answer it:
  it is one more pending prompt;
- a waited-on call's `PostToolUse` (its prompt was answered and it ran)
  takes one off, with `tool`/`target` moving to the next one; the last one
  ends the prompt (`working`). A call's own `PreToolUse` again, a new
  prompt, a `Stop` or a restart end it at once;
- a `PostToolUse` of a call the prompt does not wait on changes nothing;
- the board reads the pane of an agent waiting on such a prompt: no
  prompt on screen any more means it was answered (`working`), once the
  prompt is 20 seconds old.

Without call ids every tool hook answers a pending prompt, as before.

### What `--ask` agents still ask about

An agent started by `jonggrang up --ask` shows a permission prompt (a
`needs_input` of kind `permission`) for every Bash command (Claude Code:
`rm -rf` included, its own read-only commands such as `ls` or `date` and
`jonggrang skill` excepted), edits outside the project, other MCP servers'
tools and anything else its harness asks about. Claude runs in its
`default` permission mode, not `acceptEdits`, which would approve `mkdir`
or `rm -rf` in the project without asking. Edits inside the project and
jonggrang's own MCP tools are pre-allowed for the run
(`ask.allow_jonggrang_tools`, default `true`; [Config](config.md#ask-mode);
why it is safe and what each harness asks:
[Security](security.md#--ask-mode)). Agents in full automation (the
default) show no permission prompts at all.

`--ask` is kept across restarts. `up` records the team's permission mode in
the ledger, and each agent's launch mode is recorded too. Every relaunch
reads those records: `agent restart` (and through it fresh_after_task,
restart_fresh_above, auto_restart_stale, the watchdog reclaim and
`agent_restart` from the lead or the operator API), `agent add` (new agents
and reused gone ones, autoscale included) and `up` restarting a team whose
session died or came back stopped. So a restarted `--ask` agent asks again,
and never comes back with bypass permissions on. A team started by an older
jonggrang has no record: an agent whose hooks last reported a permission
mode other than `bypassPermissions` is treated as `--ask` too. `jonggrang
down` forgets the team's mode, so the next `up` decides it again; `up
--yolo` drops a kept `--ask` without a `down`. After a relaunch,
`permission_mode` in `team_status` shows that launch's mode (Claude:
`default` under `--ask`, `bypassPermissions` otherwise; unknown for other
harnesses until their first hook), never the previous session's.

## Tool calls in flight

A tool call that runs for a long time (a build, a test run, a
`sleep 40`) fires no hook between its `PreToolUse` and its `PostToolUse`
(or `PostToolUseFailure`), and its pane can look quiet. The agent stays
`working` all that time, and `last_tool` names the running tool with the
`at` of its `PreToolUse`.

- The ledger tracks the calls in flight. A `PreToolUse` adds one, matched
  to its `PostToolUse` by the call id (`tool_use_id`, `tool_call_id`).
  Harnesses that send no id are matched by count: a `PostToolUse` ends
  the oldest call that has no id.
- While a call is in flight, only these end `working`: `Stop`, the
  interrupt marker (below), or a question the harness really shows (a
  permission prompt, Claude's "waiting for your input" notification,
  `needs_input`). No screen guess does: the board reports no startup
  dialog over a running call, and no quiet time moves it to `idle`.
- A new prompt (`UserPromptSubmit`), `Stop` and a session (re)start end
  every call in flight.
- The safety cap: with no hook activity for 30 minutes, a call no longer
  counts as running. The board then checks the pane: if candi does
  not report the pane busy and no prompt is on screen, the agent goes
  `idle` with `detail.text: "no hook activity"` and its calls are forgotten.
  A harness that crashed or hung mid-call never stays `working` forever.

## An interrupted turn (`agent_interrupt`, esc)

Claude Code fires no `Stop` hook when a turn is interrupted (esc, which is
what `agent_interrupt` and send-now with `interrupt` press), so no hook
would move the agent off `working`. The board reads the transcript
instead. Each round (about every half second), for every agent that is
`working` or `needs_input` on a hook's prompt (not a startup dialog), it
looks at the newest entries of the agent's session log, rereading the log
only when its size changed. When the newest user or assistant entry is the
harness's interrupt marker, the agent goes `idle` with
`detail.text: "interrupted"` and an `agent.state` event, within a board
round of the marker being written. The markers are:

| Harness | Marker |
|---|---|
| Claude Code | a user entry starting `[Request interrupted by user` (`…]`, `… for tool use]`) |
| Codex | an `event_msg` of type `turn_aborted` |
| Pi | an assistant message with `stopReason: "aborted"` |

The board never sets `idle` by mistake:

- only the newest user or assistant entry counts, so a new prompt's entry
  hides an older marker;
- a marker older than the agent's latest hook activity (a new prompt
  submitted after it, not yet in the log) changes nothing;
- an interrupt that wrote no marker, for example esc with no turn
  running, leaves the state as it is.

Harnesses without a readable log (opencode) keep their hook-reported state
until their next hook. A later Claude "waiting for your input"
notification keeps an interrupted agent `idle`.

## Activity line (`last_tool`)

Each agent's latest tool call, for a one-line "what is it doing" without
reading its transcript. `team_status` shows it as `agents[].last_tool`, and
every `agent.state` event carries it in `data.last_tool` (`null` before any
tool call):

| Key | Value |
|---|---|
| `name` | the harness's own tool name (`Edit`, `Bash`, `apply_patch`, `edit` …) |
| `input_summary` | the tool's main argument, the same summary `agent_transcript` makes: a path, the command's first line, a pattern, the files of a patch … (redacted, at most 200 bytes) |
| `at` | unix seconds of the hook that reported it |
| `added`, `removed` | lines an edit-like tool adds and removes, counted from the hook payload alone: old/new text of `Edit`, `MultiEdit` and the Pi and opencode `edit` tools (the lines both sides share are not counted), the `+`/`-` lines of an `apply_patch` / `patch`, every line of a whole-file `Write` as added (0 removed: the old file is not read). `null` for other tools |

How it is filled in:

- The universal hook records it on every `PreToolUse` and `PostToolUse`, for
  every harness whose hooks report tool calls (Claude Code and Codex send
  `tool_name`/`tool_input`, the Pi and opencode plugins `tool`/`input`).
  It is best effort: an error there never fails the hook.
- A tool call alone also emits `agent.state` (with `from` equal to
  `state`), at most one per agent per second. `team_status` always shows
  the latest call, and the next event carries it.

## Live model and permission mode

`team_status` agents and every `agent.state` event carry what the agent
runs with now, not only what it was started with:

| Key | Value |
|---|---|
| `model` | the model it runs now. Claude Code: the newest main-thread assistant turn's model id in its own transcript (`claude-opus-5-5` …), so it follows `/model`. Before the first report, and for harnesses that report none, the launch model |
| `launch_model` | the model it was started with (`up`, `agent add`, a profile); `null` for the harness default |
| `permission_mode` | the harness's permission mode as its hooks report it, named as the harness names it. Claude Code: `default`, `acceptEdits`, `plan`, `bypassPermissions` … (the hook payload's `permission_mode`). `null` when the harness sends none (Pi, Codex …) |

How it is filled in:

- The universal hook already reads the Claude transcript to measure
  context use. It keeps a byte cursor in `.jonggrang/context/<agent-id>.json`
  and reads only what was appended since the last hook, so a long session
  is never re-read. The model stays known across a compaction. A new
  transcript (a new session, `/clear`) is read from its tail again.
- A hook payload that names the model (`model`, or `model.id`) wins over
  the transcript.
- A change of either value writes the agent's state row and emits
  `agent.state` with `from` equal to `state`. An unchanged value costs one
  read.
- `context_budget` and the watchdog thresholds follow the live model's
  window (see [Context budget](config.md#context-budget) and
  [How context use is measured](teams.md#how-context-use-is-measured)). The launch id is kept for
  the window while the live model is the same family and its id tells no
  window itself: an agent started as `opus[1m]` keeps its 1M budget when
  the transcript says `claude-opus-5-5`. After `/model haiku` the budget is
  haiku's.


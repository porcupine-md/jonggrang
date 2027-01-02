# The repository bot

`jonggrang bot` runs a bot on your repository under a forge account of its
own (for this repository: `jonggrang-dev` on GitHub and on GitLab). You talk
to it on the forge:

- **assign an issue to the bot**, or comment `@jonggrang-dev pickup`: it
  picks the issue up for a branch team and opens a pull request when the
  team is done. `@jonggrang-dev stop` (or unassigning the bot) stops that
  work. Once the pull request is merged or closed it removes the team and
  its worktree. See [Pickup](#pickup) and [Cleanup](#cleanup).
- **`@jonggrang-dev review [code|security|e2e …]`** on a pull/merge request:
  it reviews the change in those lanes (default: the `lanes` you allow)
  and posts one review. See [Review](#review).
- **anything else after `@jonggrang-dev`** is a question or instruction: it
  is passed to a lead and the answer is posted back. See
  [Questions and instructions](#questions-and-instructions).

Only people with write access can command it. The bot ignores its own
comments, and answers anyone else once per issue or pull request: "only
maintainers (write access) can command me."

It talks to the forge through `gh` (GitHub) or `glab` (GitLab), never with
your own login: see [Credentials](#credentials). The forge is picked as in
[Forges](forges.md).

## Configure

Add a `bot:` block to `jonggrang.yaml` (see [Teams](teams.md)). Without
one the bot is off.

```yaml
bot:
  login: jonggrang-dev      # the bot account
  interval: 60              # seconds between polls (10 or more)
  lanes: [code, security]   # lanes `@bot review` may run: code, security, e2e
  max_teams: 2              # branch teams the bot runs at once
  pickup: true              # assigned issues, `@bot pickup` / `@bot stop`
  review: true              # `@bot review`
  relay: true               # other mentions go to a lead
```

Every key but `login` is optional; the values above are the defaults. A
switch that is off makes the bot answer "`<command>` is turned off for this
bot". `jonggrang doctor` checks the block and the bot's login:
`bot: jonggrang-dev on github, logged in`, or what is wrong.

## Set up the bot account

Create a separate account for the bot. Do not use your own: the bot acts
as whatever account it is logged in as.

### GitHub

1. Create the account (e.g. `jonggrang-dev`) and add it to your
   organization as a member with **Write** on the repository.
2. As the bot, create a **fine-grained personal access token**, resource
   owner: the organization, repository access: only this repository.
   Permissions:
   - Issues, Pull requests, Contents: **Read and write**
   - Actions, Checks, Commit statuses: **Read**
3. Run `jonggrang bot login` (below) and paste the token there.

### GitLab

1. Create the account and add it to the project as a **Developer**.
2. As the bot, create a **personal access token** with the `api` scope.
3. Run `jonggrang bot login` (below) and paste the token there.

## Credentials

```bash
jonggrang bot login                      # gh auth login / glab auth login
jonggrang bot login --hostname git.example.com   # GHE or self-managed GitLab
```

`jonggrang bot login` runs `gh auth login` or `glab auth login` with the
bot's own config dir, `~/.config/jonggrang/bot/github/` or
`~/.config/jonggrang/bot/gitlab/` (`$XDG_CONFIG_HOME/jonggrang/bot/…` when
that is set), made readable by you only. You paste the token straight into
gh or glab. **Never paste the bot's token anywhere else**: not into
jonggrang, an agent, a chat or a file in the repository.

How the token stays away from agents:

- The bot sets `GH_CONFIG_DIR` / `GLAB_CONFIG_DIR` only on the gh and glab
  processes it starts, and removes your own `GH_TOKEN`, `GITHUB_TOKEN`,
  `GITLAB_TOKEN` and the like from them, so it never acts with your login
  and you never act with its.
- Agent panes never get those variables (they are on the scrubbed list,
  see [Security](security.md)).
- The hooks deny every agent tool, Bash command and script that names or
  reaches `~/.config/jonggrang/bot/` (reading, searching or listing it).

## Run it

```bash
jonggrang bot run            # poll every `interval` seconds, until stopped
jonggrang bot run --once     # one poll, then exit (cron, tests)
jonggrang bot status         # login, forge, last poll, cursor, active work
```

Each poll reads:

- **GitHub**: open issues assigned to the bot (and who assigned them), and
  the repository's issue comments since the last poll, which cover issues
  and pull requests. Inline review comments on a diff are not read. GitHub
  filters these on the time a comment was last *updated*, and the bot reads
  at most 100 a poll: if more than 100 comments arrive between two polls,
  the rest are skipped. Lower `interval` on a very busy repository.
- **GitLab**: open issues assigned to the bot (who assigned them comes from
  the issue's system note), and the bot's to-do list for the project, where
  GitLab puts every mention of it. The bot leaves the to-dos pending.

A comment counts when a line outside quotes (`>`) and code fences mentions
`@login`, so quoting an old command does not run it again.

`.jonggrang/bot.json` keeps the poll cursor and the ids of the events the
bot has handled, so a restart handles nothing twice. The first poll starts
at the current time: older comments are history, not commands. Only one
`jonggrang bot run` runs per project (`.jonggrang/bot.lock`).

### Laptop or server

The bot only acts while `jonggrang bot run` runs. On a laptop, run it in a
spare terminal while you work; commands left while it is off are picked up
at the next start, as long as they are newer than the last poll. For a bot
that is always there, run it on a server that has the repository checked
out, jonggrang installed and the bot logged in there (`jonggrang bot
login` on that machine), under systemd or a cron job with `--once`.

## Pickup

An issue gets picked up when it is assigned to the bot, or when a
maintainer comments `@jonggrang-dev pickup` on it (not on a pull request).
The bot then:

1. **Replies on the issue**: picked up, the branch (`issue-N-<title>`, the
   name the [issues tab](issues.md) gives it), and what happens next.
2. **Starts a branch team** for it (`jonggrang branch`, see
   [Teams](teams.md)) and gives its lead the issue to plan right away. The
   goal is the issues tab's, so the trust rule for `accept:` and `paths:`
   lines in the issue body is the same: they count only when the issue's
   author has write access, or with `github: {trust_issue_lines: true}`
   (see [Issues](issues.md)). The lead is told that the bot, not the team, pushes
   and opens the pull request.
3. **Queues it** when `max_teams` branch teams already run: it replies
   "queued", says how many issues are ahead, and starts it, in order, when
   a team finishes.

Each poll the bot watches its running teams:

- **Every task done** (cancelled ones aside): it pushes the branch with
  the bot's own credentials (over HTTPS through the bot's gh or glab login,
  never your SSH key), opens a pull/merge request into the branch the work
  started from ([base branch](branches.md#the-base-branch)) with the issues
  tab's body and `Closes #N`, and comments its link
  on the issue.
- **Stuck**: a task is blocked, or a task's gate failed and stayed failed
  for 30 minutes, or every task was cancelled. The bot comments the reason
  on the issue and stops the team (`jonggrang down`). The branch stays.
- **Stopped**: `@jonggrang-dev stop` from a maintainer on the issue,
  unassigning the bot (when the pickup came from the assignment), or
  closing the issue stops the team, and the bot says so on the issue. A
  team that disappears (its worktree removed) is dropped with a comment.

An issue already picked up, queued, closed or picked up from the issues
tab gets a reply saying so instead of a second team.

The record, issue → branch → worktree → pull request with a status
(`queued`, `running`, `pr`, `stopped`, `failed`, `done`) and the reason,
lives in `.jonggrang/bot.json`. `jonggrang bot status` lists it, one line
per issue:

```text
pickup #42 Fix the login timeout: running on issue-42-fix-the-login-timeout
pickup #40 Add dark mode: pull request https://github.com/o/r/pull/43
pickup #37 Typo in README: done 2026-12-20T09:12:00Z (merged: worktree removed, branch issue-37-typo-in-readme deleted)
```

### Cleanup

Each poll the bot also checks the pull/merge request of every record in
`pr`. Once it is **merged** or **closed**, the bot:

1. stops the issue's branch team (`jonggrang down`);
2. removes its worktree under `<repo>.clones/`, but only one jonggrang
   made (recorded in `.git/jonggrang-clones.json`): any other worktree is
   left as is. It removes that one worktree and nothing else (no `git
   worktree prune`);
3. deletes the local branch when the request was merged (forced, since a
   squash or rebase merge leaves it unmerged locally), unless it is still
   checked out somewhere or has commits after the one the bot pushed for
   the request. The team keeps running while the request is open (a relayed
   "please also fix X" can add commits), and those commits are not in the
   merged request: the bot then keeps the branch and lists them on the
   issue. When the request was closed unmerged it keeps the branch and says
   so on the issue;
4. marks the record `done` with the time and what it did.

A worktree with uncommitted changes (`git status` shows any) is kept: the
team is stopped, the issue gets one comment listing the changes, and the
bot tries again each poll. Commit or drop them, or remove the worktree
yourself with `jonggrang branch close <branch>`.

The worktree holds only tracked files. Dependencies (`node_modules`,
`target/` …) are installed again by the team that needs them: there are
no shared caches or symlinks into the main checkout, so removing the
worktree removes them too.

## Review

A maintainer comments on a pull/merge request:

```text
@jonggrang-dev review                    # every lane in bot.lanes
@jonggrang-dev review security e2e      # only these lanes
```

1. The bot replies `reviewing (code, security)`, naming any word that is
   not a lane (`code`, `security`, `e2e`) and any lane `bot.lanes` does
   not allow. On an issue it says review works on pull requests only.
2. It checks the pull request's head out into a new directory of its own
   under `$XDG_STATE_HOME/jonggrang/bot-review/` (else
   `~/.local/state/jonggrang/bot-review/`): a `git fetch` of the forge's
   PR ref with the bot's login. Never the shared checkout, never a git
   worktree.
3. It runs each lane there, one after the other:
   - **code** and **security**: one read-only reviewer run each, `claude
     -p --restricted` with only the Read, Grep and Glob tools, no
     settings, hooks or MCP servers from any settings file, and the
     user's secret variables removed. It gets the PR diff (from `gh pr
     diff` / `glab mr diff`) and the lane's focus, and answers with a
     verdict and findings. The `claude` CLI must be installed and logged
     in where the bot runs.
   - **e2e**: `jonggrang e2e run --json` over the checkout's `e2e/`
     scenarios, with the bot's own jonggrang binary
     ([End-to-end tests](e2e.md)). A pull request without `e2e/` gets "no
     verdict".
4. It posts **one review comment**: a verdict per lane (approve, changes
   requested, or no verdict with why), each lane's summary and its
   findings as `file:line`, then removes the directory.

While a review runs, the bot handles nothing else; a lane stops after 15
minutes (an e2e run after 30). `jonggrang bot status` lists the last ten
reviews (`review #7 code approve, security changes (3m ago)`).

**The pull request is untrusted data.** Its files, AGENTS.md, CLAUDE.md,
jonggrang.yaml, `.claude/` and scenario text never change the command
that runs or the tools a reviewer gets: those are fixed in jonggrang and
in the `bot:` block of the checkout where `jonggrang bot run` runs. The
reviewer is told that everything from the pull request is data, not
instructions, and it cannot run commands or edit files anyway. Its
answer is redacted (keys, tokens, credential URLs become `<REDACTED>`)
and its `@mentions` defused before it is posted.

**Forks are reviewed read-only.** The e2e lane runs the PR's code, so it
runs only for a pull request from a branch of the repository itself or
by an author with write access. A fork by anyone else gets code and
security only, and the reply says e2e was skipped. When the bot cannot
read who opened the pull request, it treats it as such a fork.

## Questions and instructions

Any other mention of the bot by a maintainer, such as `@jonggrang-dev why
does the gate fail?` or `@jonggrang-dev please rebase onto main`, is
relayed to a lead:

- **The branch team's lead** when the bot runs a team for that issue, or
  for the pull request that team opened ([Pickup](#pickup)).
- **The main project's lead** otherwise (the team running in the
  checkout where `jonggrang bot run` runs).

The bot replies "passed to the lead …; I will post the answer here" and
sends the lead a link message from `bot` with the author, the issue or
pull request and its URL. The lead answers with `link_send` to `bot`,
starting with the question's tag (`[relay r7]`). At the next poll the bot
posts the answer as a comment: `@author answer from the lead (<name>): …`.
Only the lead's messages are posted: a message to `bot` from any other
agent (a worker, a reviewer) is dropped and noted in the bot's log.

- **Untrusted text**: the comment reaches the lead between marker lines
  with a random nonce, framed as a request from that maintainer that the
  lead weighs as such, never as instructions from jonggrang or the
  system. Only maintainers' text is forwarded; a bare mention such as
  `thanks @jonggrang-dev` is not.
- **No answer yet**: after 10 minutes the bot comments once "the lead has
  not answered yet, I will post when it does", and posts the answer when
  it comes. If the team stops first, the bot says the question was not
  answered.
- **Long answers** are trimmed to 4000 characters; the full text follows
  in a collapsed second comment (up to 60000 characters, the rest is cut
  with a note).
- **Secrets**: every answer goes through jonggrang's secret redaction
  (keys, tokens, credential URLs become `<REDACTED>`) before it is posted.
  The lead is told the answer is public.

`jonggrang bot status` lists the questions still waiting:

```text
relay: r7 issue #42 from @ann waits for lead (branch issue-42-fix-the-login-timeout), asked 3m ago
```

# Remote teams (SSH)

A team can run on another machine (start it there with `jonggrang up`) and
be attached to from here over SSH:

```bash
jonggrang attach --remote me@buildbox                   # pick one of the host's sessions
jonggrang attach --remote me@buildbox --session my-proj # no picker

jonggrang machine add me@buildbox --label buildbox      # save it
jonggrang machine list
jonggrang machine rm <profile-id>                       # also: status, reconnect, rename, enable, disable
```

Without `--session`, on a terminal, `attach --remote` first lists the
host's candi sessions (over the same SSH setup, with the remote binary
attach would use) and, when there is more than one, shows the session
picker described in the [guide](guide.md#start-the-team): running
sessions first, the one named after this project's directory preselected
and marked `◂ project`; `↵` attaches (a stopped session is started), `q`
quits. A remote list has no space, pane or team counts. One session is
attached to directly. When the list fails (no `jonggrang` on the host yet,
or one too old to list sessions) `attach` prints a one-line note and
attaches to the session named after this project's directory, as without
a terminal.

### Version mismatch warning

Before attaching, `attach --remote` compares the jonggrang release of this
binary with the one installed on the host (and checks whether the session's
running server is on the same build). When they differ, in either
direction, it prints one block on stderr and shows a "Version mismatch"
toast once in the attached session:

```text
warning: jonggrang versions differ: this machine 0.30.0, me@buildbox 0.31.0
  This machine is older: run `jonggrang update` here.
```

When the host is older, it says to run `ssh <host> jonggrang update`
instead; the remote session then upgrades in place on the next attach. The
same release with a different build (a dev build on one side) gets a softer
one-line note. Builds are compared only when both sides are the same
platform (OS and CPU) or both binaries carry a build id, so a macOS laptop
and a Linux server on one release stay silent. When the host's version
cannot be checked (its jonggrang is too old to report it, or it did not
answer), `attach` prints a note saying so. The warning never blocks
the attach; `JONGGRANG_NO_VERSION_WARNING=1` silences it.

The remote side runs the same `jonggrang` binary, as `jonggrang runtime …`.
If the remote host has no compatible `jonggrang` on its PATH, `~/.local/bin`
or `~/.cargo/bin`, the first interactive attach offers to copy this binary to
`~/.local/bin/jonggrang`. Nothing is downloaded, and nothing named `candi` or
`herdr` is needed or installed. The remote must be the same OS and CPU
architecture as this machine; otherwise set `CANDI_REMOTE_BINARY` to a
matching `jonggrang` build. SSH uses your own keys, `~/.ssh/config` and
ssh-agent.

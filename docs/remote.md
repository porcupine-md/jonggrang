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

Killed by SIGTERM, SIGHUP (its terminal window closed) or SIGINT,
`attach --remote` passes the signal to its client, which restores the
terminal like a detach does; the SSH bridge is cleaned up, the remote
session keeps running and `attach` exits with 128+signal (143, 129, 130).
A local `jonggrang attach` does the same.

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

### Dropping files and pasting images

In `attach --remote` the panes run on the host, so a local file path means
nothing to them. Two bridges move the bytes over the attach's own SSH
connection:

**Drop a file.** Drag one or more files from Finder (or your file manager)
onto the terminal. The terminal sends their local paths as a bracketed
paste; when that paste holds nothing but absolute paths of existing local
files, each file is uploaded to a private directory on the host
(`$XDG_RUNTIME_DIR/jonggrang-drop-<uid>/`, else `/tmp/…`; the directory is
mode 700, the files 600) and the pane gets the host paths instead, quoted
the way the terminal quoted them. Files there older than a day are deleted
on the next drop. Terminals that paste dropped paths write them in one of
four forms, all understood: backslash-escaped (iTerm2, Terminal.app,
Ghostty, WezTerm's default), single-quoted (GNOME Terminal and other VTE
terminals), double-quoted (Windows Terminal) or as `file://` URIs. The
e2e scenarios drop escaped and single-quoted paths; unit tests cover all four.

Limits: at most 32 files, 50 MiB each, 30 seconds for the whole drop. Over
a limit, on an upload error, or when the paste is anything else (text, a
relative or missing path), the original paste reaches the pane unchanged,
and a toast says why when the paste named local files.

**Paste an image.** With an image on this machine's clipboard (a
screenshot), press Ctrl+V in the remote pane, or ⌘V / your terminal's paste
key (it sends an empty bracketed paste when the clipboard holds no text).
The client reads the image (macOS pasteboard; `wl-paste` on Wayland,
`xclip` on X11; PowerShell under WSL), sends it to the host, which stores it
as `$TMPDIR/candi-clipboard-images-<uid>/client-…-clipboard-….png` (dir
700, file 600) and pastes that path into the pane, so an agent such as
Claude Code can read it. Images up to 16 MiB; the staged files are removed
when this client disconnects, and any left older than 24 hours are removed
at the next paste. When the clipboard has no image, Ctrl+V reaches the pane
as a normal Ctrl+V. Rebind or disable the key in candi's config:
`remote_image_paste = "ctrl+v"` under `[keys]` (empty disables it).

To try both: `jonggrang attach --remote me@buildbox`, then in a pane's
shell type `ls -l ` and drop a file onto the terminal: the line shows a
path under `jonggrang-drop-…`; press Enter to see it on the host. Take a
screenshot to the clipboard, type `file `, press Ctrl+V, Enter: `PNG image
data`. Both are covered by the `remote-drop` and `remote-image-paste`
[e2e scenarios](e2e.md).

# Updating jonggrang

`jonggrang` is one binary (candi is built in). `jonggrang update` replaces it
with a GitHub release of `porcupine-md/jonggrang`.

```sh
jonggrang update --check          # exit 0: up to date, 10: an update exists
jonggrang update                  # latest release; asks before replacing
jonggrang update --yes            # same, without asking (scripts, CI)
jonggrang update --version v0.30.0  # exactly this release; may downgrade
jonggrang update --channel beta   # follow prereleases too; remembered
jonggrang update --channel stable # back to full releases only; remembered
```

## Roll back

`--version` installs one exact release. An older one is a rollback.

```sh
jonggrang update --version v0.30.0
```

On a downgrade it asks `Downgrade <path> from 0.31.5 to 0.30.0? [y/N]`.
Pass `--yes` to skip the question. The checksum check and the Homebrew
guard apply as for any update.

`install.sh` takes the same pin:

```sh
curl -fsSL https://jonggrang.dev/install.sh \
  | JONGGRANG_VERSION=v0.30.0 sh
```

## Channels

| Channel | Installs |
|---|---|
| `stable` (default) | the latest full release |
| `beta` | the newest release, prereleases included |

- `--channel` is saved in `~/.config/jonggrang/update-channel`
  (`$XDG_CONFIG_HOME/jonggrang/update-channel` when that is set).
  A plain `jonggrang update` keeps using it.
- `--check --channel beta` only looks. It does not save the channel.
- `beta` reads the release list from the GitHub API.
  `JONGGRANG_RELEASES_URL` replaces that URL, for a mirror or a test.
- Going back to `stable` never downgrades. If you run a prerelease newer
  than the latest stable release, `update` says you are up to date. Use
  `--version` to go back to a stable release.
- `--json` output has a `channel` field.

## What it does

1. Finds the latest release. On `stable`: the GitHub API
   (`releases/latest`, `tag_name`), else the `/releases/latest` redirect.
   On `beta`: the newest tag in the GitHub release list, drafts skipped.
   It never installs an older version unless you name one with `--version`.
2. Downloads the asset for this machine and `SHA256SUMS`, and checks the
   tarball's sha256. A missing entry or a mismatch stops the update; nothing
   is replaced.
3. Extracts `jonggrang`, writes it next to the running executable (symlinks
   resolved) under a temp name, makes it mode 0755 and renames it over the
   old file. A process still running the old binary keeps going.
4. Prints `old → new`.

Assets (the release contract shared with `install.sh`):

| OS / arch | asset |
|---|---|
| Linux x86_64 | `jonggrang-linux-x86_64.tar.gz` |
| Linux aarch64 | `jonggrang-linux-aarch64.tar.gz` |
| macOS x86_64 | `jonggrang-macos-x86_64.tar.gz` |
| macOS Apple silicon | `jonggrang-macos-arm64.tar.gz` |

Each tarball holds one file, `jonggrang`, at its root. Releases v0.19.x and
v0.20.x are the old JavaScript line and have no such assets.

## After an update

- Running agents move onto the new binary on their own. The board notices
  that an agent's `jonggrang mcp` runs a replaced binary and restarts an idle
  worker or reviewer (same id, name and task). A busy agent is restarted
  once its task leaves its hands. The lead is never restarted: it gets a
  message saying how to reconnect its own server. `auto_restart_stale: false`
  in the team file turns this off.
- A busy agent can still finish its task before that restart, when the
  installed binary is the same build or a newer one. Its `task_done` then
  runs the gate and commits as usual, with a warning on top. The server
  runs `<installed binary> --version` and compares that binary's version
  and commit with its own:

  | Installed binary | `task_done` |
  |---|---|
  | a newer release | runs |
  | an older release | refused |
  | same release, same commit | runs |
  | same release, a later commit of the same history (`git merge-base --is-ancestor <running> <installed>` in the project) | runs |
  | same release, an older commit or one on another branch | refused |
  | same release, a commit this project's git does not know (another project's build) | refused |
  | same release, one side a release build without a commit | compared against the tag `v<version>` the same way |
  | same release, both release builds | runs |
  | no `jonggrang X.Y.Z` version line | refused |

  Uncommitted changes (`-dirty`) cannot be compared: the warning names
  them, but they do not decide. Every tool result of a stale server starts
  with `⚠ jonggrang was reinstalled after this agent started`.
  `allow_stale: true` on `task_done` runs it anyway.
- `jonggrang --version` names the commit a build from a git checkout was
  made from, with `-dirty` when tracked files differed from it:
  `jonggrang 0.37.0 (7ae67865…-dirty, candi 0.9.5)`. A release tarball or
  Homebrew build has no commit: `jonggrang 0.37.0 (candi 0.9.5)`. The dirty
  flag is taken when HEAD or the git index last changed, not on every file
  edit.
- The board (`jonggrang board`) and `jonggrang watch` restart themselves on
  the new binary, in the same pane, with the same arguments, a round or two
  after the file is replaced (about 2 s with the default `--interval 2`).
  Between rounds each compares the file it runs with the file at the path it
  was started from. That path is argv[0], looked up in `PATH` when the board
  was started as plain `jonggrang`. Symlinks are kept, so a `brew upgrade`
  that repoints `bin/jonggrang` counts. `$JONGGRANG_BIN` is not used. The
  board re-execs that path once per new build. A failed exec is retried up to
  3 times, 30 s apart. After that the header says
  "jonggrang was updated — press R to restart the board", and `R` restarts
  the board by hand. With `auto_restart_stale: false` the board only shows
  that notice. A board started before 0.30 cannot restart itself: restart
  it once by hand. Each start logs a `board.self_watch` event with the
  watched path and both file stamps (`jonggrang events`); a restart logs
  `board.reexec`.
- A running candi session upgrades in place on the next `jonggrang up` or
  attach, and keeps its panes.

## Homebrew installs

Homebrew owns a binary it installed. `jonggrang update` does not replace it.

```sh
brew upgrade jonggrang
```

`jonggrang update` checks where the running binary really lives (symlinks
resolved). If that path is inside a Homebrew Cellar (`…/Cellar/jonggrang/…`
under any prefix), it:

- prints that Homebrew installed it and to run `brew upgrade jonggrang`,
- downloads nothing and exits 0.

This holds for `--check`, `--yes`, `--version` and `--force` too. With
`--json` it prints `"installed_by": "homebrew"` and `"updated": false`.

| Prefix | Cellar path |
|---|---|
| macOS Apple silicon | `/opt/homebrew/Cellar/jonggrang/` |
| macOS Intel | `/usr/local/Cellar/jonggrang/` |
| Linux | `/home/linuxbrew/.linuxbrew/Cellar/jonggrang/` |

## When it refuses

- **Not writable**: if the binary's directory is not yours (say
  `/usr/local/bin`, owned by root), `update` does not use sudo. Reinstall
  into a directory you own instead:

  ```sh
  curl -fsSL https://jonggrang.dev/install.sh \
    | JONGGRANG_INSTALL_DIR="$HOME/.local/bin" sh
  ```

- **Cargo build**: a binary under a cargo `target/` dir is a dev build; `update`
  leaves it alone unless you pass `--force`.
- **No terminal**: without a terminal to answer the question, pass `--yes`.
- **Other platforms**: there is no release build for them; build from source
  with `scripts/install.sh`.

## Mirrors and tests

`JONGGRANG_DOWNLOAD_BASE` replaces
`https://github.com/porcupine-md/jonggrang/releases`. It uses the same layout,
`<base>/latest/download/<asset>` and `<base>/download/vX.Y.Z/<asset>`, and works
with `install.sh` too. With a mirror, the GitHub API is not used. An http(s)
mirror can answer `<base>/latest` with a redirect to `…/tag/vX.Y.Z`; otherwise
(for example a `file://` directory) the latest asset is downloaded, verified,
and asked for its version (`jonggrang --version`).

`update` needs `curl` and `tar`, which Linux and macOS ship.

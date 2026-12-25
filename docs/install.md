# Installing jonggrang

Linux and macOS, x86_64 and arm64. No sudo. Windows is not supported yet.

```bash
curl -fsSL https://jonggrang.dev/install.sh | sh
```

`jonggrang.dev/install.sh` redirects to [`install.sh`](../install.sh) in this
repository. If the redirect is down, use the file directly:

```bash
curl -fsSL https://raw.githubusercontent.com/porcupine-md/jonggrang/main/install.sh | sh
```

Or install with [Homebrew](#homebrew):

```bash
brew install porcupine-md/tap/jonggrang
```

The installer:

1. downloads the release binary for your platform from
   [GitHub releases](https://github.com/porcupine-md/jonggrang/releases)
2. checks it against the release's `SHA256SUMS` and refuses to install on a
   mismatch
3. puts it in `~/.local/bin/jonggrang`

candi, the terminal workspace, is built into that binary. There is no
separate candi install.

## Homebrew

macOS and Linux, x86_64 and arm64. The formula lives in the tap
[porcupine-md/homebrew-tap](https://github.com/porcupine-md/homebrew-tap).
It installs the same release binary as the installer.

| Task | Command |
|---|---|
| install | `brew install porcupine-md/tap/jonggrang` |
| upgrade | `brew upgrade jonggrang` |
| uninstall | `brew uninstall jonggrang` |
| remove the tap | `brew untap porcupine-md/tap` |

Upgrade a Homebrew install with `brew upgrade jonggrang`. Run on a Homebrew
install, `jonggrang update` downloads nothing. It tells you to run
`brew upgrade jonggrang`. See [Updating](update.md).

Install with one method only. If both are present, the one first on `PATH`
runs. Remove the other copy, for example `rm ~/.local/bin/jonggrang`.

## Installer options

Set these in the environment of `sh`:

| Variable | What it does |
|---|---|
| `JONGGRANG_VERSION` | release tag to install, e.g. `v0.30.0`. Default: the latest |
| `JONGGRANG_INSTALL_DIR` | where to put the binary. Default: `~/.local/bin` |
| `JONGGRANG_DOWNLOAD_BASE` | releases base URL, for a mirror. See [Updating](update.md#mirrors-and-tests) |
| `JONGGRANG_NO_ONBOARD=1` | do not offer to run `jonggrang onboard` afterwards |

```bash
# pin a version
curl -fsSL https://jonggrang.dev/install.sh | JONGGRANG_VERSION=v0.30.0 sh
# install somewhere else
curl -fsSL https://jonggrang.dev/install.sh | JONGGRANG_INSTALL_DIR=~/bin sh
```

Put the install directory on `PATH`. The installer tells you when it is not.
Agent hooks call `jonggrang` by name, so they need it there.

## Onboarding after install

On a terminal the installer asks `Run onboarding now? [Y/n]`. This also
works under `curl | sh`: the answer is read from your terminal. Yes runs
`jonggrang onboard` ([Onboarding](onboarding.md)). Without a terminal, or
with `JONGGRANG_NO_ONBOARD=1`, it only prints `Next: jonggrang onboard`.

## macOS

macOS binaries are signed with a Developer ID and notarized.

Versions 0.30.x to 0.31.2 shipped unsigned. If Gatekeeper blocks one of
those, for example after a browser download, run this once:

```bash
xattr -d com.apple.quarantine ~/.local/bin/jonggrang
```

Details: [Releasing](release.md#old-unsigned-versions-030x0312).

## From source

Needs Rust `cargo`. In a checkout:

```bash
scripts/install.sh                    # builds --release, installs ~/.local/bin/jonggrang
PREFIX=/usr/local scripts/install.sh  # installs /usr/local/bin/jonggrang
```

`PREFIX` defaults to `~/.local`. The script copies the binary into
`$PREFIX/bin` atomically.

## Harness CLIs

A team also needs the CLI of each harness it uses on `PATH`: `claude`, `pi`,
`codex` or `opencode`. See [Harnesses](teams.md#harnesses).

## Check the install

| Command | What it shows |
|---|---|
| `jonggrang --version` | `jonggrang X (candi Y)` |
| `jonggrang onboard` | the setup wizard: checks the machine, shows install commands for missing harnesses, sets up the team, candi integrations and preferences |
| `jonggrang doctor` | versions, candi, agent CLIs, hooks, database, stuck leases, disk space ([details](commands.md#doctor)). `--report` prints a block to paste into a bug report. |

## Update

`jonggrang update` replaces the binary with the latest release. See
[Updating](update.md). On a Homebrew install, run `brew upgrade jonggrang`
instead.

## Coming from the npm version (0.20 and older)

From 0.30.0 jonggrang is one Rust binary with the terminal workspace built
in. The JavaScript/npm line, up to 0.20.2 and also shipped as a Docker
image, is no longer developed. To move over:

1. Uninstall the global npm package: `npm uninstall -g <package>`. Then the
   old `jonggrang` is not found first on `PATH`.
2. Install the new binary as shown above.
3. Run `jonggrang up` in each project to set up the new `.jonggrang/`
   state. `up --no-start` sets it up without starting the team.

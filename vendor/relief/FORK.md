# relief — jonggrang's fork of druk

This directory is a fork of **druk** (<https://github.com/letstri/druk>), a terminal
code editor by Valerii Strilets, imported as a squashed git subtree from upstream commit
`ce65de3` (version 1.40.1). Upstream is archived and no longer maintained; this copy is
maintained here as part of jonggrang, where it serves as the session's file manager
(`jonggrang files`, the `files` tab of `jonggrang up`, `f`/`D` on the board).

It is **renamed to relief** so it can never collide with an upstream druk installed on the
same machine (the same treatment candi got as a fork of herdr). relief is not affiliated
with or endorsed by the druk project; all credit for the original design and implementation
belongs to its author.

License: MIT, unchanged — see `LICENSE` (Valerii Strilets) and `THIRD_PARTY_NOTICES.md`.

## Rename (isolation from an installed druk)

| upstream druk                               | relief                                          |
| ------------------------------------------- | ----------------------------------------------- |
| binary `druk` (`dist/<target>/druk`)        | `relief` (`dist/<target>/relief`)               |
| `$XDG_CONFIG_HOME/druk/` (config.json, review.json, sessions, extensions/) | `$XDG_CONFIG_HOME/relief/` |
| `$XDG_STATE_HOME/druk/druk.log`             | `$XDG_STATE_HOME/relief/relief.log`             |
| `$XDG_DATA_HOME/druk/` (language servers)   | `$XDG_DATA_HOME/relief/`                        |
| `$XDG_CACHE_HOME/druk/` (market cache, native assets) | `$XDG_CACHE_HOME/relief/`             |
| `<project>/.druk/` (project settings)       | `<project>/.relief/`                            |
| `DRUK_*` environment variables              | `RELIEF_*` (`RELIEF_ROOT`, `RELIEF_OS_APPEARANCE`, `RELIEF_BROWSER`, `RELIEF_GH`, `RELIEF_CLIPBOARD`, `RELIEF_KITTY_IMAGES`, `RELIEF_ICON_FALLBACK`, `RELIEF_PROGRESS`, `RELIEF_TITLE`, `RELIEF_CPU_BASELINE`, `RELIEF_TEST_*`, …) |
| terminal title `… — druk`, help, welcome, update banner, status text | say `relief` |
| `druk --version` → `1.40.1`                 | `relief --version` → `relief 1.40.1+jg`         |
| `druk://` internal page paths               | `relief://`                                     |

No code reads `DRUK_*`; `src/index.tsx` also deletes any inherited `DRUK_*` at startup, so
it does not reach the processes relief starts. Nothing reads or writes `~/.druk`,
`~/.config/druk`, `~/.local/state/druk` or `~/.local/share/druk`.

Kept on purpose:

- The extension market still fetches its catalog read-only from
  `https://raw.githubusercontent.com/letstri/druk/main/extensions/`; installed extensions go
  to relief's own config dir. The theme highlight groups (`druk.diff.added`,
  `druk.problem.*`, …) keep their names: they are part of the extension manifest format the
  market's extensions use.
- The (off by default) update check still asks npm for upstream `druk`'s latest version.
- Links to the upstream repository and `druk.sh` in docs and in `web/` (the upstream site,
  left untouched, not built or shipped).

## Changes from upstream

Every change is marked in the source with a `jonggrang fork:` comment.

- The rename above (mechanical; internal identifiers renamed along with the strings).
- `src/core/config.ts` — `checkUpdates` and `extensionUpdates` default to `false`: no
  background calls to the npm registry or the extension market. Both can still be turned on
  in settings; the Extensions panel still fetches the catalog when opened.
- `src/index.tsx`, `src/core/cli.ts` — `relief update` no longer reinstalls the upstream
  release; it prints that relief is updated with jonggrang. `--version` prints
  `relief <version>+jg`.
- `src/index.tsx` — `RELIEF_ROOT=<abs dir>`: when the file being opened lies inside it, the
  tree is rooted there instead of at the file's directory (jonggrang opens task files this
  way).
- No publishing: `scripts/release.ts --publish` refuses (nothing may reach npm under any
  name); the `release`, `formula` and `packages` package.json scripts are removed (the
  scripts stay, their tests still stage archives into temp dirs);
  `.github/workflows/release.yml` is deleted; `install` refuses to download (no hosted relief
  releases) and only installs a local `--binary`, by default into `~/.relief/bin`.
- `test/setup.ts` also points `XDG_STATE_HOME` at a temp dir, so the suite never writes the
  real log.
- `test/upgrade.test.ts`, `test/settings-view.test.tsx`, `test/update-banner.test.tsx`,
  `test/cli.test.ts` — follow the new defaults and version string.

Known test failures that predate the fork on this machine (environment, not code):
`install.test.ts` (replaces a running binary), `lsp.test.ts` (needs `node`),
`tree-scroll.test.tsx` (one scroll restore); `goto.test.tsx` is timing-sensitive under load.

## Building

```bash
cd vendor/relief && bun install && bun run build    # -> vendor/relief/dist/<target>/relief
```

`scripts/install.sh` at the repository root does this and copies the binary to
`target/relief/relief` and then to `$PREFIX/bin/relief`.

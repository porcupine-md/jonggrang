# druk — jonggrang fork

This directory is a fork of **druk** (<https://github.com/letstri/druk>), a terminal
code editor by Valerii Strilets, imported as a squashed git subtree from upstream commit
`ce65de3` (version 1.40.1). Upstream is archived and no longer maintained; this copy is
maintained here as part of jonggrang, where it serves as the session's file manager
(`jonggrang files`, the `files` tab of `jonggrang up`, `f`/`D` on the board).

License: MIT, unchanged — see `LICENSE` and `THIRD_PARTY_NOTICES.md`. The name `druk` and its
config directory (`~/.config/druk`) are kept.

## Changes from upstream

Every change is marked in the source with a `jonggrang fork:` comment.

- `src/core/config.ts` — `checkUpdates` and `extensionUpdates` default to `false`: no
  background calls to the npm registry or the extension market. Both can still be turned on
  in settings; the Extensions panel still fetches the catalog when opened.
- `src/index.tsx`, `src/core/cli.ts` — `druk update` no longer reinstalls the upstream
  release; it prints that this druk is updated with jonggrang.
- `src/index.tsx` — `DRUK_ROOT=<abs dir>`: when the file being opened lies inside it, the tree
  is rooted there instead of at the file's directory (jonggrang opens task files this way).
- `test/upgrade.test.ts`, `test/settings-view.test.tsx`, `test/update-banner.test.tsx` —
  follow the new defaults.

Known test failures that predate the fork on this machine (environment, not code):
`install.test.ts` (replaces a running binary), `lsp.test.ts` (needs `node`),
`tree-scroll.test.tsx` (one scroll restore).

## Building

```bash
cd vendor/druk && bun install && bun run build    # -> vendor/druk/dist/<target>/druk
```

`scripts/install.sh` at the repository root does this and copies the binary to
`target/druk/druk` and then to `$PREFIX/bin/druk`.

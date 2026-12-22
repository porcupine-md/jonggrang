#!/usr/bin/env bun
import { isAbsolute, resolve, sep } from 'node:path'

import './core/assets'
import { flagOutput, resolveTarget } from './core/cli'

// jonggrang fork: relief is druk renamed so it never collides with an installed upstream druk.
// Its settings are RELIEF_* and no code reads DRUK_*; an inherited DRUK_* is also dropped here,
// so it never reaches the processes relief starts (git, language servers, shells).
for (const name of Object.keys(process.env)) {
  if (name.startsWith('DRUK_')) {
    delete process.env[name]
  }
}

// Dynamic import: bundled statically, @opentui/core runs before ./core/assets sets OTUI_ASSET_ROOT.

const flag = flagOutput(process.argv[2])
if (flag !== null) {
  process.stdout.write(flag)
  process.exit(0)
}

// Before the path handling: `update` is a command, not a directory to open.
// jonggrang fork: upstream is archived; self-update would reinstall the unmaintained original.
if (process.argv[2] === 'update') {
  process.stdout.write(
    "relief is jonggrang's fork of druk; it is updated with jonggrang\n" +
      '(re-run scripts/install.sh in the jonggrang checkout).\n'
  )
  process.exit(0)
}

const diffs = process.argv[2] === 'diffs'
const arg = process.argv[diffs ? 3 : 2]
const target = resolveTarget(arg, process.cwd())
if (!target) {
  process.stderr.write(`relief: no such file or directory: ${arg}\n`)
  process.exit(1)
}

// jonggrang fork: RELIEF_ROOT keeps the tree at the project root when a file inside it is
// opened (`jonggrang files src/a/b.rs`), instead of rooting it at the file's directory.
const forcedRoot = process.env.RELIEF_ROOT
if (target.openFile && forcedRoot && isAbsolute(forcedRoot)) {
  const root = resolve(forcedRoot)
  if (target.openFile.startsWith(`${root}${sep}`)) {
    target.rootDir = root
  }
}

const { main } = await import('./main')
await main(
  diffs ? { ...target, col: null, line: null, openFile: null } : target,
  diffs
)

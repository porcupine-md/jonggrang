#!/usr/bin/env bun
import { isAbsolute, resolve, sep } from 'node:path'

import './core/assets'
import { flagOutput, resolveTarget } from './core/cli'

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
    'This druk is a fork maintained inside jonggrang; it is updated with jonggrang\n' +
      '(re-run scripts/install.sh in the jonggrang checkout).\n'
  )
  process.exit(0)
}

const diffs = process.argv[2] === 'diffs'
const arg = process.argv[diffs ? 3 : 2]
const target = resolveTarget(arg, process.cwd())
if (!target) {
  process.stderr.write(`druk: no such file or directory: ${arg}\n`)
  process.exit(1)
}

// jonggrang fork: DRUK_ROOT keeps the tree at the project root when a file inside it is
// opened (`jonggrang files src/a/b.rs`), instead of rooting it at the file's directory.
const forcedRoot = process.env.DRUK_ROOT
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

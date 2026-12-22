import { describe, expect, test } from 'bun:test'
import { setTimeout as sleep } from 'node:timers/promises'

import { HELP } from '../src/core/cli'
import {
  changedNothing,
  detectInstall,
  runUpgrade,
  upgradeCommand,
  withSpinner,
} from '../src/core/upgrade'

const HOME = '/Users/dev'
const detect = (execPath: string, scriptPath = '') =>
  detectInstall(execPath, scriptPath, HOME)

describe('working out how relief was installed', () => {
  test('Homebrew, from either prefix', () => {
    expect(detect('/opt/homebrew/bin/relief')).toEqual({ kind: 'brew' })
    expect(detect('/usr/local/Cellar/relief/1.2.0/bin/relief')).toEqual({
      kind: 'brew',
    })
    expect(detect('/home/linuxbrew/.linuxbrew/bin/relief')).toEqual({
      kind: 'brew',
    })
  })

  test('the curl installer, which owns ~/.relief', () => {
    expect(detect(`${HOME}/.relief/bin/relief`)).toEqual({ kind: 'script' })
  })

  test('each package manager, from the path it installs into', () => {
    expect(detect(`${HOME}/Library/pnpm/relief`)).toMatchObject({
      manager: 'pnpm',
    })
    expect(detect(`${HOME}/.bun/bin/relief`)).toMatchObject({ manager: 'bun' })
    expect(detect(`${HOME}/.yarn/bin/relief`)).toMatchObject({ manager: 'yarn' })
    expect(
      detect('/usr/local/lib/node_modules/relief/bin/relief.js')
    ).toMatchObject({
      manager: 'npm',
    })
  })

  test('the shim is what names the manager, not the runtime that runs it', () => {
    const install = detect(
      '/usr/local/bin/node',
      `${HOME}/Library/pnpm/global/relief/bin/relief.mjs`
    )
    expect(install).toEqual({ kind: 'package', manager: 'pnpm' })
  })

  test('an unrecognised path assumes npm rather than refusing to help', () => {
    expect(detect('/somewhere/odd/relief')).toEqual({
      kind: 'package',
      manager: 'npm',
    })
  })
})

describe('the command each install is upgraded with', () => {
  test('brew upgrades the tap formula', () => {
    expect(upgradeCommand({ kind: 'brew' })).toBe(
      'brew upgrade letstri/tap/relief'
    )
  })

  test('the script install re-runs the installer', () => {
    expect(upgradeCommand({ kind: 'script' })).toContain('curl -fsSL')
  })

  test('a package install asks nypm, so each manager gets its own syntax', () => {
    expect(upgradeCommand({ kind: 'package', manager: 'npm' })).toBe(
      'npm install -g relief@latest'
    )
    expect(upgradeCommand({ kind: 'package', manager: 'pnpm' })).toBe(
      'pnpm add -g relief@latest'
    )
    expect(upgradeCommand({ kind: 'package', manager: 'yarn' })).toBe(
      'yarn global add relief@latest'
    )
    expect(upgradeCommand({ kind: 'package', manager: 'bun' })).toBe(
      'bun add -g relief@latest'
    )
  })

  test('every command names relief@latest, never a bare install', () => {
    for (const install of [
      { kind: 'package', manager: 'npm' },
      { kind: 'package', manager: 'pnpm' },
      { kind: 'package', manager: 'bun' },
    ] as const) {
      expect(upgradeCommand(install)).toContain('relief@latest')
    }
  })
})

describe('running it', () => {
  test('says what it detected and shows the command before running it', async () => {
    const written: string[] = []
    await runUpgrade((text) => written.push(text), {
      execPath: '/usr/bin/relief',
    })
    const output = written.join('')

    expect(output).toMatch(/Updating|Re-running|Installed by/u)
  })
})

describe('the help', () => {
  test('lists update as a command', () => {
    expect(HELP).toContain('relief update')
    // jonggrang fork: `update` only explains how this fork is updated.
    expect(HELP).toContain('(jonggrang fork)')
  })
})

describe('a system package install', () => {
  test('the packaged path is its own kind, ahead of the npm fallback', () => {
    expect(detect('/usr/bin/relief')).toEqual({ kind: 'system' })
    expect(
      detect('/usr/bin/node', '/usr/lib/node_modules/relief/bin/relief.js')
    ).toMatchObject({
      manager: 'npm',
    })
  })

  test('its command is the releases page, since nothing is safe to run', () => {
    expect(upgradeCommand({ kind: 'system' })).toContain('releases/latest')
  })

  test('update points at this architecture and spawns nothing', async () => {
    const written: string[] = []
    const code = await runUpgrade((text) => written.push(text), {
      arch: 'x64',
      execPath: '/usr/bin/relief',
    })
    const out = written.join('')
    expect(code).toBe(0)
    expect(out).toContain('system package manager')
    expect(out).toContain('amd64 .deb or x86_64 .rpm')
    expect(out).toContain('releases/latest')
    expect(out).not.toContain('$ ')
  })

  test('arm64 names its own pair', async () => {
    const written: string[] = []
    await runUpgrade((text) => written.push(text), {
      arch: 'arm64',
      execPath: '/usr/bin/relief',
    })
    expect(written.join('')).toContain('arm64 .deb or aarch64 .rpm')
  })
})

describe('the loader', () => {
  test('redraws over its own line and leaves the cursor back on', async () => {
    const written: string[] = []
    const result = await withSpinner(
      (text) => written.push(text),
      'npm install -g relief@latest',
      async () => {
        await sleep(200)
        return 'done'
      }
    )
    const output = written.join('')

    expect(result).toBe('done')
    // cursor hidden while it spins
    expect(output).toContain('\u001B[?25l')
    expect(
      written.filter((text) => text.startsWith('\r\u001B[2K')).length
    ).toBeGreaterThan(1)
    expect(output).toContain('npm install -g relief@latest')
    // and the line is left clean
    expect(output.endsWith('\r\u001B[2K\u001B[?25h')).toBe(true)
  })
})

describe('an update that changed nothing', () => {
  test('is read off what the installer and brew say, not an exit code', () => {
    expect(changedNothing('relief 1.30.3 is already installed')).toBe(true)
    expect(
      changedNothing(
        'Warning: letstri/tap/relief 1.30.3 is already installed and up-to-date.'
      )
    ).toBe(true)
    expect(changedNothing('Installing relief 1.31.0 for darwin-arm64')).toBe(
      false
    )
  })
})

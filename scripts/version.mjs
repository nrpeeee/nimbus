#!/usr/bin/env node
// Central version manager for Nimbus (desktop, Rust core, Android TV).
//
//   node scripts/version.mjs bump            increment the build number (once per build)
//   node scripts/version.mjs show            print the current version info
//   node scripts/version.mjs set 0.4.0 [channel]   change the release version/channel and
//                                            rewrite the semver in Cargo.toml, tauri.conf.json
//                                            and apps/desktop/package.json, and the version and
//                                            today's date in the Flatpak's metainfo
//
// version.json is the single source of truth:
//   version  semver of the release (what installers and the updater see)
//   build    counter that increments on every build; also the Android versionCode
//   channel  development | beta | stable
//
// The build number never touches Cargo.toml / Cargo.lock, so builds don't dirty the lockfile.
// Set NIMBUS_SKIP_BUMP=1 to make `bump` a no-op (for wrappers that invoke several builds).
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const file = join(root, 'version.json')
const SEMVER = /^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$/
const CHANNELS = ['development', 'beta', 'stable']

const load = () => JSON.parse(readFileSync(file, 'utf8'))
const save = (v) => writeFileSync(file, JSON.stringify(v, null, 2) + '\n')

function rewrite(path, pattern, replacement) {
  const full = join(root, path)
  const before = readFileSync(full, 'utf8')
  if (!pattern.test(before)) throw new Error(`${path}: version field not found`)
  const after = before.replace(pattern, replacement)
  if (after !== before) writeFileSync(full, after)
}

const [cmd, arg1, arg2] = process.argv.slice(2)
const info = load()

switch (cmd) {
  case 'bump': {
    if (process.env.NIMBUS_SKIP_BUMP === '1') {
      console.log(`[version] skip bump, build ${info.build}`)
      break
    }
    info.build += 1
    save(info)
    console.log(`[version] ${info.version} build ${info.build} (${info.channel})`)
    break
  }
  case 'set': {
    if (!arg1 || !SEMVER.test(arg1)) throw new Error('usage: version.mjs set <x.y.z> [channel]')
    if (arg2 && !CHANNELS.includes(arg2)) throw new Error(`channel must be one of ${CHANNELS.join(', ')}`)
    info.version = arg1
    if (arg2) info.channel = arg2
    save(info)
    rewrite('Cargo.toml', /(\[workspace\.package\]\s*\nversion\s*=\s*")[^"]+(")/, `$1${arg1}$2`)
    rewrite('apps/desktop/src-tauri/tauri.conf.json', /("version"\s*:\s*")[^"]+(")/, `$1${arg1}$2`)
    rewrite('apps/desktop/package.json', /("version"\s*:\s*")[^"]+(")/, `$1${arg1}$2`)
    const now = new Date()
    const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, '0')).join('-')
    rewrite(
      'packaging/flatpak/dev.nimbus.media.metainfo.xml',
      /(<release version=")[^"]+(" date=")[^"]+(")/,
      `$1${arg1}$2${today}$3`,
    )
    console.log(`[version] set ${arg1} (${info.channel}); run cargo to refresh Cargo.lock`)
    break
  }
  case 'show':
  case undefined:
    console.log(`${info.version} build ${info.build} (${info.channel})`)
    break
  default:
    throw new Error(`unknown command: ${cmd}`)
}

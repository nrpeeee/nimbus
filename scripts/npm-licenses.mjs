#!/usr/bin/env node
// Print the licences of the desktop UI's production JavaScript packages as Markdown.
// Reads `pnpm licenses list --prod --json` (run in apps/desktop) and each package's LICENSE file.
import { execFileSync } from 'node:child_process'
import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const desktop = join(dirname(fileURLToPath(import.meta.url)), '..', 'apps', 'desktop')
const json = execFileSync('pnpm', ['licenses', 'list', '--prod', '--json'], { cwd: desktop, encoding: 'utf8', shell: process.platform === 'win32' })
const byLicense = JSON.parse(json)

const licenceText = (dir) => {
  if (!dir || !existsSync(dir)) return null
  const f = readdirSync(dir).find((n) => /^(licen[cs]e|copying)(\.|$)/i.test(n))
  return f ? readFileSync(join(dir, f), 'utf8').trim() : null
}

const packages = []
for (const [license, list] of Object.entries(byLicense)) {
  for (const p of list) {
    const versions = p.versions ?? (p.version ? [p.version] : [])
    const paths = p.paths ?? (p.path ? [p.path] : [])
    packages.push({ name: p.name, versions, license, text: licenceText(paths[0]) })
  }
}
packages.sort((a, b) => a.name.localeCompare(b.name))

console.log('## JavaScript packages (desktop UI)\n')
for (const p of packages) {
  console.log(`### ${p.name} ${p.versions.join(', ')}\n\nLicence: ${p.license}\n`)
  if (p.text) console.log('```text\n' + p.text + '\n```\n')
}

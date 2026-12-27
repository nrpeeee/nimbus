#!/usr/bin/env node
// Extracts a short, plain-text, user-facing change summary for a release from CHANGELOG.md.
// Used by .github/workflows/release.yml to populate Tauri updater `latest.json` notes.
//
//   node scripts/extract-release-notes.mjs v0.6.2
//   node scripts/extract-release-notes.mjs 0.6.2 --github-output
//
// --markdown prints the whole section as written, for the GitHub release page. It fails if there is none.
import { appendFileSync, readFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'

const root = join(dirname(fileURLToPath(import.meta.url)), '..')
const changelogPath = join(root, 'CHANGELOG.md')

function stripMarkdown(line) {
  return line
    .replace(/\[([^\]]+)\]\([^)]+\)/g, '$1')
    .replace(/\*\*([^*]+)\*\*/g, '$1')
    .replace(/__([^_]+)__/g, '$1')
    .replace(/`([^`]+)`/g, '$1')
    .replace(/\s+/g, ' ')
    .trim()
}

export function extractReleaseNotes(changelog, tagOrVersion) {
  const version = String(tagOrVersion ?? '').trim().replace(/^v/, '')
  if (!version) return ''

  const lines = changelog.split(/\r?\n/)
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const headingRe = new RegExp(`^##\\s+${escaped}(?:\\s|$|\\()`)

  let inSection = false
  const bullets = []

  for (const raw of lines) {
    if (/^##\s+/.test(raw)) {
      if (inSection) break
      if (headingRe.test(raw)) inSection = true
      continue
    }
    if (!inSection) continue

    const bulletMatch = raw.match(/^\s*[-*]\s+(.+)$/)
    if (bulletMatch) {
      const clean = stripMarkdown(bulletMatch[1])
      if (clean) bullets.push(`• ${clean}`)
    }
  }

  return bullets.join('\n')
}

export function extractReleaseSection(changelog, tagOrVersion) {
  const version = String(tagOrVersion ?? '').trim().replace(/^v/, '')
  if (!version) return ''

  const lines = changelog.split(/\r?\n/)
  const escaped = version.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')
  const headingRe = new RegExp(`^##\\s+${escaped}(?:\\s|$|\\()`)
  const start = lines.findIndex((line) => headingRe.test(line))
  if (start === -1) return ''
  const end = lines.findIndex((line, i) => i > start && /^##\s+/.test(line))
  const body = lines.slice(start + 1, end === -1 ? lines.length : end).join('\n').trim()

  return body ? `## Nimbus ${lines[start].replace(/^##\s+/, '')}\n\n${body}` : ''
}

const isMain =
  Boolean(process.argv[1]) &&
  resolve(process.argv[1]).toLowerCase() === resolve(fileURLToPath(import.meta.url)).toLowerCase()
if (isMain) {
  const args = process.argv.slice(2)
  const writeGithubOutput = args.includes('--github-output')
  const tagArg = args.find((a) => !a.startsWith('--')) ?? ''
  const changelog = readFileSync(changelogPath, 'utf8')
  const markdown = args.includes('--markdown')
  const summary = markdown ? extractReleaseSection(changelog, tagArg) : extractReleaseNotes(changelog, tagArg)

  if (markdown && !summary) {
    process.stderr.write(`CHANGELOG.md has no section for "${tagArg}"\n`)
    process.exitCode = 1
  } else if (writeGithubOutput && process.env.GITHUB_OUTPUT) {
    const delimiter = 'NIMBUS_RELEASE_NOTES_EOF'
    appendFileSync(process.env.GITHUB_OUTPUT, `body<<${delimiter}\n${summary}\n${delimiter}\n`)
  } else if (summary) {
    process.stdout.write(`${summary}\n`)
  }
}

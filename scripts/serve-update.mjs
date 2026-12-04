#!/usr/bin/env node
// Tiny static server for testing the in-app updater without GitHub:
//   node scripts/serve-update.mjs <folder> [port]      (default port 8765, loopback only)
// Serves files straight from <folder> (latest.json, the installer and its .sig). See scripts/test-updater.ps1.
import http from 'node:http'
import { createReadStream, existsSync, statSync } from 'node:fs'
import { join, resolve } from 'node:path'

const dir = resolve(process.argv[2] ?? '.')
const port = Number(process.argv[3] ?? 8765)

http
  .createServer((req, res) => {
    let name
    try {
      name = decodeURIComponent((req.url ?? '').split('?')[0]).replace(/^\/+/, '')
    } catch {
      return void res.writeHead(400).end() // a stray "%" in the path
    }
    if (!name || name.includes('..') || name.includes('/') || name.includes('\\')) return void res.writeHead(400).end()
    const file = join(dir, name)
    console.log(new Date().toISOString(), req.method, req.url)
    if (!existsSync(file) || !statSync(file).isFile()) return void res.writeHead(404).end()
    res.writeHead(200, {
      'content-type': name.endsWith('.json') ? 'application/json' : 'application/octet-stream',
      'content-length': statSync(file).size,
    })
    createReadStream(file).pipe(res)
  })
  .listen(port, '127.0.0.1', () => console.log(`Serving ${dir} at http://127.0.0.1:${port}/  (Ctrl+C to stop)`))

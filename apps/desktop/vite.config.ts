import { defineConfig } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import { readFileSync } from 'node:fs'
import { execSync } from 'node:child_process'

// version.json at the repo root is the source of truth (see scripts/version.mjs).
const info = JSON.parse(readFileSync(new URL('../../version.json', import.meta.url), 'utf8'))
let commit = 'nogit'
try { commit = execSync('git rev-parse --short HEAD', { stdio: ['ignore', 'pipe', 'ignore'] }).toString().trim() } catch { /* no git or no commits yet */ }

// In the Tauri window the frontend talks to Rust over IPC. In a plain browser
// (`pnpm dev:browser`) it talks to the dev bridge (apps/dev-bridge) via /api.
export default defineConfig({
  plugins: [react(), tailwindcss()],
  clearScreen: false,
  server: {
    port: 5173,
    strictPort: true,
    proxy: { '/api': { target: 'http://127.0.0.1:5174', changeOrigin: false } },
  },
  define: {
    __NIMBUS_BUILD__: JSON.stringify(info.build),
    __NIMBUS_CHANNEL__: JSON.stringify(info.channel),
    __NIMBUS_COMMIT__: JSON.stringify(commit),
  },
  envPrefix: ['VITE_', 'TAURI_ENV_'],
  build: { target: 'es2022', outDir: 'dist', sourcemap: false },
})

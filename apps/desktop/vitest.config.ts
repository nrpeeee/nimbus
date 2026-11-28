import { defineConfig } from 'vitest/config'

// Kept apart from vite.config.ts so the app build never depends on the test runner being installed.
export default defineConfig({
  test: { environment: 'node', include: ['src/**/*.test.{ts,tsx}'] },
  define: { __NIMBUS_BUILD__: 0, __NIMBUS_CHANNEL__: '"test"', __NIMBUS_COMMIT__: '"test"' },
})

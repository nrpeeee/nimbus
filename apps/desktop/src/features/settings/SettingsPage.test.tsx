import { beforeEach, describe, expect, it, vi } from 'vitest'
import { MemoryRouter } from 'react-router-dom'
import { renderToStaticMarkup } from 'react-dom/server'
import { SettingsPage } from './SettingsPage'

const ctx = vi.hoisted(() => ({ value: {} as Record<string, unknown> }))
vi.mock('../../app/state', async (original) => ({
  ...(await original<typeof import('../../app/state')>()),
  useSettings: () => ctx.value,
  useToast: () => () => {},
}))
vi.mock('./updater', () => ({ useUpdater: () => ({}) }))

const html = () =>
  renderToStaticMarkup(
    <MemoryRouter>
      <SettingsPage />
    </MemoryRouter>,
  )

describe('SettingsPage without settings', () => {
  beforeEach(() => {
    ctx.value = { settings: null, error: null, reload: () => {}, save: async () => {} }
  })

  it('says why and offers to try again when they could not be read', () => {
    ctx.value.error = { code: 'storage', message: 'database is locked' }
    expect(html()).toContain('database is locked')
    expect(html()).toContain('Try again')
  })

  it('is loading until there is an answer', () => {
    expect(html()).not.toContain('Try again')
  })
})

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { ProfilesSection } from './ProfilesSection'

const profiles = vi.hoisted(() => ({ value: {} as Record<string, unknown> }))
vi.mock('../../app/profiles', () => ({ Avatar: () => null, useProfiles: () => profiles.value }))
vi.mock('../../app/state', () => ({ useToast: () => () => {} }))

describe('ProfilesSection without a profile list', () => {
  beforeEach(() => {
    profiles.value = { view: null, error: null, reload: () => {} }
  })

  it('says why and offers to try again when the list could not be read', () => {
    profiles.value.error = "Couldn't read your list of profiles. Nothing was deleted."
    const html = renderToStaticMarkup(<ProfilesSection />)
    expect(html).toContain('Nothing was deleted.')
    expect(html).toContain('Try again')
    expect(html).not.toContain('Add')
  })

  it('shows nothing while the list is still loading', () => {
    expect(renderToStaticMarkup(<ProfilesSection />)).toBe('')
  })
})

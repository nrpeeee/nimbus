import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { UpdateDialog, sanitizeUpdateNotes, shouldShowUpdatePopup } from './UpdateModal'
import { manualUpdateHint } from '../features/settings/updater'

const appCode = readFileSync(resolve(import.meta.dirname, '../app/App.tsx'), 'utf8')

describe('shouldShowUpdatePopup', () => {
  const base = {
    isTauri: true,
    isNimbusOs: false,
    hasPendingUpdate: true,
    popupDismissed: false,
    isPlaying: false,
    pathname: '/',
  }

  it('shows when an update is pending in desktop shell and nothing is playing', () => {
    expect(shouldShowUpdatePopup(base)).toBe(true)
  })

  it('suppresses popup during video playback or on /player route', () => {
    expect(shouldShowUpdatePopup({ ...base, isPlaying: true })).toBe(false)
    expect(shouldShowUpdatePopup({ ...base, pathname: '/player' })).toBe(false)
  })

  it('suppresses popup when dismissed, non-Tauri, Nimbus OS, or no update pending', () => {
    expect(shouldShowUpdatePopup({ ...base, popupDismissed: true })).toBe(false)
    expect(shouldShowUpdatePopup({ ...base, isTauri: false })).toBe(false)
    expect(shouldShowUpdatePopup({ ...base, isNimbusOs: true })).toBe(false)
    expect(shouldShowUpdatePopup({ ...base, hasPendingUpdate: false })).toBe(false)
  })
})

describe('UpdateDialog', () => {
  it('renders Install and Later buttons for self-updatable deb, rpm, installer, and appimage installs', () => {
    for (const kind of ['deb', 'rpm', 'installer', 'appimage'] as const) {
      const html = renderToStaticMarkup(
        <UpdateDialog
          version="0.6.3"
          currentVersion="0.6.2"
          notes="Bug fixes and polish."
          installInfo={{ kind, canSelfUpdate: true }}
          updateState="idle"
          updateProgress={null}
          onInstall={vi.fn()}
          onLater={vi.fn()}
        />,
      )
      expect(html).toContain('role="dialog"')
      expect(html).toContain('nimbus-glass-elevated')
      expect(html).toContain('Update available')
      expect(html).toContain('v0.6.3')
      expect(html).toContain('>Install<')
      expect(html).toContain('>Later<')
      expect(html).toContain('Bug fixes and polish.')
    }
  })

  it('renders a notice with no Install button for Arch and Flatpak', () => {
    for (const kind of ['arch', 'flatpak'] as const) {
      const html = renderToStaticMarkup(
        <UpdateDialog
          version="0.6.3"
          currentVersion="0.6.2"
          notes={null}
          installInfo={{ kind, canSelfUpdate: false }}
          updateState="idle"
          updateProgress={null}
          onInstall={vi.fn()}
          onLater={vi.fn()}
        />,
      )
      expect(html).toContain('Nimbus v0.6.3 is available')
      expect(html).toContain(manualUpdateHint(kind))
      expect(html).toContain('>Later<')
      expect(html).not.toContain('>Install<')
      expect(html).not.toContain('Installing')
    }
  })

  it('shows install progress and disables buttons while installing', () => {
    const html = renderToStaticMarkup(
      <UpdateDialog
        version="0.6.3"
        currentVersion="0.6.2"
        installInfo={{ kind: 'deb', canSelfUpdate: true }}
        updateState="installing"
        updateProgress="42%"
        onInstall={vi.fn()}
        onLater={vi.fn()}
      />,
    )
    expect(html).toContain('Installing 42%')
    expect(html).toContain('disabled=""')
  })

  it('hides the notes box when notes only contain GitHub release boilerplate', () => {
    expect(sanitizeUpdateNotes('See the assets below to download and install.')).toBeNull()
    expect(sanitizeUpdateNotes('  See the assets below to download and install  ')).toBeNull()
    expect(sanitizeUpdateNotes('See the assets to download this version and install.')).toBeNull()
    expect(sanitizeUpdateNotes('   ')).toBeNull()
    expect(sanitizeUpdateNotes('• Faster startup')).toBe('• Faster startup')

    const html = renderToStaticMarkup(
      <UpdateDialog
        version="0.6.2"
        currentVersion="0.6.1"
        notes="See the assets below to download and install."
        installInfo={{ kind: 'installer', canSelfUpdate: true }}
        updateState="idle"
        updateProgress={null}
        onInstall={vi.fn()}
        onLater={vi.fn()}
      />,
    )
    expect(html).not.toContain('See the assets below')
    expect(html).not.toContain('whitespace-pre-wrap')
  })

  it('is never mounted inside videoMode in App.tsx', () => {
    const videoModeBlock = appCode.slice(appCode.indexOf('if (videoMode)'), appCode.indexOf('return (\n    <div className="relative h-full'))
    expect(videoModeBlock).not.toContain('UpdateModal')
    expect(appCode).toContain('<UpdaterProvider>')
    expect(appCode).toContain('<UpdateModal />')
  })
})

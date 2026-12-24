import { describe, expect, it } from 'vitest'
import profilesCode from '../app/profiles.tsx?raw'
import reportDialogCode from '../app/ReportDialog.tsx?raw'
import commandPaletteCode from '../components/CommandPalette.tsx?raw'
import titleModalCode from '../features/details/TitleModal.tsx?raw'
import partsCode from '../features/player/parts.tsx?raw'
import playerPageCode from '../features/player/PlayerPage.tsx?raw'
import castPickerCode from '../features/player/CastPicker.tsx?raw'
import videoOverlayCode from '../features/player/VideoOverlay.tsx?raw'
import upNextCode from '../features/player/UpNext.tsx?raw'

function readStyle(rel: string): string {
  const proc = (globalThis as unknown as { process?: { getBuiltinModule?: (id: string) => { readFileSync: (p: URL, enc: string) => string } } }).process
  const fs = proc?.getBuiltinModule?.('node:fs')
  if (!fs) throw new Error('node:fs builtin module is required to read styles in Vitest')
  return fs.readFileSync(new URL(rel, import.meta.url), 'utf8')
}

type Rgb = [number, number, number]

function parseHex(hex: string): Rgb {
  const clean = hex.trim().replace(/^#/, '')
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16),
  ]
}

function composite(fg: Rgb, alpha: number, bg: Rgb): Rgb {
  return [
    fg[0] * alpha + bg[0] * (1 - alpha),
    fg[1] * alpha + bg[1] * (1 - alpha),
    fg[2] * alpha + bg[2] * (1 - alpha),
  ]
}

function luminance([r, g, b]: Rgb): number {
  const c = [r, g, b].map((v) => {
    const s = v / 255
    return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4
  })
  return 0.2126 * c[0]! + 0.7152 * c[1]! + 0.0722 * c[2]!
}

function contrastRatio(a: Rgb, b: Rgb): number {
  const l1 = luminance(a)
  const l2 = luminance(b)
  return (Math.max(l1, l2) + 0.05) / (Math.min(l1, l2) + 0.05)
}

function parseTokens(block: string): Record<string, Rgb> {
  const out: Record<string, Rgb> = {}
  for (const m of block.matchAll(/--color-([a-z-]+):\s*(#[0-9a-fA-F]{6})\s*;/g)) {
    out[m[1]!] = parseHex(m[2]!)
  }
  return out
}

function parseRgba(css: string, selector: string): [Rgb, number] {
  const idx = css.indexOf(selector)
  expect(idx, `selector ${selector} not found`).toBeGreaterThan(-1)
  const slice = css.slice(idx, idx + 300)
  const m = slice.match(/background:\s*rgba\(\s*(\d+),\s*(\d+),\s*(\d+),\s*([0-9.]+)\s*\)/)
  expect(m, `rgba background not found after ${selector}`).not.toBeNull()
  return [[Number(m![1]), Number(m![2]), Number(m![3])], Number(m![4])]
}

describe('desktop player and dialog contrast ratios', () => {
  const css = readStyle('../styles/index.css').replace(/\r\n/g, '\n')
  const themeMatch = css.match(/@theme\s*\{([\s\S]*?)\n\}/)
  const hcMatch = css.match(/:root\[data-contrast='more'\]\s*\{([\s\S]*?)\n\}/)
  if (!themeMatch || !hcMatch) throw new Error(`CSS did not match expected blocks; starts with: ${css.slice(0, 200)}`)
  const normal = parseTokens(themeMatch[1] ?? '')
  const hc = { ...normal, ...parseTokens(hcMatch[1] ?? '') }
  const WHITE: Rgb = [255, 255, 255]

  it('meets 4.5:1 for all text tokens on every dialog and player surface in default dark mode', () => {
    const surfaces: Record<string, Rgb> = {
      canvas: normal.canvas!,
      panel: normal.panel!,
      raised: normal.raised!,
      active: normal.active!,
      selectedOptionOnPanel: composite(WHITE, 0.1, normal.panel!),
      dangerButtonOnPanel: composite(normal.danger!, 0.1, normal.panel!),
      warnBadgeOnPanel: composite(normal.warn!, 0.1, normal.panel!),
    }
    const [videoPanelRgb, videoPanelAlpha] = parseRgba(css, '.video-mode .nimbus-glass-elevated')
    surfaces.videoPanelOverWhite = composite(videoPanelRgb, videoPanelAlpha, WHITE)

    for (const textKey of ['pearl', 'mist', 'muted'] as const) {
      for (const [surfaceName, bg] of Object.entries(surfaces)) {
        const ratio = contrastRatio(normal[textKey]!, bg)
        expect(ratio, `normal ${textKey} on ${surfaceName}`).toBeGreaterThanOrEqual(4.5)
      }
    }
    expect(contrastRatio(normal.danger!, surfaces.dangerButtonOnPanel!)).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(normal.warn!, surfaces.warnBadgeOnPanel!)).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(normal.ok!, normal.panel!)).toBeGreaterThanOrEqual(4.5)
    expect(contrastRatio(normal.live!, normal.panel!)).toBeGreaterThanOrEqual(4.5)
  })

  it('meets 7:1 for all text tokens on every dialog and player surface in high-contrast mode', () => {
    const surfaces: Record<string, Rgb> = {
      canvas: hc.canvas!,
      panel: hc.panel!,
      raised: hc.raised!,
      active: hc.active!,
      selectedOptionOnPanel: composite(WHITE, 0.1, hc.panel!),
      dangerButtonOnPanel: composite(hc.danger!, 0.1, hc.panel!),
      warnBadgeOnPanel: composite(hc.warn!, 0.1, hc.panel!),
    }
    const [hcVideoRgb, hcVideoAlpha] = parseRgba(css, ":root[data-contrast='more'].video-mode .nimbus-glass-elevated")
    surfaces.videoPanelOverWhite = composite(hcVideoRgb, hcVideoAlpha, WHITE)

    for (const textKey of ['pearl', 'mist', 'muted'] as const) {
      for (const [surfaceName, bg] of Object.entries(surfaces)) {
        const ratio = contrastRatio(hc[textKey]!, bg)
        expect(ratio, `high-contrast ${textKey} on ${surfaceName}`).toBeGreaterThanOrEqual(7.0)
      }
    }
    expect(contrastRatio(hc.danger!, surfaces.dangerButtonOnPanel!)).toBeGreaterThanOrEqual(7.0)
    expect(contrastRatio(hc.warn!, surfaces.warnBadgeOnPanel!)).toBeGreaterThanOrEqual(7.0)
    expect(contrastRatio(hc.ok!, hc.panel!)).toBeGreaterThanOrEqual(7.0)
    expect(contrastRatio(hc.live!, hc.panel!)).toBeGreaterThanOrEqual(7.0)
  })
})

describe('desktop modal dialogs and player controls accessibility', () => {
  const modalDialogs: [string, string][] = [
    ['app/profiles.tsx', profilesCode],
    ['app/ReportDialog.tsx', reportDialogCode],
    ['components/CommandPalette.tsx', commandPaletteCode],
    ['features/details/TitleModal.tsx', titleModalCode],
    ['features/player/parts.tsx', partsCode],
  ]

  it('every modal dialog declares aria-modal, accessible name, and focus trapping', () => {
    for (const [file, code] of modalDialogs) {
      expect(code, `${file} role="dialog"`).toContain('role="dialog"')
      expect(code, `${file} aria-modal="true"`).toContain('aria-modal="true"')
      expect(code, `${file} accessible dialog name`).toMatch(/aria-label(ledby)?=/)
      expect(code, `${file} useFocusTrap`).toContain('useFocusTrap(')
    }
  })

  it('TitleModal always renders its aria-labelledby target even while loading or on error', () => {
    const occurrences = titleModalCode.match(/id="title-dialog-name"/g) ?? []
    expect(occurrences.length).toBeGreaterThanOrEqual(3)
  })

  it('PlayerPage has a main h1 in both empty and active states', () => {
    const h1s = playerPageCode.match(/<h1[\s>]/g) ?? []
    expect(h1s.length).toBeGreaterThanOrEqual(2)
  })

  it('player sliders and range inputs expose accessible names and value text', () => {
    expect(partsCode).toContain('role="slider"')
    expect(partsCode).toContain('aria-label="Seek"')
    expect(partsCode).toContain('aria-valuetext=')
    expect(partsCode).toContain('PageUp')
    expect(partsCode).toContain('PageDown')
    expect(partsCode).toContain('aria-label="Volume"')

    expect(castPickerCode).toContain('aria-label="TV volume"')
    expect(castPickerCode).toContain('aria-valuetext=')
  })

  it('VideoOverlay wakes controls on keyboard focus and traps focus in its menu', () => {
    expect(videoOverlayCode).toContain('focusInControls')
    expect(videoOverlayCode).toContain('onFocus:')
    expect(videoOverlayCode).toContain('aria-haspopup="menu"')
    expect(videoOverlayCode).toContain('role="menu"')
    expect(videoOverlayCode).toContain('role="menuitem"')
    expect(videoOverlayCode).toContain('useFocusTrap(menuRef)')
  })

  it('DelayStepper Reset buttons include their context and UpNext announces politely', () => {
    expect(partsCode).toContain('Reset<span className="sr-only"> {label.toLowerCase()}</span>')
    expect(upNextCode).toContain('aria-modal="false"')
    expect(upNextCode).toContain('aria-live="polite"')
  })
})

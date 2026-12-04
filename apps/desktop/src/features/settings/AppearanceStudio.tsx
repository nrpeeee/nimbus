import { useEffect, useState } from 'react'
import type { Settings } from '../../services/types'
import { UI_SCALES, getUiScale, onUiScale, setUiScale } from '../../services/uiScale'

type Theme = Settings['theme']
const PALETTES = {
  dark: { bg: '#090A0F', rail: '#0F1118', card: '#161924', text: '#F4F6FB', muted: '#8A93A6', accent: '#6E8BFF', onAccent: '#090A0F', edge: 'rgba(255,255,255,0.1)' },
  light: { bg: '#F5F6FA', rail: '#FFFFFF', card: '#FFFFFF', text: '#12141D', muted: '#5B6478', accent: '#3D5BE0', onAccent: '#FFFFFF', edge: 'rgba(18,20,29,0.12)' },
}
const resolve = (t: Theme): keyof typeof PALETTES =>
  t === 'system' ? (window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light') : t

const POSTERS = ['linear-gradient(160deg,#6b2fa8,#1b0a33)', 'linear-gradient(160deg,#e6b04a,#3a2b0f)', 'linear-gradient(160deg,#4aa3e6,#10304a)', 'linear-gradient(160deg,#c24a6b,#33101b)']

/**
 * A miniature of the real screen that follows the controls beside it: hover or focus a theme or size to see it before
 * choosing. Sizes behave like the real thing: text and cards grow and fewer of them fit in the same space.
 */
export function AppearancePreview({ theme, scale }: { theme: Theme; scale: number }) {
  const c = PALETTES[resolve(theme)]
  const u = (n: number) => `${(n * scale).toFixed(2)}px`
  return (
    <figure className="m-0" aria-label={`Preview: ${theme} theme at ${Math.round(scale * 100)}%`}>
      <div className="relative flex h-[236px] overflow-hidden rounded-2xl transition-colors duration-300" style={{ background: c.bg, color: c.text, boxShadow: `inset 0 0 0 1px ${c.edge}` }}>
        <div className="flex w-9 shrink-0 flex-col items-center gap-2 py-3" style={{ background: c.rail, boxShadow: `inset -1px 0 0 ${c.edge}` }} aria-hidden="true">
          <span className="h-4 w-4 rounded-full" style={{ background: c.accent }} />
          {[0, 1, 2].map((i) => <span key={i} className="h-1.5 w-4 rounded-full" style={{ background: c.muted, opacity: i === 0 ? 1 : 0.4 }} />)}
        </div>
        <div className="min-w-0 flex-1 overflow-hidden p-3.5" aria-hidden="true">
          <span className="inline-block rounded-full px-2 py-0.5 font-semibold uppercase tracking-[0.14em]" style={{ fontSize: u(7.5), background: c.card, color: c.text, boxShadow: `inset 0 0 0 1px ${c.edge}` }}>Movie</span>
          <p className="mt-1.5 whitespace-nowrap font-editorial leading-none transition-[font-size] duration-200" style={{ fontSize: u(24), letterSpacing: '-0.01em' }}>Harvest of the Void</p>
          <p className="num mt-1.5 whitespace-nowrap transition-[font-size] duration-200" style={{ fontSize: u(9), color: c.muted }}>★ 6.2 · 2020 · 111 min</p>
          <span className="mt-2 inline-flex items-center rounded-full font-semibold transition-all duration-200" style={{ fontSize: u(9), padding: `${u(4)} ${u(12)}`, background: c.text, color: c.bg }}>Play</span>
          <div className="mt-3 flex gap-2.5">
            {POSTERS.map((g, i) => (
              <div key={i} className="shrink-0 transition-[width] duration-200" style={{ width: u(50) }}>
                <div className="rounded-md" style={{ aspectRatio: '2 / 3', background: g, boxShadow: `inset 0 0 0 1px ${c.edge}` }} />
                <p className="mt-1 truncate font-medium" style={{ fontSize: u(7.5) }}>Title {i + 1}</p>
                <p className="num truncate" style={{ fontSize: u(6.5), color: c.muted }}>202{i}</p>
              </div>
            ))}
          </div>
        </div>
      </div>
      <figcaption className="num mt-2 flex justify-between text-[11px] text-muted">
        <span>Live preview</span>
        <span>{resolve(theme)} · {Math.round(scale * 100)}%</span>
      </figcaption>
    </figure>
  )
}

/** Theme and interface size, with the preview beside them reflecting whichever option is hovered, focused or chosen. */
export function AppearanceStudio({ theme, onTheme }: { theme: Theme; onTheme: (t: Theme) => void }) {
  const [scale, setScale] = useState(getUiScale)
  useEffect(() => {
    const off = onUiScale(setScale)
    return () => {
      off()
    }
  }, [])
  const [tryTheme, setTryTheme] = useState<Theme | null>(null)
  const [tryScale, setTryScale] = useState<number | null>(null)
  const seg = (active: boolean) => (active ? 'active' : '')
  return (
    <div className="grid items-start gap-6 py-3 lg:grid-cols-[minmax(0,1fr)_minmax(260px,340px)]">
      <div className="min-w-0 space-y-5">
        <div>
          <div className="text-[13.5px] font-medium text-ink" id="theme-label">Theme</div>
          <div className="mb-2.5 mt-0.5 max-w-[46ch] text-[12px] leading-relaxed text-faint">Hover an option to preview it.</div>
          <div className="seg" role="group" aria-labelledby="theme-label" onMouseLeave={() => setTryTheme(null)} onBlur={() => setTryTheme(null)}>
            {(['dark', 'light', 'system'] as const).map((t) => (
              <button key={t} className={seg(theme === t)} aria-pressed={theme === t} onClick={() => onTheme(t)} onMouseEnter={() => setTryTheme(t)} onFocus={() => setTryTheme(t)}>
                {t.charAt(0).toUpperCase() + t.slice(1)}
              </button>
            ))}
          </div>
        </div>
        <div>
          <div className="text-[13.5px] font-medium text-ink" id="ui-scale-label">Interface size</div>
          <div className="mb-2.5 mt-0.5 max-w-[46ch] text-[12px] leading-relaxed text-faint">Makes text, controls and artwork bigger or smaller on this device (90%–200%). Ctrl + and Ctrl − zoom; Ctrl 0 resets.</div>
          <div className="seg flex-wrap" role="group" aria-labelledby="ui-scale-label" onMouseLeave={() => setTryScale(null)} onBlur={() => setTryScale(null)}>
            {UI_SCALES.map((x) => (
              <button key={x} className={seg(scale === x)} aria-pressed={scale === x} onClick={() => setUiScale(x)} onMouseEnter={() => setTryScale(x)} onFocus={() => setTryScale(x)}>
                {Math.round(x * 100)}%
              </button>
            ))}
          </div>
        </div>
      </div>
      <AppearancePreview theme={tryTheme ?? theme} scale={tryScale ?? scale} />
    </div>
  )
}

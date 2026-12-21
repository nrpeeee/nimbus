/**
 * App-icon geometry and colors: the amber cloud on a graphite tile. The icons in src-tauri/icons, public/favicon.svg and
 * the Android launcher are generated from these constants by scripts/gen-icons.py (it reads them from this file), and the
 * in-app mark below is drawn from the same path.
 */
export const NIMBUS_AMBER = '#F59E0B'
export const NIMBUS_TILE = '#19191B'
export const NIMBUS_CANVAS = '#141415'
export const NIMBUS_MARK_PATH =
  'M10.4 24H21.6A4.4 4.4 0 1 0 22.56 15.31A6.6 6.6 0 1 0 9.44 15.31A4.4 4.4 0 1 0 10.4 24ZM15.15 13.46Q14.20 12.90 14.20 14.00L14.20 19.40Q14.20 20.50 15.15 19.94L19.65 17.26Q20.60 16.70 19.65 16.14Z'
/** The cloud is drawn on a 20-unit footprint; this scales it to ~80% of the tile so it holds up at 16px. */
export const NIMBUS_MARK_TRANSFORM = 'translate(-3.2 -3.2) scale(1.2)'

/**
 * The Nimbus mark in the app: the app icon's cloud and play triangle, in the icon's amber, without its tile.
 * `size` is the width in px; `decorative` where the name is already written next to it, so a screen reader doesn't say
 * it twice.
 */
export function NimbusLogo({ size = 28, className = '', decorative = false }: { size?: number; className?: string; decorative?: boolean }) {
  return (
    <span
      className={`inline-flex items-center justify-center ${className}`}
      style={{ width: size, height: Math.round(size * 0.74) }}
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': 'Nimbus' })}
    >
      {/* The path's own bounds: a 22 × 16.2 cloud whose top-left corner is at 5, 7.9. */}
      <svg viewBox="5 7.9 22 16.2" aria-hidden="true" focusable="false" className="h-full w-full">
        <path d={NIMBUS_MARK_PATH} fill={NIMBUS_AMBER} fillRule="evenodd" />
      </svg>
    </span>
  )
}

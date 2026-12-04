/**
 * The Nimbus mark: a cloud outline with a camera aperture opening at its center, drawn as a luminous pearl-to-celeste
 * stroke that glows softly on an obsidian tile. Pure vector, no raster assets. `NimbusMark` is the bare glyph (for
 * dark surfaces, where the glow does the framing); `NimbusLogo` puts it on the tile.
 * The window / taskbar icons are generated from the same geometry by scripts/gen-icons.py, which reads the constants
 * below, so change the logo here and re-run that script.
 */
export const NIMBUS_TILE = '#0B0D14'
export const NIMBUS_PEARL = '#F4F6FB'
export const NIMBUS_CELESTE = '#6E8BFF'
/** The cloud, on a 32-unit footprint. */
export const NIMBUS_CLOUD_PATH = 'M9.6 24.5H22.2A4.9 4.9 0 0 0 23.3 14.9A7.3 7.3 0 0 0 9 14.6A5 5 0 0 0 9.6 24.5Z'
/** The aperture: a ring with three blades and a pinpoint of light at its center. */
export const NIMBUS_APERTURE_RING = { cx: 16, cy: 18.2, r: 3.7 }
export const NIMBUS_APERTURE_BLADES = 'M16 14.5L18.9 19.9M13.1 19.9L16 14.5M12.3 16.4L19.7 16.4'

let ids = 0

/** `decorative` for where the name is already written next to it, so a screen reader doesn't say it twice. */
export function NimbusMark({ size = 28, className, decorative = false }: { size?: number; className?: string; decorative?: boolean }) {
  const id = `nm${++ids}`
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 32 32"
      fill="none"
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': 'Nimbus' })}
      focusable="false"
      shapeRendering="geometricPrecision"
    >
      <defs>
        <linearGradient id={`${id}g`} x1="6" y1="8" x2="26" y2="26" gradientUnits="userSpaceOnUse">
          <stop offset="0" stopColor={NIMBUS_PEARL} />
          <stop offset="1" stopColor={NIMBUS_CELESTE} />
        </linearGradient>
        <filter id={`${id}b`} x="-40%" y="-40%" width="180%" height="180%">
          <feGaussianBlur stdDeviation="1.6" />
        </filter>
      </defs>
      <g stroke={NIMBUS_CELESTE} strokeWidth="2.4" strokeLinecap="round" strokeLinejoin="round" opacity=".7" filter={`url(#${id}b)`}>
        <path d={NIMBUS_CLOUD_PATH} />
        <circle {...NIMBUS_APERTURE_RING} />
      </g>
      <g stroke={`url(#${id}g)`} strokeWidth="1.7" strokeLinecap="round" strokeLinejoin="round">
        <path d={NIMBUS_CLOUD_PATH} />
        <circle {...NIMBUS_APERTURE_RING} />
        <path d={NIMBUS_APERTURE_BLADES} strokeWidth="1.1" opacity=".75" />
      </g>
      <circle cx="16" cy="18.2" r="1" fill={NIMBUS_PEARL} />
    </svg>
  )
}

/** The mark on its tile (app headers, empty states, the favicon). */
export function NimbusLogo({ size = 28, className, decorative = false }: { size?: number; className?: string; decorative?: boolean }) {
  return (
    <span
      className={`relative inline-grid shrink-0 place-items-center overflow-hidden ${className ?? ''}`}
      style={{
        width: size,
        height: size,
        borderRadius: size * 0.28,
        background: `radial-gradient(circle at 30% 20%, rgba(110,139,255,.28), transparent 62%), ${NIMBUS_TILE}`,
        boxShadow: 'inset 0 0 0 1px rgba(255,255,255,.1), 0 0 0 1px rgba(0,0,0,.4)',
      }}
    >
      <NimbusMark size={size * 0.88} decorative={decorative} />
    </span>
  )
}

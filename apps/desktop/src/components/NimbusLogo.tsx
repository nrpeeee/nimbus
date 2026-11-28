/**
 * The one Nimbus logo, pure vector (no raster assets): an amber rounded-square badge holding a
 * geometric cloud with a play triangle cut out of it. Used wherever the app shows its brand
 * (sidebar header, home hero, empty states). The window / taskbar icons in src-tauri/icons and
 * public/favicon.svg and src-tauri/icons/logo.svg are generated from this exact geometry by scripts/gen-icons.py, which reads
 * the constants below, so edit the logo here and re-run that script.
 */
export const NIMBUS_AMBER = '#F59E0B'
export const NIMBUS_INK = '#090B10'
export const NIMBUS_MARK_PATH =
  'M10.4 24H21.6A4.4 4.4 0 1 0 22.56 15.31A6.6 6.6 0 1 0 9.44 15.31A4.4 4.4 0 1 0 10.4 24ZM15.15 13.46Q14.20 12.90 14.20 14.00L14.20 19.40Q14.20 20.50 15.15 19.94L19.65 17.26Q20.60 16.70 19.65 16.14Z'
/** The cloud is drawn on a 20-unit footprint; this scales it to ~75% of the badge so it holds up at 16px. */
export const NIMBUS_MARK_TRANSFORM = 'translate(-3.2 -3.2) scale(1.2)'

/** `decorative` for where the name is already written next to it, so a screen reader doesn't say it twice. */
export function NimbusLogo({ size = 28, className, decorative = false }: { size?: number; className?: string; decorative?: boolean }) {
  return (
    <svg
      className={className}
      width={size}
      height={size}
      viewBox="0 0 32 32"
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': 'Nimbus' })}
      focusable="false" shapeRendering="geometricPrecision">
      <rect width="32" height="32" rx="8" fill={NIMBUS_AMBER} />
      <path d={NIMBUS_MARK_PATH} transform={NIMBUS_MARK_TRANSFORM} fill={NIMBUS_INK} fillRule="evenodd" />
    </svg>
  )
}

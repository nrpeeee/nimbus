import { useId } from 'react'

/**
 * App-icon geometry. The window / taskbar icons in src-tauri/icons, public/favicon.svg and src-tauri/icons/logo.svg are
 * generated from these constants by scripts/gen-icons.py (it reads them from this file), so they stay here even
 * though the in-app mark below is the new design's glowing cloud.
 */
export const NIMBUS_AMBER = '#F59E0B'
export const NIMBUS_INK = '#090B10'
export const NIMBUS_MARK_PATH =
  'M10.4 24H21.6A4.4 4.4 0 1 0 22.56 15.31A6.6 6.6 0 1 0 9.44 15.31A4.4 4.4 0 1 0 10.4 24ZM15.15 13.46Q14.20 12.90 14.20 14.00L14.20 19.40Q14.20 20.50 15.15 19.94L19.65 17.26Q20.60 16.70 19.65 16.14Z'
/** The cloud is drawn on a 20-unit footprint; this scales it to ~75% of the badge so it holds up at 16px. */
export const NIMBUS_MARK_TRANSFORM = 'translate(-3.2 -3.2) scale(1.2)'

const CLOUD =
  'M10.5 23.5H26.2C29.68 23.5 32.5 20.72 32.5 17.3C32.5 14.12 30.06 11.5 26.92 11.14C25.88 6.8 21.96 3.5 17.25 3.5C12.02 3.5 7.72 7.5 7.28 12.6C4.86 13.34 3.1 15.56 3.1 18.2C3.1 21.12 5.5 23.5 8.45 23.5H10.5Z'
const PLAY = 'M15.6 11.4L21.4 14.8L15.6 18.2V11.4Z'

/**
 * The Nimbus mark in the app: a pearl-to-celeste cloud with a play triangle, on a soft celeste glow.
 * `size` is the width in px (the cloud is 36:28); `decorative` where the name is already written next to it, so a
 * screen reader doesn't say it twice.
 */
export function NimbusLogo({ size = 28, className = '', decorative = false }: { size?: number; className?: string; decorative?: boolean }) {
  // useId's characters (colons, guillemets) aren't safe inside url(#…).
  const grad = `nimbus-cloud-${useId().replace(/[^a-zA-Z0-9_-]/g, '')}`
  return (
    <span
      className={`relative inline-flex items-center justify-center ${className}`}
      style={{ width: size, height: Math.round((size * 28) / 36) }}
      {...(decorative ? { 'aria-hidden': true } : { role: 'img', 'aria-label': 'Nimbus' })}
    >
      <span aria-hidden="true" className="absolute inset-0 rounded-full bg-celeste/35 blur-md" />
      <svg
        viewBox="0 0 36 28"
        fill="none"
        aria-hidden="true"
        focusable="false"
        className="relative h-full w-full drop-shadow-[0_0_10px_rgba(110,139,255,0.65)]"
      >
        <defs>
          <linearGradient id={grad} x1="4" y1="4" x2="32" y2="24" gradientUnits="userSpaceOnUse">
            <stop offset="0%" stopColor="#F2F5FA" />
            <stop offset="65%" stopColor="#DCE6FF" />
            <stop offset="100%" stopColor="#6E8BFF" />
          </linearGradient>
        </defs>
        <path d={CLOUD} fill={`url(#${grad})`} />
        <path d={PLAY} fill="#090A0F" />
      </svg>
    </span>
  )
}

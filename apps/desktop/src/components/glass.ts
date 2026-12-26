/**
 * The app's recurring control styles, as Tailwind class strings, so every screen draws its buttons, chips and
 * segmented controls the same way. Heights: 36px for a screen's main action, 32px for everything else, 28px for options
 * inside a segmented control. Radii: 12 cards, 8 controls, 6 inside a control.
 */

const BASE =
  'inline-flex cursor-pointer select-none items-center justify-center whitespace-nowrap transition-[color,background-color,border-color,transform] duration-150 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'

/** The main action ("Play", "Install"). */
export const BTN_PRIMARY = `${BASE} h-9 gap-2 rounded-lg bg-pearl px-4 text-sm font-medium text-canvas hover:bg-white active:scale-[0.98]`

/** The action next to it ("Details"). */
export const BTN_GLASS = `${BASE} h-9 gap-2 rounded-lg border border-white/[0.08] bg-raised px-4 text-sm font-medium text-pearl hover:border-white/15 active:scale-[0.98]`

/** Smaller versions of the two, for cards, notices and toolbars. */
export const BTN_PRIMARY_SM = `${BASE} h-8 gap-2 rounded-lg bg-pearl px-3 text-[13px] font-medium text-canvas hover:bg-white active:scale-[0.98]`
export const BTN_GLASS_SM = `${BASE} h-8 gap-2 rounded-lg border border-white/[0.08] bg-raised px-3 text-[13px] font-medium text-pearl hover:border-white/15 active:scale-[0.98]`

/** Plain text action with no chrome ("See all"). */
export const BTN_GHOST_SM = `${BASE} h-8 gap-1.5 rounded-lg px-2.5 text-[13px] font-medium text-muted hover:bg-white/[0.06] hover:text-pearl`

/** Square icon button (carousel arrows, add buttons). */
export const BTN_ICON = `${BASE} h-8 w-8 rounded-lg text-muted hover:bg-white/[0.06] hover:text-pearl`

/** Filter chip (genres) and its selected state. */
export const CHIP = `${BASE} h-7 shrink-0 rounded-md border px-2.5 text-xs font-medium`
export const CHIP_IDLE = 'border-white/[0.08] text-muted hover:border-white/15 hover:text-pearl'
export const CHIP_ON = 'border-white/20 bg-active text-pearl'

/** Segmented control: the track and its options. */
export const SEGMENTS = 'flex select-none items-center gap-0.5 rounded-lg border border-white/[0.08] bg-well p-px'
export const SEGMENT = `${BASE} h-7 rounded-md px-3 text-xs font-medium`
export const SEGMENT_IDLE = 'text-muted hover:text-pearl'
export const SEGMENT_ON = 'bg-active text-pearl shadow-[inset_0_1px_0_rgba(255,255,255,0.08)]'

/** Small status tags. */
const TAG_BASE = 'inline-flex items-center gap-1 rounded border px-1.5 py-0.5 text-[11px] font-medium'
export const TAG = `${TAG_BASE} border-white/[0.08] bg-white/[0.04] text-mist`
export const TAG_ACCENT = `${TAG_BASE} border-accent/30 bg-accent/10 text-accent-soft`
export const TAG_OK = `${TAG_BASE} border-ok/30 bg-ok/10 text-ok`
export const TAG_WARN = `${TAG_BASE} border-warn/30 bg-warn/10 text-warn`
export const TAG_DANGER = `${TAG_BASE} border-danger/30 bg-danger/10 text-danger`

/** Card and page heading styles. */
export const PAGE_TITLE = 'text-2xl font-semibold text-pearl'
export const PAGE_SUB = 'mt-1 text-[13px] text-muted'
export const SECTION_TITLE = 'text-base font-medium text-pearl'

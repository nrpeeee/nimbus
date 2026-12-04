/**
 * The design's recurring control styles, as Tailwind class strings, so every screen draws its buttons, chips and
 * segmented controls the same way.
 */

const BASE = 'inline-flex cursor-pointer items-center justify-center whitespace-nowrap transition-colors duration-150 nimbus-focus disabled:cursor-not-allowed disabled:opacity-50'

/** Luminous pearl call to action ("Play Now", "Install"). */
export const BTN_PRIMARY = `${BASE} gap-2.5 rounded-xl bg-pearl px-6 py-3 text-sm font-semibold text-canvas shadow-[0_10px_30px_rgba(242,245,250,0.18)] hover:bg-white active:scale-[0.98]`

/** Translucent glass secondary action ("Details & Streams"). */
export const BTN_GLASS = `${BASE} gap-2 rounded-xl px-5 py-3 text-sm font-medium text-pearl nimbus-glass hover:bg-white/[0.08]`

/** Smaller versions of the two, for cards, notices and toolbars. */
export const BTN_PRIMARY_SM = `${BASE} gap-2 rounded-xl bg-pearl px-4 py-2 text-xs font-semibold text-canvas hover:bg-white`
export const BTN_GLASS_SM = `${BASE} gap-2 rounded-xl px-3.5 py-2 text-xs font-medium text-pearl nimbus-glass hover:bg-white/[0.08]`

/** Plain text action with no chrome ("See all"). */
export const BTN_GHOST_SM = `${BASE} gap-1.5 rounded-lg px-2.5 py-1.5 text-xs font-medium text-muted hover:bg-white/[0.06] hover:text-pearl`

/** Square glass icon button (carousel arrows, library toggle). */
export const BTN_ICON = `${BASE} h-8 w-8 rounded-lg text-muted nimbus-glass hover:bg-white/[0.08] hover:text-pearl`

/** Filter chip (genres) and its selected state. */
export const CHIP = `${BASE} shrink-0 rounded-lg px-3.5 py-1.5 text-xs font-medium`
export const CHIP_IDLE = 'nimbus-glass text-muted hover:text-pearl'
export const CHIP_ON = 'border border-celeste/60 bg-celeste/20 text-pearl'

/** Segmented control: the glass track and its options. */
export const SEGMENTS = 'flex items-center gap-1 rounded-xl p-1 nimbus-glass'
export const SEGMENT = `${BASE} rounded-lg px-3.5 py-1.5 text-xs font-medium`
export const SEGMENT_IDLE = 'text-muted hover:text-pearl'
export const SEGMENT_ON = 'bg-pearl text-canvas'

/** Glass text field and select. */
export const FIELD =
  'rounded-xl bg-[#0d1018] px-3 py-2 text-xs font-medium text-pearl nimbus-glass nimbus-focus placeholder:text-faint'

/** Card and page heading styles. */
export const PAGE_TITLE = 'font-display text-3xl font-bold tracking-tight text-pearl sm:text-4xl'
export const PAGE_SUB = 'mt-1.5 text-sm text-muted'
export const SECTION_TITLE = 'font-display text-lg font-semibold tracking-tight text-pearl sm:text-xl'

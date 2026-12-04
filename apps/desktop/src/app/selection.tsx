import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react'
import type { MediaSummary } from '../services/types'

/**
 * What the Discover pages are showing. `hero` is the featured title on the stage (the shell paints its artwork behind
 * the whole canvas). `selected` is the title whose details are open in the slide-over drawer (`open`).
 */
interface Ctx {
  hero: MediaSummary | null
  setHero: (m: MediaSummary | null) => void
  selected: MediaSummary | null
  open: boolean
  /** Pick a title and open its details drawer. */
  inspect: (m: MediaSummary) => void
  close: () => void
  /** Clear the pick without opening anything (a page of its own starts fresh). */
  select: (m: MediaSummary | null) => void
}
const SelectionContext = createContext<Ctx>({ hero: null, setHero: () => {}, selected: null, open: false, inspect: () => {}, close: () => {}, select: () => {} })
export const useSelection = () => useContext(SelectionContext)

export function SelectionProvider({ children }: { children: ReactNode }) {
  const [hero, setHero] = useState<MediaSummary | null>(null)
  const [selected, setSelected] = useState<MediaSummary | null>(null)
  const [open, setOpen] = useState(false)
  const inspect = useCallback((m: MediaSummary) => (setSelected(m), setOpen(true)), [])
  const close = useCallback(() => setOpen(false), [])
  const select = useCallback((m: MediaSummary | null) => (setSelected(m), m === null && setOpen(false)), [])
  const value = useMemo(() => ({ hero, setHero, selected, open, inspect, close, select }), [hero, selected, open, inspect, close, select])
  return <SelectionContext.Provider value={value}>{children}</SelectionContext.Provider>
}

/** Pages that use the full-bleed stage layout. */
export const BROWSE_ROUTES = new Set(['/', '/movies', '/series'])

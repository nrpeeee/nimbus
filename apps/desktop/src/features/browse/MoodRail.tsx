import { useMemo, useRef, useState } from 'react'
import { ChevronLeft, ChevronRight, X } from 'lucide-react'
import type { MediaSummary } from '../../services/types'
import { useSelection } from '../../app/selection'
import { tintOf } from '../../services/artwork'
import { hoverAmbient } from '../../services/ambient'
import { Art } from '../../components/ui'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'
const has = (m: MediaSummary, re: RegExp) => m.genres.some((g) => re.test(g))
const year = (m: MediaSummary) => Number.parseInt(m.releaseInfo ?? '', 10) || 0

export interface Mood { id: string; label: string; pick: (pool: MediaSummary[]) => MediaSummary[] }

/** Vibes, not catalog names. Each one is a filter over whatever the add-ons' home rows already returned. */
export const MOODS: Mood[] = [
  { id: 'trending', label: 'Trending Tonight', pick: (p) => p },
  { id: 'acclaimed', label: 'Critically Acclaimed', pick: (p) => p.filter((m) => (m.rating ?? 0) >= 7.5).sort((a, b) => (b.rating ?? 0) - (a.rating ?? 0)) },
  { id: 'mind', label: 'Mind-Bending', pick: (p) => p.filter((m) => has(m, /sci-?fi|mystery|thriller|fantasy|psycholog/i)) },
  { id: 'feel', label: 'Feel-Good', pick: (p) => p.filter((m) => has(m, /comedy|animation|family|romance|music/i)) },
  { id: 'fresh', label: 'Fresh Releases', pick: (p) => p.filter((m) => year(m) >= new Date().getFullYear() - 1).sort((a, b) => year(b) - year(a)) },
]

function Rail({ items }: { items: MediaSummary[] }) {
  const { inspect, selected } = useSelection()
  const track = useRef<HTMLDivElement>(null)
  const hovering = useRef<string | null>(null)
  const scroll = (dir: 1 | -1) => track.current?.scrollBy({ left: dir * track.current.clientWidth * 0.85, behavior: 'smooth' })
  return (
    <div className="group/rail relative">
      <div ref={track} className="chips-scroll -mx-1 flex snap-x gap-4 overflow-x-auto px-1 pb-2 pt-1">
        {items.map((m) => {
          const k = `${m.mediaType}/${m.id}`
          const on = selected?.id === m.id && selected.mediaType === m.mediaType
          return (
            <button
              key={k}
              type="button"
              onClick={() => inspect(m)}
              onMouseEnter={() => { hovering.current = k; void tintOf(m.poster).then((t) => hovering.current === k && hoverAmbient(t)) }}
              onMouseLeave={() => { hovering.current = null; hoverAmbient(null) }}
              aria-label={`Details for ${m.name}`}
              className={`group w-[148px] shrink-0 snap-start text-left sm:w-[164px] ${FOCUS} rounded-xl`}
            >
              <div className={`aspect-[2/3] overflow-hidden rounded-xl border bg-ink/[0.04] transition-transform duration-200 group-hover:scale-[1.04] ${on ? 'border-accent/85' : 'border-hairline-strong'}`}>
                <Art src={m.poster} alt="" fallback={m.name} />
              </div>
              <p className="mt-2 truncate text-[13px] font-medium text-ink">{m.name}</p>
              <p className="num truncate text-[11.5px] text-faint">{[m.releaseInfo, m.rating ? `★ ${m.rating.toFixed(1)}` : null].filter(Boolean).join(' · ')}</p>
            </button>
          )
        })}
      </div>
      <button type="button" aria-label="Scroll left" onClick={() => scroll(-1)} className={`absolute -left-3 top-[34%] hidden h-10 w-10 items-center justify-center rounded-full border border-white/[0.14] bg-[#090A0F]/80 text-white opacity-0 backdrop-blur-md transition-opacity group-hover/rail:opacity-100 focus-visible:opacity-100 md:flex ${FOCUS}`}><ChevronLeft className="h-5 w-5" /></button>
      <button type="button" aria-label="Scroll right" onClick={() => scroll(1)} className={`absolute -right-3 top-[34%] hidden h-10 w-10 items-center justify-center rounded-full border border-white/[0.14] bg-[#090A0F]/80 text-white opacity-0 backdrop-blur-md transition-opacity group-hover/rail:opacity-100 focus-visible:opacity-100 md:flex ${FOCUS}`}><ChevronRight className="h-5 w-5" /></button>
    </div>
  )
}

/** Mood chips over a horizontal poster rail. A collection picked from the bento replaces the mood until cleared. */
export function MoodRail({ pool, collection, onClear }: { pool: MediaSummary[]; collection: { title: string; items: MediaSummary[] } | null; onClear: () => void }) {
  const [mood, setMood] = useState(MOODS[0]?.id ?? '')
  const moods = useMemo(() => MOODS.map((m) => ({ ...m, items: m.pick([...pool]) })).filter((m) => m.items.length > 0), [pool])
  const active = moods.find((m) => m.id === mood) ?? moods[0]
  if (!collection && moods.length === 0) return null
  return (
    <section aria-label="Browse by mood" className="relative z-10 mb-10">
      <div className="mb-4 flex flex-wrap items-center gap-x-5 gap-y-3">
        <h2 className="font-editorial text-[24px] font-normal tracking-[-0.01em] text-ink">{collection ? collection.title : 'What are you in the mood for?'}</h2>
        {collection ? (
          <button type="button" onClick={onClear} className={`inline-flex items-center gap-1.5 rounded-full border border-hairline-strong px-3 py-1 text-[12.5px] text-ink-2 hover:text-ink ${FOCUS}`}><X className="h-3.5 w-3.5" aria-hidden="true" />Clear collection</button>
        ) : (
          <div role="tablist" aria-label="Mood" className="chips-scroll flex gap-2 overflow-x-auto">
            {moods.map((m) => {
              const on = m.id === active?.id
              return (
                <button key={m.id} type="button" role="tab" aria-selected={on} onClick={() => setMood(m.id)} className={`shrink-0 whitespace-nowrap rounded-full border px-4 py-1.5 text-[13px] font-medium backdrop-blur-xl transition-colors ${FOCUS} ${on ? 'border-accent bg-accent/20 text-ink shadow-[0_0_18px_-4px_var(--accent)]' : 'border-hairline bg-ink/[0.04] text-ink-2 hover:bg-ink/[0.08] hover:text-ink'}`}>
                  {m.label}
                </button>
              )
            })}
          </div>
        )}
      </div>
      <Rail key={collection?.title ?? active?.id} items={(collection?.items ?? active?.items ?? []).slice(0, 24)} />
    </section>
  )
}

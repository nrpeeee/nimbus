import type { CatalogRow } from '../../services/types'
import { Art } from '../../components/ui'

const FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'
// Asymmetric layout on a 4-column grid: one large feature, a tall tile, and smaller ones.
const SPANS = ['sm:col-span-2 sm:row-span-2', 'sm:row-span-2', '', '', 'sm:col-span-2']

/** Featured collections as an editorial bento: each home row becomes a tile; picking one fills the rail above. */
export function CollectionsBento({ rows, onPick }: { rows: CatalogRow[]; onPick: (r: CatalogRow) => void }) {
  const tiles = rows.filter((r) => r.items.length > 0).slice(0, SPANS.length)
  if (tiles.length < 3) return null
  return (
    <section aria-label="Featured collections" className="relative z-10 mb-10">
      <h2 className="mb-4 font-editorial text-[24px] font-normal tracking-[-0.01em] text-ink">Featured collections</h2>
      <div className="grid auto-rows-[150px] grid-cols-2 gap-3 sm:grid-cols-4 lg:gap-4">
        {tiles.map((r, i) => (
          <button key={`${r.providerId}|${r.catalogId}|${r.mediaType}`} type="button" onClick={() => onPick(r)} className={`group relative overflow-hidden rounded-2xl border border-hairline-strong bg-ink/[0.04] text-left ${SPANS[i]} ${FOCUS}`}>
            <div className="absolute inset-0 transition-transform duration-500 group-hover:scale-[1.05]"><Art src={r.items[0]?.poster} alt="" fallback={r.title} /></div>
            <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-[#090A0F]/95 via-[#090A0F]/45 to-[#090A0F]/10" />
            {i === 0 && (
              <div aria-hidden="true" className="absolute right-4 top-4 hidden gap-2 sm:flex">
                {r.items.slice(1, 4).map((m) => <div key={m.id} className="h-24 w-16 overflow-hidden rounded-lg border border-white/20 shadow-lg"><Art src={m.poster} alt="" fallback={m.name} /></div>)}
              </div>
            )}
            <div className="absolute inset-x-0 bottom-0 p-4">
              <p className="num text-[10.5px] uppercase tracking-[0.16em] text-white/65">{r.providerName} · {r.items.length} titles</p>
              <h3 className={`mt-1 font-editorial font-normal leading-tight text-white ${i === 0 ? 'text-[30px]' : 'text-[20px]'}`}>{r.title}</h3>
            </div>
          </button>
        ))}
      </div>
    </section>
  )
}

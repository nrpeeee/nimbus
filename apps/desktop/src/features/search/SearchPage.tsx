import { useEffect } from 'react'
import { useSearchParams } from 'react-router-dom'
import { AlertTriangle, Search } from 'lucide-react'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { typeLabel } from '../../services/format'
import { Carousel, Empty, ErrorNotice, PosterCard, SkeletonRow, listShape } from '../../components/ui'
import { BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE } from '../../components/glass'
import { Kbd } from '../../components/controls'
import { openPalette } from '../../components/CommandPalette'
import { RecentSearches } from './RecentSearches'

/** Every searchable add-on catalog's answer for `?q=`, one row per catalog. */
export function SearchPage() {
  const [params] = useSearchParams()
  const q = (params.get('q') ?? '').trim()
  // Nothing typed: nothing to ask the add-ons.
  const res = useAsync(() => (q ? api.search(q) : Promise.resolve([] as Awaited<ReturnType<typeof api.search>>)), [q])

  useEffect(() => {
    if (q) api.addSearch(q).catch(() => {})
  }, [q])

  if (!q) {
    return (
      <div className="space-y-6 pb-8">
        <div>
          <h1 className={PAGE_TITLE}>Search</h1>
          <p className={PAGE_SUB}>Movies and series across every installed catalog</p>
        </div>
        <Empty
          icon={<Search className="h-7 w-7 text-muted" aria-hidden="true" />}
          title="Type a title to search"
          action={
            <button type="button" data-nav className={BTN_PRIMARY_SM} onClick={openPalette}>
              Open search <Kbd className="border-canvas/20 bg-canvas/10 text-canvas shadow-none">Ctrl+K</Kbd>
            </button>
          }
        >
          Press Ctrl+K or use the search box above
        </Empty>
        <RecentSearches />
      </div>
    )
  }

  return (
    <div className="space-y-8 pb-8">
      <div>
        <h1 className={PAGE_TITLE}>Results for “{q}”</h1>
        <p className={PAGE_SUB}>From every extension catalog that supports search</p>
      </div>
      {res.loading && (
        <>
          <span className="sr-only" role="status">Searching</span>
          <SkeletonRow />
          <SkeletonRow />
        </>
      )}
      {res.error && <ErrorNotice error={res.error} onRetry={res.reload} />}
      {res.data && res.data.length === 0 && (
        <Empty title="No matches">Try a different title, or install an extension with a searchable catalog</Empty>
      )}
      {res.data?.map((g) => {
        const shape = listShape(g.items)
        return (
          <Carousel key={`${g.providerId}/${g.catalogName}/${g.mediaType}`} title={typeLabel(g.mediaType, true)} meta={`${g.catalogName} · ${g.providerName}`}>
            {g.error ? (
              <div className="flex w-full items-start gap-3 rounded-xl border border-warn/25 bg-warn/[0.08] p-4 text-sm text-mist">
                <AlertTriangle className="mt-0.5 h-4 w-4 flex-none text-warn" aria-hidden="true" />
                {g.error}
              </div>
            ) : g.items.length === 0 ? (
              <p className="text-sm text-muted">No matches in this catalog</p>
            ) : (
              g.items.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} shape={shape} withRating />)
            )}
          </Carousel>
        )
      })}
    </div>
  )
}

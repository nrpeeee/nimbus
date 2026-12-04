import { Link } from 'react-router-dom'
import { Play, Radio } from 'lucide-react'
import { api } from '../../services/api'
import type { MediaSummary } from '../../services/types'
import { titleHref, typeLabel } from '../../services/format'
import { useAppEvents, useAsync } from '../../app/state'
import { Art, Empty, ErrorNotice } from '../../components/ui'
import { BTN_GLASS_SM, BTN_PRIMARY_SM, PAGE_SUB, PAGE_TITLE } from '../../components/glass'
import { CatalogSelect, GenreChips, LoadMore } from './CatalogControls'
import { catalogKey, isLiveType, useCatalogBrowser } from './useCatalog'

/** The design's channel card: wide artwork with the live label, then the name, genres, description and two actions. */
function ChannelCard({ item }: { item: MediaSummary }) {
  const href = titleHref(item.mediaType, item.id, item.providerId)
  const meta = item.genres.join(' · ') || item.releaseInfo
  return (
    <article className="flex flex-col overflow-hidden rounded-[18px] nimbus-glass">
      <div className="relative aspect-video overflow-hidden bg-white/[0.02]">
        <Art src={item.poster} alt="" fallback={item.name} seed={`${item.mediaType}/${item.id}`} fit={item.posterShape === 'landscape' ? 'cover' : 'contain'} />
        <div aria-hidden="true" className="absolute inset-0 bg-gradient-to-t from-canvas/90 via-transparent to-transparent" />
        <span className="absolute bottom-3 left-4 inline-flex items-center gap-1.5 text-xs font-medium text-[#FF4D4D]">
          <Radio className="h-3.5 w-3.5" aria-hidden="true" />
          {typeLabel(item.mediaType)}
        </span>
      </div>
      <div className="flex flex-1 flex-col justify-between gap-4 p-5">
        <div>
          <h2 className="font-display text-xl font-bold text-pearl">{item.name}</h2>
          {meta && <p className="mt-1 text-xs tabular-nums text-muted">{meta}</p>}
          {item.description && <p className="mt-2.5 line-clamp-2 text-sm text-mist">{item.description}</p>}
        </div>
        <div className="flex items-center gap-2.5">
          <Link to={`${href}${item.providerId ? '&' : '?'}play=1`} data-nav className={`${BTN_PRIMARY_SM} flex-1 py-2.5 text-sm`} aria-label={`Tune in to ${item.name}`}>
            <Play className="h-4 w-4 fill-canvas" aria-hidden="true" />
            Tune In
          </Link>
          <Link to={href} data-nav className={`${BTN_GLASS_SM} py-2.5 text-sm`} aria-label={`Streams for ${item.name}`}>
            Streams
          </Link>
        </div>
      </div>
    </article>
  )
}

/**
 * Live channels: the add-ons' TV and channel catalogs. The rail shows this page only when an add-on provides one;
 * opened without any (an add-on was just removed), it says so and points to Extensions.
 */
export function LivePage() {
  const catalogs = useAsync(() => api.discoverCatalogs(), [])
  useAppEvents((e) => {
    if (e.kind === 'providersChanged') catalogs.reload()
  })
  const list = (catalogs.data ?? []).filter((x) => isLiveType(x.catalog.mediaType))
  const b = useCatalogBrowser(list)

  const header = (
    <header className="flex flex-col justify-between gap-4 sm:flex-row sm:items-end">
      <div>
        <h1 className={PAGE_TITLE}>Live Channels</h1>
        <p className={PAGE_SUB}>Channels and live TV from your extensions.</p>
      </div>
      {list.length > 1 && <CatalogSelect catalogs={list} value={b.selected ? catalogKey(b.selected) : null} onChange={b.select} />}
    </header>
  )

  if (catalogs.error) return <ErrorNotice error={catalogs.error} onRetry={catalogs.reload} />
  const loadingAll = (catalogs.loading && !catalogs.data) || (b.loading && b.items.length === 0)
  return (
    <div className="space-y-8 pb-14">
      {header}
      {!loadingAll && list.length === 0 ? (
        <Empty
          icon={<Radio className="h-7 w-7 text-muted" aria-hidden="true" />}
          title="No live channel catalogs"
          action={<Link className={BTN_PRIMARY_SM} to="/addons">Open Extensions</Link>}
        >
          Install or enable an extension that provides TV or channel catalogs.
        </Empty>
      ) : (
        <>
          <GenreChips selected={b.selected} genre={b.genre} onChange={b.setGenre} />
          {b.error && <ErrorNotice error={b.error} onRetry={b.reload} />}
          {loadingAll ? (
            <div className="grid grid-cols-1 gap-6 md:grid-cols-2 xl:grid-cols-3" aria-hidden="true">
              <span className="sr-only" role="status">Loading</span>
              {Array.from({ length: 6 }, (_, i) => (
                <div key={i} className="h-[340px] animate-pulse rounded-[18px] bg-white/[0.05]" />
              ))}
            </div>
          ) : !b.error && b.items.length === 0 ? (
            <Empty title="No channels here">Try another genre or catalog.</Empty>
          ) : (
            <div className="grid grid-cols-1 gap-6 md:grid-cols-2 xl:grid-cols-3">
              {b.items.map((m) => (
                <ChannelCard key={`${m.mediaType}/${m.id}`} item={m} />
              ))}
            </div>
          )}
          <LoadMore loading={b.loading} hasMore={b.hasMore} count={b.items.length} onMore={b.loadMore} />
        </>
      )}
    </div>
  )
}

import { useEffect, useMemo, useState } from 'react'
import { api } from '../../services/api'
import type { CatalogRow, MediaType } from '../../services/types'
import { useAppEvents, useAsync, useToast } from '../../app/state'
import { useSelection } from '../../app/selection'
import { addTitles } from '../../services/titleIndex'
import { HeroSpotlight } from './HeroSpotlight'
import { ContinueRow } from './ContinueRow'
import { MoodRail } from './MoodRail'
import { CollectionsBento } from './CollectionsBento'
import { CatalogBrowser } from './CatalogBrowser'
import { Welcome } from '../home/HomePage'

/**
 * Home (Discover), Movies and Series: a full-bleed spotlight of five featured titles, Continue Watching (Home only),
 * mood chips over a poster rail, featured collections, then the full catalog grid. Details open in a slide-over.
 */
export function BrowsePage({ kind, home = false }: { kind: MediaType | 'auto'; home?: boolean }) {
  const { select } = useSelection()
  const toast = useToast()
  const data = useAsync(() => api.home(), [])
  const providers = useAsync(() => api.providers(), [])
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') data.reload()
    if (e.kind === 'providersChanged') {
      providers.reload()
      data.reload()
    }
  })
  const [collection, setCollection] = useState<CatalogRow | null>(null)

  // A page of its own starts with nothing open.
  useEffect(() => {
    select(null)
    setCollection(null)
    return () => select(null)
  }, [select, kind])

  const cw = home ? (data.data?.continueWatching ?? []) : []
  const rows = useMemo(() => (data.data?.rows ?? []).filter((r) => kind === 'auto' || r.mediaType === kind), [data.data, kind])
  const pool = useMemo(() => {
    const seen = new Set<string>()
    return rows.flatMap((r) => r.items).filter((m) => (seen.has(`${m.mediaType}/${m.id}`) ? false : (seen.add(`${m.mediaType}/${m.id}`), true)))
  }, [rows])
  const featured = useMemo(() => pool.filter((m) => m.poster).slice(0, 5), [pool])
  useEffect(() => { if (home) addTitles(cw.map((e) => e.summary)) }, [home, cw])

  if (home && providers.data && providers.data.length === 0) return <Welcome onInstalled={() => { providers.reload(); data.reload() }} />
  // Movies and TV Shows are focused browse pages: a compact editorial banner, filter pills and the poster grid.
  if (!home) return <CatalogBrowser kind={kind} />
  return (
    <>
      <HeroSpotlight items={featured} />
      {home && (
        <ContinueRow
          entries={cw}
          onHide={(e) => api.hideFromContinue(e.summary.id).then(data.reload).catch(() => toast('error', 'Could not update'))}
        />
      )}
      <MoodRail pool={pool} collection={collection ? { title: collection.title, items: collection.items } : null} onClear={() => setCollection(null)} />
      <CollectionsBento rows={rows} onPick={setCollection} />
      <CatalogBrowser kind={kind} />
    </>
  )
}

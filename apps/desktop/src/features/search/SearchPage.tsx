import { useSearchParams } from 'react-router-dom'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { typeLabel } from '../../services/format'
import { Empty, ErrorNotice, isWide, PosterCard, Row, SkeletonRow } from '../../components/ui'
import * as Icon from '../../components/Icons'

export function SearchPage() {
  const [params] = useSearchParams()
  const q = (params.get('q') ?? '').trim()
  // Nothing typed: nothing to ask the add-ons.
  const res = useAsync(() => (q ? api.search(q) : Promise.resolve([] as Awaited<ReturnType<typeof api.search>>)), [q])

  if (!q) {
    return (
      <>
        <div className="page-head">
          <div>
            <h1>Search</h1>
            <p>Press Ctrl+K or use the search bar above to search across your add-ons.</p>
          </div>
        </div>
        <Empty title="Type a title to search">Search movies and series across every installed catalog.</Empty>
      </>
    )
  }

  return (
    <>
      <div className="page-head">
        <div>
          <h1>Results for “{q}”</h1>
          <p>Searched every add-on catalog that supports search.</p>
        </div>
      </div>
      {res.loading && (
        <>
          <span className="sr-only" role="status">Searching</span>
          <SkeletonRow />
          <SkeletonRow />
        </>
      )}
      {res.error && <ErrorNotice error={res.error} onRetry={res.reload} />}
      {res.data && res.data.length === 0 && <Empty title="No matches">Try a different title, or install an add-on with a searchable catalog.</Empty>}
      {res.data?.map((g) => (
        <section className="section" key={`${g.providerId}/${g.catalogName}/${g.mediaType}`}>
          <div className="section-title">
            <h2>{typeLabel(g.mediaType, true)}</h2>
            <span className="sub">{g.catalogName} · {g.providerName}</span>
          </div>
          {g.error ? (
            <div className="notice warn"><Icon.Alert /><div className="grow">{g.error}</div></div>
          ) : (
            <Row className={isWide(g.items) ? 'wide' : ''}>{g.items.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} />)}</Row>
          )}
        </section>
      ))}
    </>
  )
}

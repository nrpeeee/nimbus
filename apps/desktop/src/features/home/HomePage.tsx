import { useEffect, useState } from 'react'
import { Link } from 'react-router-dom'
import { api, isAppError } from '../../services/api'
import { episodeLine, fmtTime, pct, titleHref, typeLabel } from '../../services/format'
import type { CatalogRow, WatchEntry } from '../../services/types'
import { useAppEvents, useAsync, useSettings, useToast } from '../../app/state'
import { arrangeRows, moveRow, pickFeatured, rowKey } from './layout'
import { Hero } from './Hero'
import { useDetails } from '../../services/detailsCache'
import { isSkipped, skipFeatured, useUserLists } from '../../services/userLists'
import { addTitles } from '../../services/titleIndex'
import { NimbusLogo } from '../../components/NimbusLogo'
import { Art, ErrorNotice, HomeSkeleton, Row } from '../../components/ui'
import { QuickAdd, RankCard, TileMeta, WideCard } from '../../components/Cards'
import { useProfiles } from '../../app/profiles'
import * as Icon from '../../components/Icons'

export const CINEMETA_URL = 'https://v3-cinemeta.strem.io/manifest.json'

function ContinueCard({ entry, onHide }: { entry: WatchEntry; onHide: () => void }) {
  const { summary: s, progress: p } = entry
  // The card is wide: use the episode's own still for a series, the wide backdrop for a movie, and the poster only
  // when neither exists. Wait for the details first so the poster never shows and then swaps.
  const details = useDetails(s)
  const d = details.data?.details
  const video = s.mediaType === 'series' ? d?.videos.find((v) => v.id === p.key.videoId) : undefined
  const image = details.settled ? (video?.thumbnail ?? d?.background ?? s.poster) : undefined
  const sub = episodeLine(video) ?? entry.videoTitle
  return (
    <Link className="cw-card" to={titleHref(s.mediaType, s.id, s.providerId)} title={`Continue ${s.name}`}>
      {details.settled ? <Art src={image} alt="" fallback="" /> : <div className="skel cw-skel" aria-hidden="true" />}
      <div className="cw-play"><Icon.Play /></div>
      <button
        className="cw-remove"
        aria-label={`Remove ${s.name} from Continue Watching`}
        onClick={(e) => {
          e.preventDefault()
          e.stopPropagation()
          onHide()
        }}
      >
        <Icon.X />
      </button>
      <div className="cw-info">
        <div className="cw-text">
          <div className="t">{s.name}</div>
          {sub ? <div className="s">{sub}</div> : <TileMeta item={s} />}
          {p.durationMs > 0 && <span className="cw-left">{fmtTime(Math.max(0, p.durationMs - p.positionMs))} left</span>}
        </div>
        <QuickAdd item={s} known={details.data?.favorite} />
      </div>
      <div className="progress-track"><div className="progress-fill" style={{ width: `${pct(p.positionMs, p.durationMs)}%` }} /></div>
    </Link>
  )
}

export function Welcome({ onInstalled }: { onInstalled: () => void }) {
  const toast = useToast()
  const [busy, setBusy] = useState(false)
  const installCinemeta = async () => {
    setBusy(true)
    try {
      await api.installProvider(CINEMETA_URL)
      toast('ok', 'Cinemeta installed')
      onInstalled()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Install failed')
    } finally {
      setBusy(false)
    }
  }
  return (
    <div className="welcome">
      <NimbusLogo size={84} className="hero-mark" />
      <h1>Welcome to <span className="grad-text">Nimbus</span></h1>
      <p>Nimbus doesn't come with content. Add catalogs and sources from add-ons you trust. Your library and progress stay on this device.</p>
      <div className="welcome-cards">
        <div className="card welcome-card">
          <div className="ico"><Icon.Film /></div>
          <h3>Official catalog</h3>
          <p>Cinemeta adds movie and series catalogs, search and details. It provides metadata only, no streams.</p>
          <button className="btn primary sm" onClick={installCinemeta} disabled={busy}>{busy ? 'Installing…' : 'Install Cinemeta'}</button>
        </div>
        <div className="card welcome-card">
          <div className="ico v"><Icon.Puzzle /></div>
          <h3>Any add-on by URL</h3>
          <p>Paste an extension manifest URL. You'll see what it can do before installing.</p>
          <Link className="btn sm" to="/addons">Open Add-ons</Link>
        </div>
        <div className="card welcome-card">
          <div className="ico"><Icon.Terminal /></div>
          <h3>Try the test provider</h3>
          <p>Run <code className="mono">cargo run -p nimbus-test-fixtures</code> and add <code className="mono">http://127.0.0.1:7878/stremio/manifest.json</code>.</p>
          <Link className="btn sm" to="/addons?url=http%3A%2F%2F127.0.0.1%3A7878%2Fstremio%2Fmanifest.json">Add it</Link>
        </div>
      </div>
    </div>
  )
}

function Customize({ rows, onDone }: { rows: CatalogRow[]; onDone: () => void }) {
  const { settings, save } = useSettings()
  const toast = useToast()
  if (!settings) return null
  const { all } = arrangeRows(rows, settings.homeRowOrder, settings.homeRowsHidden)
  const keys = all.map(rowKey)
  const hidden = new Set(settings.homeRowsHidden)
  const update = (patch: Partial<typeof settings>) => save({ ...settings, ...patch }).catch(() => toast('error', 'Could not save the layout'))
  const toggle = (k: string) => update({ homeRowsHidden: hidden.has(k) ? settings.homeRowsHidden.filter((x) => x !== k) : [...settings.homeRowsHidden, k] })
  return (
    <section className="card home-edit" aria-label="Customize Home">
      <div className="home-edit-head">
        <h2>Customize Home</h2>
        <span className="faint">Saved for this profile on this device.</span>
        <span style={{ flex: 1 }} />
        <button className="btn sm" onClick={onDone}>Done</button>
      </div>
      <label className="check">
        <input type="checkbox" checked={settings.homeShowFeatured} onChange={(e) => update({ homeShowFeatured: e.target.checked })} /> Featured banner
      </label>
      <label className="check">
        <input type="checkbox" checked={settings.homeShowContinue} onChange={(e) => update({ homeShowContinue: e.target.checked })} /> Continue watching
      </label>
      <ol className="home-edit-rows">
        {all.map((r, i) => {
          const k = keys[i]
          if (k === undefined) return null
          const off = hidden.has(k)
          return (
            <li key={k} className={off ? 'off' : undefined}>
              <span className="name">{r.title} <span className="faint">{r.providerName} · {typeLabel(r.mediaType, true)}</span></span>
              <button className="btn sm ghost" disabled={i === 0} aria-label={`Move ${r.title} up`} onClick={() => update({ homeRowOrder: moveRow(keys, k, -1) })}>↑</button>
              <button className="btn sm ghost" disabled={i === all.length - 1} aria-label={`Move ${r.title} down`} onClick={() => update({ homeRowOrder: moveRow(keys, k, 1) })}>↓</button>
              <button className="btn sm" aria-pressed={!off} onClick={() => toggle(k)}>{off ? 'Show' : 'Hide'}</button>
            </li>
          )
        })}
      </ol>
      <button
        className="btn sm ghost"
        onClick={() => update({ homeRowOrder: [], homeRowsHidden: [], homeShowFeatured: true, homeShowContinue: true })}
      >
        Reset to default
      </button>
    </section>
  )
}

export function HomePage() {
  const { settings } = useSettings()
  const lists = useUserLists()
  const { active } = useProfiles()
  const [editing, setEditing] = useState(false)
  const home = useAsync(() => api.home(), [])
  const providers = useAsync(() => api.providers(), [])
  const toast = useToast()
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') home.reload()
    if (e.kind === 'providersChanged') {
      providers.reload()
      home.reload()
    }
  })

  // Everything Home shows goes into the title index, so the command palette finds it instantly.
  useEffect(() => {
    if (!home.data) return
    addTitles(home.data.continueWatching.map((e) => e.summary))
    home.data.rows.forEach((r) => addTitles(r.items))
  }, [home.data])

  if (home.loading && !home.data) return <HomeSkeleton />
  if (home.error) return <ErrorNotice error={home.error} onRetry={home.reload} />
  if (providers.data && providers.data.length === 0) return <Welcome onInstalled={() => { providers.reload(); home.reload() }} />
  const data = home.data!
  const layout = arrangeRows(data.rows, settings?.homeRowOrder ?? [], settings?.homeRowsHidden ?? [])
  // Titles skipped from Featured stay out of it for a week.
  const featured = settings?.homeShowFeatured === false ? [] : pickFeatured(layout.shown.map((r) => ({ ...r, items: r.items.filter((m) => !isSkipped(lists, m)) })))
  // A catalog already in popularity order gets the ranked treatment, as the third row.
  const ranked = layout.shown.find((r) => !r.error && r.items.length >= 10 && /popular|top|trending/i.test(r.title))
  const titleCounts = new Map<string, number>()
  layout.shown.forEach((r) => titleCounts.set(r.title, (titleCounts.get(r.title) ?? 0) + 1))
  /** "Popular", or "Popular Movies" when another row has the same name. */
  const label = (r: CatalogRow) => ((titleCounts.get(r.title) ?? 0) > 1 ? `${r.title} ${typeLabel(r.mediaType, true)}` : r.title)
  const seeAll = (r: CatalogRow) => `/discover?provider=${encodeURIComponent(r.providerId)}&catalog=${encodeURIComponent(r.catalogId)}&type=${r.mediaType}`
  const top = ranked && (
    <section className="section home-row rank-row" key="ranked">
      <div className="section-title">
        <h2>Top 10 {typeLabel(ranked.mediaType, true).toLowerCase()} on {ranked.providerName}</h2>
        <Link className="see-all" to={seeAll(ranked)}>Explore all <Icon.ChevronRight /></Link>
      </div>
      <Row className="rank-scroll">
        {ranked.items.slice(0, 10).map((m, i) => <RankCard key={m.id} item={m} rank={i + 1} />)}
      </Row>
    </section>
  )
  const rows = layout.shown.map((r) => (
    <section className="section home-row" key={`${r.providerId}/${r.mediaType}/${r.catalogId}`}>
      <div className="section-title">
        <h2>{label(r)}</h2>
        {r.stale && <span className="chip warn"><Icon.Wifi /> Offline copy</span>}
        {!r.error && <Link className="see-all" to={seeAll(r)}>Explore all <Icon.ChevronRight /></Link>}
      </div>
      {r.error ? (
        <div className="notice warn"><Icon.Alert /><div className="grow">{r.error}</div></div>
      ) : r.items.length === 0 ? (
        <p className="muted">Nothing here yet.</p>
      ) : (
        <Row className="home-scroll">
          {r.items.map((m) => <WideCard key={m.id} item={m} />)}
        </Row>
      )}
    </section>
  ))
  const cw = settings?.homeShowContinue !== false && data.continueWatching.length > 0 && (
    <section className="section home-row" key="continue">
      <div className="section-title">
        <h2>{active ? `Continue watching for ${active.name}` : 'Continue watching'}</h2>
        <Link className="see-all" to="/library">Library <Icon.ChevronRight /></Link>
      </div>
      <Row className="home-scroll cw-scroll">
        {data.continueWatching.map((e) => (
          <ContinueCard
            key={`${e.summary.mediaType}/${e.summary.id}`}
            entry={e}
            onHide={() => api.hideFromContinue(e.summary.id).then(home.reload).catch(() => toast('error', 'Could not update'))}
          />
        ))}
      </Row>
    </section>
  )
  // Continue watching leads the feed; the ranked row comes third.
  const feed = [cw, ...rows].filter(Boolean)
  if (top) feed.splice(Math.min(2, feed.length), 0, top)

  return (
    <>
      {featured.length > 0 && <Hero items={featured} onSkip={skipFeatured} />}
      <div className={`home-rows${featured.length > 0 ? ' under-hero' : ''}`}>{feed}</div>
      {/* Layout controls close the feed, grouped with the editor they open */}
      {editing && <Customize rows={data.rows} onDone={() => setEditing(false)} />}
      <div className="home-tools">
        <button className="btn ghost sm pill" onClick={() => setEditing((v) => !v)} aria-expanded={editing}>
          <Icon.Layers /> {editing ? 'Close layout editor' : 'Customize Home'}
        </button>
      </div>
    </>
  )
}

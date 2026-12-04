import { useEffect, useMemo, useState } from 'react'
import { Link } from 'react-router-dom'
import { AlertTriangle, ArrowDown, ArrowUp, ChevronRight, Film, Puzzle, SlidersHorizontal, Terminal, WifiOff } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import { episodeLine, fmtRemaining, titleHref, typeLabel } from '../../services/format'
import type { CatalogRow, MediaSummary, WatchEntry } from '../../services/types'
import { useAppEvents, useAsync, useSettings, useToast } from '../../app/state'
import { arrangeRows, moveRow, pickFeatured, rowKey } from './layout'
import { Hero } from './Hero'
import { invalidateDetails, useDetails } from '../../services/detailsCache'
import { addTitles } from '../../services/titleIndex'
import { NimbusLogo } from '../../components/NimbusLogo'
import { SwitchRow } from '../../components/controls'
import { Carousel, ErrorNotice, HomeSkeleton, PosterCard, listShape } from '../../components/ui'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, SECTION_TITLE } from '../../components/glass'

export const CINEMETA_URL = 'https://v3-cinemeta.strem.io/manifest.json'

/** Room at the top of Home for the floating back/forward and search controls, which sit over the hero. */
const UNDER_TOP_ACTIONS = 'pt-20'

/**
 * A Continue Watching card: wide, with the episode's own still for a series, the wide backdrop for a movie, and the
 * poster only when neither exists. It waits for the details first so the poster never shows and then swaps. Opening
 * it resumes playback where it stopped.
 */
function ContinueCard({ entry, onHide }: { entry: WatchEntry; onHide: () => void }) {
  const { summary: s, progress: p } = entry
  const details = useDetails(s)
  const d = details.data?.details
  const video = s.mediaType === 'series' ? d?.videos.find((v) => v.id === p.key.videoId) : undefined
  const left = p.durationMs > 0 ? fmtRemaining(p.positionMs, p.durationMs) : null
  const episode = episodeLine(video) ?? entry.videoTitle
  const sub = [episode, left].filter(Boolean).join(' · ') || null
  if (!details.settled)
    return <div aria-hidden="true" className="aspect-video w-[290px] shrink-0 animate-pulse rounded-[14px] bg-white/[0.05] sm:w-[332px] lg:w-[366px]" />
  const href = titleHref(s.mediaType, s.id, s.providerId)
  return (
    <PosterCard
      item={s}
      shape="landscape"
      image={video?.thumbnail ?? d?.background ?? s.poster ?? null}
      sub={sub}
      progress={p}
      href={`${href}${s.providerId ? '&' : '?'}play=1`}
      label={`Resume ${s.name}${episode ? `, ${episode}` : ''}${left ? `, ${left}` : ''}`}
      onRemove={onHide}
    />
  )
}

/** First run, no add-ons yet: what Nimbus is and three ways to get content into it. */
function Welcome({ onInstalled }: { onInstalled: () => void }) {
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
  const card = 'flex flex-col items-start gap-3 rounded-[18px] p-6 text-left nimbus-glass'
  const icon = 'flex h-10 w-10 items-center justify-center rounded-xl bg-celeste/15 text-celeste'
  return (
    <div className={`mx-auto flex max-w-5xl flex-col items-center pb-14 text-center ${UNDER_TOP_ACTIONS}`}>
      <NimbusLogo size={84} decorative />
      <h1 className="mt-6 font-display text-4xl font-extrabold tracking-tight text-pearl sm:text-5xl">
        Welcome to <span className="bg-gradient-to-r from-celeste-soft to-celeste bg-clip-text text-transparent">Nimbus</span>
      </h1>
      <p className="mt-3 max-w-xl text-sm leading-relaxed text-mist sm:text-base">
        Nimbus doesn't come with content. Add catalogs and sources from add-ons you trust. Your library and progress stay on this device.
      </p>
      <div className="mt-10 grid w-full gap-5 md:grid-cols-3">
        <div className={card}>
          <span className={icon}><Film className="h-5 w-5" aria-hidden="true" /></span>
          <h2 className="font-display text-lg font-semibold text-pearl">Official Stremio catalog</h2>
          <p className="flex-1 text-sm text-muted">Cinemeta adds movie and series catalogs, search and details. It provides metadata only, no streams.</p>
          <button type="button" className={BTN_PRIMARY_SM} onClick={installCinemeta} disabled={busy}>
            {busy ? 'Installing…' : 'Install Cinemeta'}
          </button>
        </div>
        <div className={card}>
          <span className={icon}><Puzzle className="h-5 w-5" aria-hidden="true" /></span>
          <h2 className="font-display text-lg font-semibold text-pearl">Any add-on by URL</h2>
          <p className="flex-1 text-sm text-muted">Paste a Stremio add-on manifest or a Nimbus provider URL. You'll see what it can do before installing.</p>
          <Link className={BTN_GLASS_SM} to="/addons">Open Extensions</Link>
        </div>
        <div className={card}>
          <span className={icon}><Terminal className="h-5 w-5" aria-hidden="true" /></span>
          <h2 className="font-display text-lg font-semibold text-pearl">Try the test provider</h2>
          <p className="flex-1 text-sm text-muted">
            Run <code className="font-mono text-xs text-mist">cargo run -p nimbus-test-fixtures</code> and add{' '}
            <code className="break-all font-mono text-xs text-mist">http://127.0.0.1:7878/stremio/manifest.json</code>.
          </p>
          <Link className={BTN_GLASS_SM} to="/addons?url=http%3A%2F%2F127.0.0.1%3A7878%2Fstremio%2Fmanifest.json">Add it</Link>
        </div>
      </div>
    </div>
  )
}

/** Choose which rows Home shows and in what order, and whether the hero and Continue Watching appear. */
function Customize({ rows, onDone }: { rows: CatalogRow[]; onDone: () => void }) {
  const { settings, save } = useSettings()
  const toast = useToast()
  if (!settings) return null
  const { all } = arrangeRows(rows, settings.homeRowOrder, settings.homeRowsHidden)
  const keys = all.map(rowKey)
  const hidden = new Set(settings.homeRowsHidden)
  const update = (patch: Partial<typeof settings>) => save({ ...settings, ...patch }).catch(() => toast('error', 'Could not save the layout'))
  const toggle = (k: string) => update({ homeRowsHidden: hidden.has(k) ? settings.homeRowsHidden.filter((x) => x !== k) : [...settings.homeRowsHidden, k] })
  const icon = 'flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-pearl disabled:cursor-not-allowed disabled:opacity-30 nimbus-focus'
  return (
    <section id="customize-home" aria-label="Customize Home" className="rounded-[18px] p-6 nimbus-glass-elevated">
      <div className="mb-5 flex flex-wrap items-center gap-3">
        <div className="flex-1">
          <h2 className={SECTION_TITLE}>Customize Home</h2>
          <p className="mt-0.5 text-xs text-faint">Saved for this profile on this device.</p>
        </div>
        <button
          type="button"
          className={BTN_GHOST_SM}
          onClick={() => update({ homeRowOrder: [], homeRowsHidden: [], homeShowFeatured: true, homeShowContinue: true })}
        >
          Reset to default
        </button>
        <button type="button" className={BTN_PRIMARY_SM} onClick={onDone}>Done</button>
      </div>
      <div className="mb-5 grid gap-3 sm:grid-cols-2">
        <SwitchRow checked={settings.homeShowFeatured} onChange={(v) => update({ homeShowFeatured: v })}>Featured showcase</SwitchRow>
        <SwitchRow checked={settings.homeShowContinue} onChange={(v) => update({ homeShowContinue: v })}>Continue Watching</SwitchRow>
      </div>
      <ol className="divide-y divide-white/[0.06] overflow-hidden rounded-xl border border-white/[0.08]">
        {all.map((r, i) => {
          const k = keys[i]
          if (k === undefined) return null
          const off = hidden.has(k)
          return (
            <li key={k} className={`flex items-center gap-2 px-4 py-2.5 ${off ? 'opacity-55' : ''}`}>
              <span className="min-w-0 flex-1 truncate text-sm text-pearl">
                {r.title} <span className="text-xs text-faint">{r.providerName} · {typeLabel(r.mediaType, true)}</span>
              </span>
              <button type="button" className={icon} disabled={i === 0} aria-label={`Move ${r.title} up`} onClick={() => update({ homeRowOrder: moveRow(keys, k, -1) })}>
                <ArrowUp className="h-4 w-4" aria-hidden="true" />
              </button>
              <button type="button" className={icon} disabled={i === all.length - 1} aria-label={`Move ${r.title} down`} onClick={() => update({ homeRowOrder: moveRow(keys, k, 1) })}>
                <ArrowDown className="h-4 w-4" aria-hidden="true" />
              </button>
              <button type="button" className={`${BTN_GLASS_SM} w-16`} aria-pressed={!off} aria-label={`${off ? 'Show' : 'Hide'} ${r.title}`} onClick={() => toggle(k)}>
                {off ? 'Show' : 'Hide'}
              </button>
            </li>
          )
        })}
      </ol>
    </section>
  )
}

function CatalogSection({ row }: { row: CatalogRow }) {
  const seeAll = `/discover?provider=${encodeURIComponent(row.providerId)}&catalog=${encodeURIComponent(row.catalogId)}&type=${row.mediaType}`
  const shape = listShape(row.items)
  return (
    <Carousel
      title={row.title}
      meta={
        <>
          <span>{row.providerName} · {typeLabel(row.mediaType, true)}</span>
          {row.stale && (
            <span className="inline-flex items-center gap-1 rounded-md border border-warn/25 bg-warn/10 px-1.5 py-0.5 text-[11px] font-medium text-warn">
              <WifiOff className="h-3 w-3" aria-hidden="true" /> Offline copy
            </span>
          )}
        </>
      }
      actions={
        !row.error &&
        row.items.length > 0 && (
          <Link className={BTN_GHOST_SM} to={seeAll} aria-label={`See all of ${row.title}`}>
            See all <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
          </Link>
        )
      }
    >
      {row.error ? (
        <div className="flex w-full items-start gap-3 rounded-2xl border border-warn/25 bg-warn/[0.08] p-4 text-sm text-mist">
          <AlertTriangle className="mt-0.5 h-4 w-4 flex-none text-warn" aria-hidden="true" />
          {row.error}
        </div>
      ) : row.items.length === 0 ? (
        <p className="text-sm text-muted">Nothing here yet.</p>
      ) : (
        row.items.map((m) => <PosterCard key={`${m.mediaType}/${m.id}`} item={m} shape={shape} />)
      )}
    </Carousel>
  )
}

export function HomePage() {
  const { settings } = useSettings()
  const [editing, setEditing] = useState(false)
  const home = useAsync(() => api.home(), [])
  const providers = useAsync(() => api.providers(), [])
  const library = useAsync(() => api.library(), [])
  const toast = useToast()
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged') {
      home.reload()
      library.reload()
    }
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

  const favorites = useMemo(() => new Set((library.data?.favorites ?? []).map((f) => `${f.mediaType}/${f.id}`)), [library.data])
  const toggleFavorite = (item: MediaSummary, favorite: boolean) =>
    api
      .setFavorite(item.mediaType, item.id, favorite)
      .then(() => {
        invalidateDetails(item)
        library.reload()
        toast('ok', favorite ? `Added ${item.name} to Library` : `Removed ${item.name} from Library`)
      })
      .catch(() => toast('error', 'Could not update the Library'))

  if (home.loading && !home.data)
    return <HomeSkeleton />
  if (home.error)
    return (
      <div className={UNDER_TOP_ACTIONS}>
        <ErrorNotice error={home.error} onRetry={home.reload} />
      </div>
    )
  if (providers.data && providers.data.length === 0)
    return (
      <Welcome
        onInstalled={() => {
          providers.reload()
          home.reload()
        }}
      />
    )
  const data = home.data!
  const layout = arrangeRows(data.rows, settings?.homeRowOrder ?? [], settings?.homeRowsHidden ?? [])
  const featured = settings?.homeShowFeatured === false ? [] : pickFeatured(layout.shown)
  const showContinue = settings?.homeShowContinue !== false && data.continueWatching.length > 0

  return (
    <div className={`space-y-10 pb-14 ${featured.length > 0 ? '' : UNDER_TOP_ACTIONS}`}>
      {featured.length > 0 && <Hero items={featured} favorites={favorites} onToggleFavorite={toggleFavorite} />}

      {showContinue && (
        <Carousel title="Continue Watching">
          {data.continueWatching.map((e) => (
            <ContinueCard
              key={`${e.summary.mediaType}/${e.summary.id}`}
              entry={e}
              onHide={() => api.hideFromContinue(e.summary.id).then(home.reload).catch(() => toast('error', 'Could not update'))}
            />
          ))}
        </Carousel>
      )}

      {layout.shown.map((r) => (
        <CatalogSection key={rowKey(r)} row={r} />
      ))}

      {/* At the end of the rows, where rearranging them is the next thing to want. */}
      <div className="flex justify-center">
        <button type="button" className={BTN_GLASS_SM} onClick={() => setEditing((v) => !v)} aria-expanded={editing} aria-controls="customize-home">
          <SlidersHorizontal className="h-3.5 w-3.5" aria-hidden="true" />
          {editing ? 'Close customization' : 'Customize Home'}
        </button>
      </div>
      {editing && <Customize rows={data.rows} onDone={() => setEditing(false)} />}
    </div>
  )
}

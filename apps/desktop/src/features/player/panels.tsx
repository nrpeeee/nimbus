// The player's own panels: audio and subtitles, episodes, and title info with live playback stats.
import { Suspense, lazy, useEffect, useMemo, useRef, useState, type HTMLAttributes } from 'react'
import { AudioLines, Captions, Play } from 'lucide-react'
import { api, inTauri, isAppError } from '../../services/api'
import { episodeLabel } from '../../services/format'
import type { NowPlayingInfo, PlaybackStats, PlayerSnapshot, Video } from '../../services/types'
import { usePlayerActions, useToast } from '../../app/state'
import { Spinner } from '../../components/ui'
import { BTN_GHOST_SM, BTN_GLASS_SM } from '../../components/glass'
import { DelayStepper, Option, Panel, PanelHeading, trackName } from './parts'
import { fileToBase64, packVobSub, planSubtitleFiles } from './subtitleFiles'
import { startEpisode } from './useNextEpisode'

type Common = { onClose: () => void; fail: (e: unknown) => void; controlsProps?: HTMLAttributes<HTMLElement>; className?: string }

/** Audio track and delay, subtitle track, your own subtitle file, subtitle delay. */
export function TracksPanel({ s, onClose, fail, controlsProps, className, allowFiles = true }: Common & { s: PlayerSnapshot; allowFiles?: boolean }) {
  const toast = useToast()
  const fileInput = useRef<HTMLInputElement>(null)
  const audio = s.tracks.filter((t) => t.kind === 'audio')
  const subs = s.tracks.filter((t) => t.kind === 'subtitle')
  const subsOff = !subs.some((t) => t.selected)

  // A subtitle file from disk: read it here (the player can't be handed a path from the page) and send it over.
  const pickSubtitleFile = async (file: File | undefined) => {
    if (!file) return
    try {
      await api.addSubtitleFile(file.name, await fileToBase64(file))
      toast('ok', `Loaded ${file.name}`)
    } catch (e) {
      fail(e)
    }
  }
  // One text file goes as is; a VobSub .idx and .sub chosen together go as a pair.
  const pickSubtitleFiles = async (list: FileList | null) => {
    const files = list ? Array.from(list) : []
    const plan = planSubtitleFiles(files)
    if (plan.kind === 'error') return toast('error', plan.message)
    if (plan.kind === 'single') return pickSubtitleFile(files[plan.index])
    try {
      const [idx, pics] = [files[plan.idx], files[plan.sub]]
      if (!idx || !pics) return
      if (inTauri) await api.addVobSubPacked(await packVobSub(idx, pics))
      else await api.addVobSub(idx.name, await fileToBase64(idx), pics.name, await fileToBase64(pics))
      toast('ok', `Loaded ${idx.name.replace(/\.idx$/i, '')} (VobSub)`)
    } catch (e) {
      fail(e)
    }
  }

  return (
    <Panel title="Audio & subtitles" label="Audio and subtitles" onClose={onClose} className={className} {...controlsProps}>
      <PanelHeading icon={<AudioLines className="h-4 w-4" aria-hidden="true" />}>Audio</PanelHeading>
      {audio.length === 0 && <p className="text-xs text-muted">No audio tracks yet</p>}
      <div className="space-y-1.5">
        {audio.map((t) => (
          <Option key={t.id} on={t.selected} onClick={() => api.selectAudio(t.id).catch(fail)} aside={t.codec ? <span className="text-[11px] text-muted">{t.codec.toUpperCase()}</span> : undefined}>
            {trackName(t)}
          </Option>
        ))}
      </div>
      <DelayStepper label="Audio delay" valueMs={s.audioDelayMs ?? 0} step={50} unit="ms" earlier="audio earlier" later="audio later" onSet={(ms) => api.setAudioDelay(ms).catch(fail)} />

      <div className="border-t border-white/[0.08] pt-2">
        <PanelHeading icon={<Captions className="h-4 w-4" aria-hidden="true" />}>Subtitles</PanelHeading>
      </div>
      <div className="space-y-1.5">
        <Option on={subsOff} onClick={() => api.selectSubtitle(null).catch(fail)}>
          Off
        </Option>
        {subs.map((t) => (
          <Option key={t.id} on={t.selected} onClick={() => api.selectSubtitle(t.id).catch(fail)} aside={t.external ? <span className="text-[11px] font-medium text-muted">Extension</span> : undefined}>
            {trackName(t)}
          </Option>
        ))}
        {allowFiles && (
          <>
            <Option dashed onClick={() => fileInput.current?.click()}>
              Add subtitle file…
            </Option>
            <input
              ref={fileInput}
              type="file"
              accept=".srt,.ass,.ssa,.vtt,.sub,.idx"
              multiple
              hidden
              onChange={(e) => {
                void pickSubtitleFiles(e.target.files)
                e.target.value = ''
              }}
            />
          </>
        )}
      </div>
      <DelayStepper label="Subtitle delay" valueMs={s.subtitleDelayMs} step={100} unit="s" earlier="subtitles earlier" later="subtitles later" onSet={(ms) => api.setSubtitleDelay(ms).catch(fail)} />
    </Panel>
  )
}

/** The seasons of the series that is playing; picking an episode starts it with a source like the current one. */
export function EpisodesPanel({ np, onClose, fail, controlsProps, className }: Common & { np: NowPlayingInfo }) {
  const { refresh } = usePlayerActions()
  const toast = useToast()
  const [videos, setVideos] = useState<Video[] | null>(null)
  const [error, setError] = useState(false)
  const [busy, setBusy] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    api
      .details(np.summary.mediaType, np.summary.id, np.summary.providerId)
      .then((v) => live && setVideos(v.details.videos))
      .catch(() => live && setError(true))
    return () => {
      live = false
    }
  }, [np.summary.mediaType, np.summary.id, np.summary.providerId])

  const seasons = useMemo(() => [...new Set((videos ?? []).map((v) => v.season ?? 0))].sort((a, b) => (a === 0 ? 1 : b === 0 ? -1 : a - b)), [videos])
  const currentSeason = videos?.find((v) => v.id === np.videoId)?.season ?? seasons[0] ?? 0
  const [season, setSeason] = useState<number | null>(null)
  const shown = season ?? currentSeason
  const list = (videos ?? []).filter((v) => (v.season ?? 0) === shown)

  const pick = async (v: Video) => {
    if (busy || v.id === np.videoId) return
    setBusy(v.id)
    try {
      const r = await startEpisode(v.id, refresh)
      if (r === 'none') toast('error', 'No playable source for that episode')
      else if (r === 'started') onClose()
    } catch (e) {
      fail(isAppError(e) ? e : { message: 'Could not start that episode' })
    } finally {
      setBusy(null)
    }
  }

  return (
    <Panel title="Episodes" label="Episodes" onClose={onClose} className={className} {...controlsProps}>
      {!videos && !error && (
        <div className="flex justify-center p-4">
          <Spinner small />
        </div>
      )}
      {error && <p className="text-xs text-muted">Couldn't load the episode list</p>}
      {seasons.length > 1 && (
        <div role="group" aria-label="Season" className="no-scrollbar -mx-1 flex gap-1 overflow-x-auto px-1 pb-1">
          {seasons.map((n) => (
            <button
              key={n}
              type="button"
              data-nav
              aria-pressed={shown === n}
              onClick={() => setSeason(n)}
              className={`shrink-0 cursor-pointer rounded-lg px-3 py-1.5 text-xs font-medium transition-colors nimbus-focus ${shown === n ? 'bg-white/[0.14] text-pearl' : 'text-muted hover:text-pearl'}`}
            >
              {n === 0 ? 'Specials' : `Season ${n}`}
            </button>
          ))}
        </div>
      )}
      <div className="space-y-2">
        {list.map((v) => {
          const current = v.id === np.videoId
          return (
            <button
              key={v.id}
              type="button"
              data-nav
              aria-current={current ? 'true' : undefined}
              disabled={!!busy && busy !== v.id}
              onClick={() => pick(v)}
              className={`w-full cursor-pointer rounded-lg border px-3 py-2 text-left transition-colors nimbus-focus disabled:cursor-not-allowed disabled:opacity-50 ${
                current ? 'border-white/15 bg-white/[0.1]' : 'border-white/[0.06] bg-white/[0.03] hover:bg-white/[0.07]'
              }`}
            >
              <div className="flex items-center justify-between gap-2 text-xs tabular-nums text-muted">
                <span>{episodeLabel(v.season, v.episode) ?? ''}</span>
                {busy === v.id ? <Spinner small /> : current ? <span className="inline-flex items-center gap-1 text-accent-soft"><Play className="h-3 w-3 fill-current" aria-hidden="true" /> Playing</span> : null}
              </div>
              <p className="mt-0.5 text-sm font-medium text-pearl">{v.title}</p>
              {v.overview && <p className="mt-0.5 line-clamp-1 text-xs text-muted">{v.overview}</p>}
            </button>
          )
        })}
      </div>
    </Panel>
  )
}

// The report dialog is only opened when something went wrong; keep it out of the player's bundle.
const ReportDialog = lazy(() => import('../../app/ReportDialog').then((m) => ({ default: m.ReportDialog })))

const mbit = (bps: number) => (bps >= 1_000_000 ? `${(bps / 1_000_000).toFixed(1)} Mbit/s` : `${Math.round(bps / 1000)} kbit/s`)

/** How the picture is encoded, from the transfer function mpv reports. */
function picture(gamma?: string | null): string | null {
  if (!gamma) return null
  if (gamma === 'pq') return 'HDR (PQ)'
  if (gamma === 'hlg') return 'HDR (HLG)'
  return 'SDR'
}

export function statRows(st: PlaybackStats | null, s: PlayerSnapshot): [string, string][] {
  if (!st) return []
  const out: [string, string | null][] = [
    ['Decoder', st.hwdec ? (st.hwdec === 'no' ? 'Software' : `Hardware (${st.hwdec})`) : null],
    ['Video', st.videoCodec ? [st.videoCodec, st.width && st.height ? `${st.width}×${st.height}` : null].filter(Boolean).join(' ') : null],
    ['Picture', picture(st.gamma)],
    ['Frame rate', st.fps ? `${st.fps.toFixed(3).replace(/\.?0+$/, '')} fps${st.displayFps ? ` (showing ${st.displayFps.toFixed(1)})` : ''}` : null],
    ['Video bitrate', st.videoBitrate ? mbit(st.videoBitrate) : null],
    ['Audio', st.audioCodec ? `${st.audioCodec}${st.audioBitrate ? ` ${mbit(st.audioBitrate)}` : ''}` : null],
    ['Channels', st.audioChannels ? `${st.audioChannels}${st.audioOutChannels && st.audioOutChannels !== st.audioChannels ? ` → ${st.audioOutChannels}` : ''}` : null],
    ['Dropped frames', st.droppedFrames != null ? `${st.droppedFrames} output · ${st.decoderDroppedFrames ?? 0} decoder` : null],
    ['Network', (s.netBytesPerSec ?? 0) > 1000 ? mbit((s.netBytesPerSec ?? 0) * 8) : 'idle'],
    ['Swarm', s.swarmPeers != null ? `${s.swarmPeers} connected${s.swarmSeenPeers ? ` (${s.swarmSeenPeers} seen)` : ''}` : null],
    ['Buffered', `${Math.round((s.bufferedMs ?? 0) / 1000)} s`],
    ['Output', st.videoOutput ?? null],
    ['Container', st.container ?? null],
  ]
  return out.filter((r): r is [string, string] => r[1] != null)
}

/** Live playback details, read once a second while shown. */
function useStats() {
  const [st, setSt] = useState<PlaybackStats | null>(null)
  const [problem, setProblem] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    let timer: number | undefined
    // The next read is scheduled when this one is back, so a stalled player can't pile requests up.
    const tick = () =>
      api
        .playerStats()
        .then((x) => {
          if (!live) return
          setSt(x)
          setProblem(x ? null : 'The player reported no stats (is it still starting?)')
        })
        .catch((e) => live && setProblem(`Couldn't read stats: ${(e as { message?: string })?.message ?? String(e)}`))
        .finally(() => {
          if (live) timer = window.setTimeout(tick, 1000)
        })
    tick()
    return () => {
      live = false
      window.clearTimeout(timer)
    }
  }, [])
  return { st, problem }
}

/** Title and source, then live playback stats (toggle with I), for working out why something stutters or looks wrong. */
export function InfoPanel({ np, s, onClose, controlsProps, className, withStats = true }: Omit<Common, 'fail'> & { np: NowPlayingInfo; s: PlayerSnapshot; withStats?: boolean }) {
  const [reportOpen, setReportOpen] = useState(false)
  const [saved, setSaved] = useState(false)
  return (
    <Panel title="Title & stream details" label="Title and stream details" onClose={onClose} className={className} {...controlsProps}>
      <div className="space-y-2 text-xs text-mist">
        {np.summary.description && <p className="line-clamp-4 leading-relaxed">{np.summary.description}</p>}
        <dl className="space-y-1 border-t border-white/[0.08] pt-2 text-muted">
          {np.videoTitle && (
            <div>
              <dt className="inline font-medium text-pearl">Episode: </dt>
              <dd className="inline">{np.videoTitle}</dd>
            </div>
          )}
          <div>
            <dt className="inline font-medium text-pearl">Extension: </dt>
            <dd className="inline">{np.providerName}</dd>
          </div>
          <div>
            <dt className="inline font-medium text-pearl">Source: </dt>
            <dd className="inline text-mist">{np.streamLabel}</dd>
          </div>
        </dl>
      </div>
      {withStats && <StatsList s={s} />}
      <div className="flex flex-wrap gap-2 border-t border-white/[0.08] pt-3">
        <button type="button" data-nav className={BTN_GLASS_SM} onClick={() => setReportOpen(true)}>Report a problem…</button>
        {saved && inTauri && (
          <>
            <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => api.openDiagnosticReport(false).catch(() => {})}>Open</button>
            <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => api.openDiagnosticReport(true).catch(() => {})}>Folder</button>
          </>
        )}
      </div>
      {reportOpen && (
        <Suspense fallback={null}>
          <ReportDialog onClose={() => setReportOpen(false)} onSaved={() => setSaved(true)} />
        </Suspense>
      )}
    </Panel>
  )
}

function StatsList({ s }: { s: PlayerSnapshot }) {
  const { st, problem } = useStats()
  const list = statRows(st, s)
  const dropping = (st?.droppedFrames ?? 0) + (st?.decoderDroppedFrames ?? 0) > 0
  return (
    <div role="status" aria-label="Playback statistics" className="space-y-1.5 border-t border-white/[0.08] pt-2">
      <PanelHeading>Playback stats</PanelHeading>
      {list.length === 0 ? (
        <p className="text-xs text-muted">{problem ?? 'Waiting for the first frame…'}</p>
      ) : (
        <dl className="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 font-mono text-[11px]">
          {list.map(([k, v]) => (
            <div key={k} className="contents">
              <dt className="text-muted">{k}</dt>
              <dd className={`text-right ${k === 'Dropped frames' && dropping ? 'text-warn' : 'text-mist'}`}>{v}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  )
}

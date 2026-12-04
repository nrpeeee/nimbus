import { PlaybackCard } from '../../components/PlaybackCard'
import type { WatchEntry } from '../../services/types'

export function ContinueRow({ entries, onHide }: { entries: WatchEntry[]; onHide: (e: WatchEntry) => void }) {
  if (entries.length === 0) return null
  return (
    <section aria-label="Continue Watching" className="relative z-10 mb-10">
      <div className="mb-4 flex items-baseline justify-between">
        <h2 className="font-editorial text-[26px] font-normal tracking-[-0.01em] text-ink [text-shadow:0_1px_6px_rgba(0,0,0,0.45)]">Continue Watching</h2>
        <span className="num text-[11px] text-muted">{entries.length} in queue</span>
      </div>
      <div className="chips-scroll -mx-1 flex snap-x gap-4 overflow-x-auto px-1 pb-4 pt-1 lg:gap-5">
        {entries.slice(0, 12).map((e) => <PlaybackCard key={`${e.summary.mediaType}/${e.summary.id}`} entry={e} onHide={() => onHide(e)} />)}
      </div>
    </section>
  )
}

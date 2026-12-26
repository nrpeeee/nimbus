// Non-intrusive pill shown when the playhead enters a container-native Intro, Recap, or Credits chapter.
import { useState } from 'react'
import { FastForward, X } from 'lucide-react'
import type { Chapter } from '../../services/types'
import { seek } from './controls'
import { chapterAt } from './parts'

export function SkipChapterPill({
  chapters,
  positionMs,
  durationMs,
  next,
  fail,
  suspended = false,
  className = '',
}: {
  chapters?: Chapter[]
  positionMs: number
  durationMs: number
  next: { hasNext: boolean; busy: boolean; goNext: () => void }
  fail: (e: unknown) => void
  suspended?: boolean
  className?: string
}) {
  const [dismissedKey, setDismissedKey] = useState<string | null>(null)
  if (suspended || !chapters || chapters.length === 0) return null

  const active = chapterAt(chapters, positionMs)
  if (!active || (active.kind !== 'intro' && active.kind !== 'recap' && active.kind !== 'credits')) return null

  const key = `${active.kind}:${active.startMs}`
  if (dismissedKey === key) return null

  const targetMs = active.endMs > active.startMs ? active.endMs : durationMs
  const isCreditsNext = active.kind === 'credits' && next.hasNext
  if (!isCreditsNext && targetMs <= positionMs + 1_000) return null

  const label = active.kind === 'intro' ? 'Skip Intro' : active.kind === 'recap' ? 'Skip Recap' : next.hasNext ? 'Next Episode' : 'Skip Credits'

  const onAction = () => {
    setDismissedKey(key)
    if (isCreditsNext) next.goNext()
    else seek(targetMs).catch(fail)
  }

  return (
    <div
      onClick={(e) => e.stopPropagation()}
      onDoubleClick={(e) => e.stopPropagation()}
      className={`inline-flex items-center gap-1 rounded-full p-1 pl-1.5 nimbus-glass-elevated animate-rise ${className}`}
    >
      <button
        type="button"
        data-nav
        onClick={onAction}
        disabled={isCreditsNext && next.busy}
        className="inline-flex h-8 cursor-pointer items-center gap-2 rounded-full bg-accent px-3.5 text-xs font-semibold text-canvas transition-opacity hover:opacity-90 nimbus-focus disabled:opacity-50"
      >
        <FastForward className="h-3.5 w-3.5 fill-current" aria-hidden="true" />
        {label}
      </button>
      <button
        type="button"
        data-nav
        onClick={() => setDismissedKey(key)}
        aria-label={`Dismiss ${label}`}
        className="flex h-7 w-7 cursor-pointer items-center justify-center rounded-full text-muted transition-colors hover:bg-white/[0.1] hover:text-pearl nimbus-focus"
      >
        <X className="h-3.5 w-3.5" aria-hidden="true" />
      </button>
    </div>
  )
}

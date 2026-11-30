import { useState, type ReactNode } from 'react'
import type { MediaType } from '../../services/types'
import { artUrl } from '../../services/artwork'
import { setPreviews, useUserLists } from '../../services/userLists'
import * as Icon from '../../components/Icons'

/** Pieces shared by the Home hero and the title page, so both read the same top to bottom. */

const KIND: Partial<Record<MediaType, string>> = { movie: 'Movie', series: 'Series', channel: 'Channel', tv: 'TV' }

/** The small label above the logo: "Nimbus series". */
export function HeroKicker({ type }: { type: MediaType }) {
  return (
    <div className="hero-kicker">
      <span className="kicker-mark" aria-hidden="true" />
      Nimbus {(KIND[type] ?? 'Title').toLowerCase()}
    </div>
  )
}

/**
 * The title as its transparent logo when the add-on sends one (Cinemeta does), or as display type when it doesn't or
 * the image fails. The heading always carries the name for screen readers.
 */
export function ClearLogo({ name, logo }: { name: string; logo?: string | null }) {
  const [broken, setBroken] = useState<string | null>(null)
  const useLogo = !!logo && broken !== logo
  return (
    <h1 className={`hero-title${useLogo ? ' has-logo' : ''}`}>
      {useLogo ? <img className="clear-logo" src={artUrl(logo)} alt={name} referrerPolicy="no-referrer" onError={() => setBroken(logo ?? null)} /> : name}
    </h1>
  )
}

const hasRating = (r?: number | null): r is number => typeof r === 'number' && Number.isFinite(r) && r > 0

/** IMDb badge and score. Stremio add-ons send their rating as `imdbRating`. */
export function ImdbBadge({ rating, compact = false }: { rating?: number | null; compact?: boolean }) {
  if (!hasRating(rating)) return null
  return (
    <span className={`imdb${compact ? ' compact' : ''}`} aria-label={`IMDb rating ${rating.toFixed(1)}`}>
      <span className="imdb-tag" aria-hidden="true">IMDb</span>
      <span aria-hidden="true">{rating.toFixed(1)}</span>
    </span>
  )
}

/** `[IMDb] 9.0 · 2021 · 9 episodes · In your library` */
export function HeroMeta({ rating, items, status }: { rating?: number | null; items: (string | null | undefined)[]; status?: ReactNode }) {
  const parts = items.filter((x): x is string => typeof x === 'string' && x.trim() !== '')
  return (
    <div className="hero-meta">
      <ImdbBadge rating={rating} />
      {parts.map((p) => <span key={p} className="hm-item">{p}</span>)}
      {status && <span className="hm-item hm-status">{status}</span>}
    </div>
  )
}

/** Genres in muted text under the buttons: `Animation · Action · Adventure`. */
export function HeroGenres({ genres }: { genres: string[] }) {
  if (genres.length === 0) return null
  return <div className="hero-genres">{genres.slice(0, 4).join(' · ')}</div>
}

/**
 * The right edge of a hero: the preview sound toggle (it sets "Start previews muted", which trailer previews follow
 * when an add-on supplies one) and the age rating when the metadata has it.
 */
export function HeroSide({ age, children }: { age?: string | null; children?: ReactNode }) {
  const { previews } = useUserLists()
  return (
    <div className="hero-side">
      {children}
      <button
        className="icon-btn round glass"
        aria-pressed={!previews.muted}
        aria-label={previews.muted ? 'Previews start muted. Turn preview sound on' : 'Preview sound is on. Mute previews'}
        title={previews.muted ? 'Previews muted' : 'Preview sound on'}
        onClick={() => setPreviews({ muted: !previews.muted })}
      >
        {previews.muted ? <Icon.VolumeX /> : <Icon.Volume />}
      </button>
      {age && <span className="age-badge">{age}</span>}
    </div>
  )
}

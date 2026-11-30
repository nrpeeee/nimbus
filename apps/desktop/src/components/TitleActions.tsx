import { useEffect, useState } from 'react'
import { api, isAppError } from '../services/api'
import { invalidateDetails, useDetails } from '../services/detailsCache'
import type { MediaSummary } from '../services/types'
import { createCollection, rateTitle, titleKey, toggleInCollection, useUserLists } from '../services/userLists'
import { useToast } from '../app/state'
import { Popover } from './Popover'
import * as Icon from './Icons'

/**
 * Whether a title is in the library, and a toggle for it. Starts from the cached details (Home cards don't carry the
 * flag) and keeps the answer the core gives back.
 */
export function useSaved(item: MediaSummary, known?: boolean, lazy = false) {
  // `lazy`: don't fetch details just to learn the flag (big grids pass what the library says instead).
  const details = useDetails(known === undefined && !lazy ? item : null)
  const [saved, setSaved] = useState<boolean | undefined>(known)
  const [busy, setBusy] = useState(false)
  const toast = useToast()
  useEffect(() => setSaved(known), [known, item.id])
  const value = saved ?? details.data?.favorite ?? false
  const toggle = async () => {
    if (busy) return value
    setBusy(true)
    try {
      const next = await api.setFavorite(item.mediaType, item.id, !value)
      setSaved(next)
      invalidateDetails(item)
      toast('ok', next ? 'Added to your library' : 'Removed from your library')
      return next
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update your library')
      return value
    } finally {
      setBusy(false)
    }
  }
  return { saved: value, busy, toggle }
}

const STAR_WORDS = ['', 'Not for me', 'It was okay', 'Liked it', 'Really liked it', 'Loved it']

/** Your own 1–5 star rating, kept on this device. `pill` shows it as a labelled pill, otherwise a round icon. */
export function RateButton({ item, pill = false }: { item: MediaSummary; pill?: boolean }) {
  const lists = useUserLists()
  const mine = lists.ratings[titleKey(item)]?.stars ?? 0
  const [hover, setHover] = useState(0)
  const shown = hover || mine
  return (
    <Popover
      label={mine ? `Your rating: ${mine} of 5. Change it` : `Rate ${item.name}`}
      triggerClass={pill ? 'btn pill glass' : 'icon-btn round glass'}
      align="start"
      className="rate-pop"
      trigger={
        <>
          <Icon.Star className={mine ? 'star-on' : 'star-off'} />
          {pill && <span>{mine ? `${mine}/5` : 'Rate'}</span>}
        </>
      }
    >
      {(close) => (
        <>
          <div className="pop-title">Your rating</div>
          <div className="stars" role="radiogroup" aria-label="Stars" onMouseLeave={() => setHover(0)}>
            {[1, 2, 3, 4, 5].map((n) => (
              <button
                key={n}
                role="radio"
                aria-checked={mine === n}
                aria-label={`${n} star${n > 1 ? 's' : ''}: ${STAR_WORDS[n]}`}
                className={n <= shown ? 'on' : undefined}
                onMouseEnter={() => setHover(n)}
                onFocus={() => setHover(n)}
                onClick={() => {
                  rateTitle(item, n)
                  close()
                }}
              >
                <Icon.Star />
              </button>
            ))}
          </div>
          <div className="pop-note">{shown ? STAR_WORDS[shown] : 'Kept on this device. 4 stars or more adds it to Favorites.'}</div>
          {mine > 0 && (
            <button className="pop-link" onClick={() => (rateTitle(item, null), close())}>Clear rating</button>
          )}
        </>
      )}
    </Popover>
  )
}

/** Add a title to one of your collections, or start a new one. */
export function CollectionButton({ item, pill = false }: { item: MediaSummary; pill?: boolean }) {
  const lists = useUserLists()
  const [name, setName] = useState('')
  const k = titleKey(item)
  const inAny = lists.collections.some((c) => c.items.some((x) => titleKey(x) === k))
  return (
    <Popover
      label={`Add ${item.name} to a collection`}
      triggerClass={`${pill ? 'btn pill glass' : 'icon-btn round glass'}${inAny ? ' on' : ''}`}
      align="start"
      className="coll-pop"
      trigger={<><Icon.ListPlus />{pill && <span>Collection</span>}</>}
    >
      {() => (
        <>
          <div className="pop-title">Collections</div>
          {lists.collections.length === 0 && <div className="pop-note">Group titles your way, like “Sunday movies”.</div>}
          <ul className="pop-list">
            {lists.collections.map((c) => {
              const has = c.items.some((x) => titleKey(x) === k)
              return (
                <li key={c.id}>
                  <button className="pop-row" aria-pressed={has} onClick={() => toggleInCollection(c.id, item)}>
                    <span className={`tick${has ? ' on' : ''}`}>{has && <Icon.Check />}</span>
                    <span className="grow">{c.name}</span>
                    <span className="faint">{c.items.length}</span>
                  </button>
                </li>
              )
            })}
          </ul>
          <form
            className="pop-form"
            onSubmit={(e) => {
              e.preventDefault()
              if (!name.trim()) return
              toggleInCollection(createCollection(name), item)
              setName('')
            }}
          >
            <input className="input" value={name} onChange={(e) => setName(e.target.value)} placeholder="New collection" aria-label="New collection name" maxLength={60} />
            <button className="btn pill sm primary" disabled={!name.trim()}>Create</button>
          </form>
        </>
      )}
    </Popover>
  )
}

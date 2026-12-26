import { Link } from 'react-router-dom'
import { History, X } from 'lucide-react'
import { api } from '../../services/api'
import { useAsync } from '../../app/state'
import { BTN_GHOST_SM, SECTION_TITLE } from '../../components/glass'

/** What was searched for lately on this device, to search again or forget. Nothing is shown when there is none. */
export function RecentSearches() {
  const recent = useAsync(() => api.searchHistory(), [])
  if (!recent.data?.length) return null
  const forget = (q: string | null) => api.removeSearch(q).then(recent.reload, recent.reload)
  return (
    <section aria-labelledby="recent-searches" className="max-w-2xl space-y-2">
      <div className="flex items-center justify-between gap-3">
        <h2 id="recent-searches" className={SECTION_TITLE}>Recent searches</h2>
        <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => forget(null)}>
          Clear all
        </button>
      </div>
      <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-xl nimbus-glass">
        {recent.data.map((q) => (
          <li key={q} className="flex items-center gap-1 pr-2 transition-colors hover:bg-white/[0.04]">
            <Link to={`/search?q=${encodeURIComponent(q)}`} data-nav className="flex min-w-0 flex-1 items-center gap-3 rounded-lg px-4 py-2.5 text-[13px] text-pearl nimbus-focus">
              <History className="h-4 w-4 shrink-0 text-muted" aria-hidden="true" />
              <span className="truncate">{q}</span>
            </Link>
            <button
              type="button"
              data-nav
              onClick={() => forget(q)}
              aria-label={`Forget “${q}”`}
              className="flex h-8 w-8 shrink-0 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl nimbus-focus"
            >
              <X className="h-4 w-4" aria-hidden="true" />
            </button>
          </li>
        ))}
      </ul>
    </section>
  )
}

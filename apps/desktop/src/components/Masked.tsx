import { useEffect, useState } from 'react'

/**
 * Hides a value (an add-on link with a key in it, a folder path) until you ask
 * to see it, and hides it again after a few seconds, so a screenshot or a
 * glance over your shoulder doesn't leak it.
 */
export function Masked({ value, mask = '••••••••••••', className = 'font-mono' }: { value: string; mask?: string; className?: string }) {
  const [shown, setShown] = useState(false)
  // A different value (a replaced add-on link) starts hidden again, not on what is left of the old timer.
  useEffect(() => setShown(false), [value])
  useEffect(() => {
    if (!shown) return
    const t = window.setTimeout(() => setShown(false), 15_000)
    return () => window.clearTimeout(t)
  }, [shown])
  return (
    <span className="inline-flex min-w-0 max-w-full items-center gap-2">
      <span className={`min-w-0 truncate text-xs text-muted ${className}`} title={shown ? value : undefined}>{shown ? value : mask}</span>
      <button
        type="button"
        className="shrink-0 cursor-pointer rounded px-1 text-xs font-medium text-mist hover:text-pearl hover:underline nimbus-focus"
        onClick={() => setShown((s) => !s)}
        aria-pressed={shown}
      >
        {shown ? 'Hide' : 'Show'}
      </button>
    </span>
  )
}

/** An add-on link: the address is visible, everything after it (where keys live) is hidden. */
export function MaskedUrl({ url }: { url: string }) {
  let mask = '••••••••••••'
  try {
    const u = new URL(url)
    mask = `${u.protocol}//${u.host}/••••••••`
  } catch {
    // not a valid URL: hide all of it
  }
  return <Masked value={url} mask={mask} />
}

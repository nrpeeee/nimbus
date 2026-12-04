import { useEffect, useState } from 'react'

/**
 * Hides a value (an add-on link with a key in it, a folder path) until you ask
 * to see it, and hides it again after a few seconds, so a screenshot or a
 * glance over your shoulder doesn't leak it.
 */
export function Masked({ value, mask = '••••••••••••', className = 'mono' }: { value: string; mask?: string; className?: string }) {
  const [shown, setShown] = useState(false)
  // A different value (a replaced add-on link) starts hidden again, not on what is left of the old timer.
  useEffect(() => setShown(false), [value])
  useEffect(() => {
    if (!shown) return
    const t = window.setTimeout(() => setShown(false), 15_000)
    return () => window.clearTimeout(t)
  }, [shown])
  return (
    <span className="masked">
      <span className={`masked-val ${className}`}>{shown ? value : mask}</span>
      <button type="button" className="masked-toggle" onClick={() => setShown((s) => !s)} aria-pressed={shown}>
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

/** Collapsed "Endpoint" disclosure: keeps raw third-party manifest URLs out of the card until asked for. */
export function Endpoint({ url }: { url: string }) {
  const [open, setOpen] = useState(false)
  let host = ''
  try { host = new URL(url).host } catch { /* not a URL */ }
  return (
    <div className="endpoint">
      <button type="button" className="masked-toggle" onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        Endpoint {open ? '▴' : '▾'}
      </button>
      {open && (
        <div style={{ marginTop: 6 }}>
          {host && <div className="faint" style={{ fontSize: 12 }}>{host}</div>}
          <MaskedUrl url={url} />
        </div>
      )}
    </div>
  )
}

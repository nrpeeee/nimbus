import { useEffect, useState } from 'react'

/**
 * The page's ambient color: a wash of the current artwork's hue behind the top of the page (see --ambient in index.css).
 * The newest owner wins; when it goes away the one before it takes over again, else the plain canvas.
 */
const owners = new Map<symbol, string | null>() // in the order they last set a color

function apply(color: string | null) {
  if (typeof document === 'undefined') return
  const root = document.documentElement
  if (color) root.style.setProperty('--ambient', color)
  else root.style.removeProperty('--ambient')
}

/** Tint the page with `color` while this component is mounted (null leaves the canvas plain). */
export function useAmbient(color: string | null | undefined) {
  const [me] = useState(() => Symbol('ambient'))
  useEffect(() => {
    owners.delete(me)
    owners.set(me, color ?? null)
    apply(color ?? null)
  }, [color, me])
  useEffect(
    () => () => {
      owners.delete(me)
      apply([...owners.values()].pop() ?? null)
    },
    [me],
  )
}

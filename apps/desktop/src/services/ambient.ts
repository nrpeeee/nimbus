import { useEffect, useRef } from 'react'

/**
 * The page's ambient color: a wash of the current artwork's hue behind the top of the page (see --ambient in index.css).
 * One page owns it at a time; when that page goes away the color fades back to the plain canvas.
 */
let owner: symbol | null = null

function apply(color: string | null) {
  if (typeof document === 'undefined') return
  const root = document.documentElement
  if (color) root.style.setProperty('--ambient', color)
  else root.style.removeProperty('--ambient')
}

/** Tint the page with `color` while this component is mounted (null leaves the canvas plain). */
export function useAmbient(color: string | null | undefined) {
  const me = useRef(Symbol('ambient'))
  useEffect(() => {
    owner = me.current
    apply(color ?? null)
  }, [color])
  useEffect(() => {
    const id = me.current
    return () => {
      if (owner === id) {
        owner = null
        apply(null)
      }
    }
  }, [])
}

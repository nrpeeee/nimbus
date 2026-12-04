import { useEffect, useRef } from 'react'

/**
 * The page's ambient color: a wash of the current artwork's hue behind the top of the page (see --ambient in app.css).
 * One page owns it at a time; when that page goes away the color fades back to the plain canvas.
 */
let owner: symbol | null = null
/** What the page itself asked for, and what a hovered poster is borrowing on top of it. */
let base: string | null = null
let hover: string | null = null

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
    base = color ?? null
    apply(hover ?? base)
  }, [color])
  useEffect(() => {
    const id = me.current
    return () => {
      if (owner === id) {
        owner = null
        base = null
        apply(hover)
      }
    }
  }, [])
}

/**
 * Lets a hovered poster cast its own color over the page's light, and hands the light back when the pointer leaves.
 * Pass the poster's tint on enter and null on leave.
 */
export function hoverAmbient(color: string | null) {
  hover = color
  apply(hover ?? base)
}

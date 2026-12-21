import { convertFileSrc } from '@tauri-apps/api/core'
import { useEffect, useState } from 'react'
import { inTauri } from './api'

/** How many images and colors are remembered; the oldest go first, so a long session doesn't grow without end. */
const CACHE_LIMIT = 500

/**
 * Where the web view should load an add-on-supplied image from. In the app, artwork goes through the core (the
 * `nimbus-art` scheme), which applies the network policy: the web view itself never requests an address an add-on
 * chose. In a plain browser (the dev bridge) there is no such scheme and the address is used as is.
 */
export function artUrl(src: string): string
export function artUrl(src: string | null | undefined): string | undefined
export function artUrl(src: string | null | undefined): string | undefined {
  if (!src) return undefined
  if (!/^https?:\/\//i.test(src) || !inTauri) return src
  return convertFileSrc(src, 'nimbus-art')
}

/** Image URLs that have finished loading once this session: they show at once next time instead of fading in again. */
export const loadedImages = new Set<string>()

export function rememberLoaded(src: string) {
  if (loadedImages.delete(src)) {
    loadedImages.add(src) // used again: now the newest
    return
  }
  if (loadedImages.size >= CACHE_LIMIT && !loadedImages.has(src)) {
    const oldest = loadedImages.values().next().value
    if (oldest !== undefined) loadedImages.delete(oldest)
  }
  loadedImages.add(src)
}

/** Tints already worked out, by image URL (null: the image has no usable color, or its server forbids reading it). */
const tints = new Map<string, string | null>()

function rememberTint(src: string, tint: string | null) {
  tints.delete(src) // re-insert, so the oldest key is the least recently stored
  if (tints.size >= CACHE_LIMIT && !tints.has(src)) {
    const oldest = tints.keys().next().value
    if (oldest !== undefined) tints.delete(oldest)
  }
  tints.set(src, tint)
}

/**
 * The color an image "feels like", for tinting the page around it. Picks the strongest hue family rather than the
 * plain average (which turns most posters brown), ignores near-black, near-white and gray pixels, and returns a
 * deep, moderately saturated version so it works as a background wash. Null when the image is essentially colorless.
 * `rgba` is RGBA bytes, as from canvas getImageData.
 */
export function pickTint(rgba: ArrayLike<number>): string | null {
  const BUCKETS = 12
  const weight = new Array<number>(BUCKETS).fill(0)
  const sum = Array.from({ length: BUCKETS }, () => [0, 0, 0])
  let total = 0
  for (let i = 0; i + 3 < rgba.length; i += 4) {
    const r = rgba[i]! / 255
    const g = rgba[i + 1]! / 255
    const b = rgba[i + 2]! / 255
    if (rgba[i + 3]! < 128) continue
    const max = Math.max(r, g, b)
    const min = Math.min(r, g, b)
    const l = (max + min) / 2
    if (l < 0.08 || l > 0.92) continue
    const d = max - min
    const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1))
    if (s < 0.15) continue
    let h = 0
    if (max === r) h = ((g - b) / d) % 6
    else if (max === g) h = (b - r) / d + 2
    else h = (r - g) / d + 4
    h = (h * 60 + 360) % 360
    // Saturated mid-tones count most: they are what the eye reads as the image's color.
    const w = s * (1 - Math.abs(l - 0.5) * 1.4)
    const k = Math.floor(h / (360 / BUCKETS)) % BUCKETS
    weight[k] = (weight[k] ?? 0) + w
    const acc = sum[k]
    if (acc) {
      acc[0] = (acc[0] ?? 0) + r * w
      acc[1] = (acc[1] ?? 0) + g * w
      acc[2] = (acc[2] ?? 0) + b * w
    }
    total += w
  }
  const pixels = rgba.length / 4
  if (pixels === 0 || total / pixels < 0.02) return null
  // The winning bucket plus its neighbors, so a hue on a bucket edge is not split in two.
  let best = 0
  for (let k = 1; k < BUCKETS; k++) if ((weight[k] ?? 0) > (weight[best] ?? 0)) best = k
  let w = 0
  const acc = [0, 0, 0]
  for (const k of [best - 1, best, best + 1].map((x) => (x + BUCKETS) % BUCKETS)) {
    w += weight[k] ?? 0
    for (let c = 0; c < 3; c++) acc[c] = (acc[c] ?? 0) + (sum[k]?.[c] ?? 0)
  }
  const [r = 0, g = 0, b = 0] = acc.map((v) => v / w)
  const max = Math.max(r, g, b)
  const min = Math.min(r, g, b)
  const d = max - min
  let h = 0
  if (d > 0) {
    if (max === r) h = ((g - b) / d) % 6
    else if (max === g) h = (b - r) / d + 2
    else h = (r - g) / d + 4
    h = (h * 60 + 360) % 360
  }
  const l = (max + min) / 2
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1))
  const sat = Math.round(Math.min(0.75, Math.max(0.4, s)) * 100)
  return `hsl(${Math.round(h)} ${sat}% 45%)`
}

function sample(img: HTMLImageElement): string | null {
  try {
    const w = 48
    const h = Math.max(1, Math.round((w * img.naturalHeight) / Math.max(1, img.naturalWidth)))
    const canvas = document.createElement('canvas')
    canvas.width = w
    canvas.height = h
    const ctx = canvas.getContext('2d', { willReadFrequently: true })
    if (!ctx) return null
    ctx.drawImage(img, 0, 0, w, h)
    return pickTint(ctx.getImageData(0, 0, w, h).data)
  } catch {
    // The server did not allow reading the pixels (no CORS header): no tint, the image still shows.
    return null
  }
}

function load(src: string, cors: boolean): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image()
    if (cors) img.crossOrigin = 'anonymous'
    img.referrerPolicy = 'no-referrer'
    img.decoding = 'async'
    img.onload = () => resolve(img)
    img.onerror = reject
    img.src = artUrl(src)
  })
}

/**
 * Loads an image used as a CSS background (so it has no <img> load event of its own). `ready` turns true once it has
 * loaded; with `withTint`, `tint` is its color from pickTint. Both resolve at once for an image seen this session.
 * The image is requested with CORS so its pixels can be read; if its server refuses that, it is loaded again plainly
 * and simply gets no tint.
 */
export function useArtwork(src: string | null | undefined, withTint = false): { ready: boolean; tint: string | null } {
  const known = (s?: string | null) => !!s && loadedImages.has(s) && (!withTint || tints.has(s))
  const [state, setState] = useState(() => ({ src, ready: known(src), tint: (src && tints.get(src)) ?? null }))
  useEffect(() => {
    if (!src) return setState({ src, ready: false, tint: null })
    if (known(src)) return setState({ src, ready: true, tint: tints.get(src) ?? null })
    setState({ src, ready: false, tint: null })
    let live = true
    const finish = (tint: string | null) => {
      rememberLoaded(src)
      if (withTint) rememberTint(src, tint)
      if (live) setState({ src, ready: true, tint })
    }
    if (withTint) {
      load(src, true)
        .then((img) => finish(sample(img)))
        .catch(() => (live ? load(src, false).then(() => finish(null), () => {}) : undefined))
    } else {
      // A backdrop that fails to load is left out; the scrim and text still render.
      load(src, false).then(() => finish(null), () => {})
    }
    return () => {
      live = false
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [src, withTint])
  if (state.src !== src) return { ready: known(src), tint: (src && tints.get(src)) ?? null }
  return { ready: state.ready, tint: state.tint }
}

/** Whether a background image has loaded (see useArtwork). */
export const useImageReady = (src?: string | null) => useArtwork(src).ready

/** The tint of an image (loaded and cached on first ask); null when it can't be read. */
export async function tintOf(src: string | null | undefined): Promise<string | null> {
  if (!src) return null
  const known = tints.get(src)
  if (known !== undefined) return known
  try {
    const img = await load(src, true)
    const t = sample(img)
    rememberLoaded(src)
    rememberTint(src, t)
    return t
  } catch {
    // Loads without CORS: the server just won't allow reading it, so remember that. If even that fails, ask again later.
    await load(src, false).then(
      () => {
        rememberLoaded(src)
        rememberTint(src, null)
      },
      () => {},
    )
    return null
  }
}

/** Fetch an image ahead of time (and work out its tint), so showing it later is instant. */
export function preloadArtwork(src: string | null | undefined) {
  if (!src || (loadedImages.has(src) && tints.has(src))) return
  load(src, true)
    .then((img) => {
      rememberLoaded(src)
      rememberTint(src, sample(img))
    })
    // The server doesn't allow reading its pixels: still keep the image, without a tint (as useArtwork does).
    .catch(() =>
      load(src, false).then(
        () => {
          rememberLoaded(src)
          rememberTint(src, null)
        },
        () => {},
      ),
    )
}

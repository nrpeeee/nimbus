/** What to do with the files picked in "Add subtitle file…". Pure, so it can be tested without a browser. */
export type SubtitlePlan =
  | { kind: 'single'; index: number }
  | { kind: 'vobsub'; idx: number; sub: number }
  | { kind: 'error'; message: string }

export const TEXT_SUBTITLE_MAX = 5 * 1024 * 1024
export const VOBSUB_IDX_MAX = 1024 * 1024
export const VOBSUB_SUB_MAX = 32 * 1024 * 1024

/** A file's content as base64, the way the commands take it. Done by the browser, which copes with big files. */
export function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader()
    reader.onload = () => resolve(String(reader.result).split(',', 2)[1] ?? '')
    reader.onerror = () => reject(reader.error ?? new Error('The file could not be read'))
    reader.readAsDataURL(file)
  })
}

/**
 * An `.idx` and `.sub` pair as one binary body for the `player_subtitle_vobsub` command: four big-endian u32 lengths
 * (idx name, sub name, idx, sub), then those four byte runs in that order.
 */
export async function packVobSub(idx: File, sub: File): Promise<Uint8Array> {
  const enc = new TextEncoder()
  const idxName = enc.encode(idx.name)
  const subName = enc.encode(sub.name)
  const head = new Uint8Array(16)
  const view = new DataView(head.buffer)
  view.setUint32(0, idxName.length)
  view.setUint32(4, subName.length)
  view.setUint32(8, idx.size)
  view.setUint32(12, sub.size)
  return new Uint8Array(await new Blob([head, idxName, subName, idx, sub]).arrayBuffer())
}

const lower = (n: string) => n.toLowerCase()
const stem = (n: string) => lower(n).replace(/\.[^.]*$/, '')

export function planSubtitleFiles(files: { name: string; size: number }[]): SubtitlePlan {
  if (files.length === 0) return { kind: 'error', message: 'No file was chosen.' }

  if (files.length > 2) return { kind: 'error', message: 'Choose one subtitle file, or an .idx and .sub pair together.' }

  const idx = files.findIndex((f) => lower(f.name).endsWith('.idx'))
  const idxFile = files[idx]
  if (idxFile) {
    const sub = files.findIndex((f) => lower(f.name).endsWith('.sub') && stem(f.name) === stem(idxFile.name))
    const subFile = files[sub]
    if (!subFile) {
      return { kind: 'error', message: 'A VobSub subtitle is two files with the same name, an .idx and a .sub. Select both at once (hold Ctrl while clicking).' }
    }
    if (idxFile.size > VOBSUB_IDX_MAX) return { kind: 'error', message: 'That .idx file is too large.' }
    if (subFile.size > VOBSUB_SUB_MAX) return { kind: 'error', message: 'That .sub file is too large (the limit is 32 MB).' }
    return { kind: 'vobsub', idx, sub }
  }

  if (files.length > 1) return { kind: 'error', message: 'Choose one subtitle file, or an .idx and .sub pair together.' }
  if ((files[0]?.size ?? 0) > TEXT_SUBTITLE_MAX) return { kind: 'error', message: 'That subtitle file is too large (the limit is 5 MB).' }
  return { kind: 'single', index: 0 }
}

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

const lower = (n: string) => n.toLowerCase()
const stem = (n: string) => lower(n).replace(/\.[^.]*$/, '')

export function planSubtitleFiles(files: { name: string; size: number }[]): SubtitlePlan {
  if (files.length === 0) return { kind: 'error', message: 'No file was chosen.' }

  const idx = files.findIndex((f) => lower(f.name).endsWith('.idx'))
  if (idx >= 0) {
    const sub = files.findIndex((f) => lower(f.name).endsWith('.sub') && stem(f.name) === stem(files[idx].name))
    if (sub < 0) {
      return { kind: 'error', message: 'A VobSub subtitle is two files with the same name, an .idx and a .sub. Select both at once (hold Ctrl while clicking).' }
    }
    if (files[idx].size > VOBSUB_IDX_MAX) return { kind: 'error', message: 'That .idx file is too large.' }
    if (files[sub].size > VOBSUB_SUB_MAX) return { kind: 'error', message: 'That .sub file is too large (the limit is 32 MB).' }
    return { kind: 'vobsub', idx, sub }
  }

  if (files.length > 1) return { kind: 'error', message: 'Choose one subtitle file, or an .idx and .sub pair together.' }
  if (files[0].size > TEXT_SUBTITLE_MAX) return { kind: 'error', message: 'That subtitle file is too large (the limit is 5 MB).' }
  return { kind: 'single', index: 0 }
}

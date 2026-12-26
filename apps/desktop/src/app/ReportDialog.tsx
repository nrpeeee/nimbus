import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { X } from 'lucide-react'
import { api, isAppError } from '../services/api'
import { useFocusTrap } from '../components/a11y'
import { useToast } from './state'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../components/glass'

const MAX = 4000

/**
 * Bug-report dialog: say what went wrong, look at exactly what will be saved, then copy and save it.
 * Everything shown here has already been through the redaction on the Rust side, and the description
 * is redacted too. Keys are kept inside the dialog so typing never pauses or seeks a video behind it.
 */
export function ReportDialog({ onClose, onSaved }: { onClose: () => void; onSaved?: (path: string) => void }) {
  const toast = useToast()
  const [description, setDescription] = useState('')
  const [preview, setPreview] = useState<string | null>(null)
  const [stale, setStale] = useState(false)
  const [loading, setLoading] = useState(true)
  const [saving, setSaving] = useState(false)
  const [problem, setProblem] = useState<string | null>(null)
  const box = useRef<HTMLTextAreaElement>(null)
  const alive = useRef(true)
  const dialog = useRef<HTMLDivElement>(null)
  useFocusTrap(dialog)

  const latestText = useRef(description)
  latestText.current = description
  const seq = useRef(0)
  const load = useCallback(async (text: string) => {
    // Only the newest request may fill the preview in; a slower, older one is dropped.
    const mine = ++seq.current
    const current = () => alive.current && mine === seq.current
    setLoading(true)
    setProblem(null)
    try {
      const t = await api.diagnosticsPreview(text)
      if (!current()) return
      setPreview(t)
      // Typed on while this was building: the preview is still behind.
      setStale(latestText.current !== text)
    } catch (e) {
      if (current()) setProblem(isAppError(e) ? e.message : 'Could not build the preview')
    } finally {
      if (current()) setLoading(false)
    }
  }, [])

  useEffect(() => {
    alive.current = true
    load('')
    box.current?.focus()
    return () => {
      alive.current = false
    }
  }, [load])

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.isComposing) return
      e.preventDefault()
      e.stopPropagation()
      onClose()
    }
    window.addEventListener('keydown', h, true)
    return () => window.removeEventListener('keydown', h, true)
  }, [onClose])

  const save = async (copy: boolean) => {
    setSaving(true)
    try {
      const r = await api.diagnosticsReport(description)
      onSaved?.(r.path)
      const copied = copy ? await navigator.clipboard.writeText(r.text).then(() => true, () => false) : false
      toast('ok', copied ? 'Report copied and saved. Tokens and private addresses are removed.' : 'Report saved. Tokens and private addresses are removed.')
      if (alive.current) onClose()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save the report')
      if (alive.current) setSaving(false)
    }
  }

  // In a portal: over the video the stats panel has a blurred backdrop, which would otherwise trap a fixed-position dialog inside it.
  return createPortal(
    <div
      data-overlay
      className="fixed inset-0 z-[250] flex items-center justify-center bg-black/75 p-4 backdrop-blur-[2px] animate-fade"
      onClick={onClose}
      onDoubleClick={(e) => e.stopPropagation()}
    >
      <div
        ref={dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby="report-title"
        className="flex max-h-[calc(100vh-6rem)] w-full max-w-2xl flex-col gap-4 overflow-hidden rounded-[14px] p-6 nimbus-glass-elevated animate-pop shadow-float"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          e.stopPropagation()
        }}
      >
        <div className="flex items-center justify-between gap-2">
          <h2 id="report-title" className="text-base font-medium text-pearl">Report a problem</h2>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close report dialog"
            className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.06] hover:text-pearl nimbus-focus"
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>
        <div className="space-y-2">
          <label htmlFor="report-what" className="block text-sm font-medium text-pearl">
            What happened? <span className="font-normal text-muted">(optional, but it helps a lot)</span>
          </label>
          <textarea
            id="report-what"
            ref={box}
            value={description}
            maxLength={MAX}
            rows={4}
            placeholder="For example: the video froze after 20 minutes on episode 3, sound kept playing."
            onChange={(e) => {
              setDescription(e.target.value)
              setStale(true)
            }}
            className="w-full resize-y rounded-lg border border-white/10 bg-white/[0.04] px-3 py-2 text-sm text-pearl outline-none transition-colors placeholder:text-muted hover:border-white/20 focus-visible:border-accent/60 focus-visible:ring-2 focus-visible:ring-accent/30"
          />
          <div className="flex items-center justify-between gap-3">
            <span className="text-[11px] tabular-nums text-muted">{description.length}/{MAX}</span>
            <button type="button" className={BTN_GHOST_SM} onClick={() => load(description)} disabled={loading || !stale}>
              {loading ? 'Building…' : stale ? 'Refresh preview' : 'Preview is up to date'}
            </button>
          </div>
        </div>
        <div className="flex min-h-0 flex-1 flex-col gap-2">
          <div className="text-xs font-medium text-muted">
            Exactly what will be saved{stale ? ' (without your latest edit until you refresh)' : ''}
          </div>
          <pre
            tabIndex={0}
            role="region"
            aria-label="Report preview"
            aria-busy={loading}
            className={`min-h-[8rem] flex-1 overflow-auto whitespace-pre-wrap break-words rounded-lg border border-white/[0.08] bg-black/40 p-3 font-mono text-[11px] leading-relaxed nimbus-focus ${problem ? 'text-danger' : 'text-mist'}`}
          >
            {problem ?? (loading && preview === null ? 'Collecting…' : preview)}
          </pre>
        </div>
        <p className="text-xs text-muted">Tokens, passwords and the private parts of web addresses are removed. Nothing is sent anywhere: you choose where it goes.</p>
        <div className="flex flex-wrap items-center justify-end gap-2">
          <button type="button" className={BTN_GHOST_SM} onClick={onClose} disabled={saving}>Cancel</button>
          <button type="button" className={BTN_GLASS_SM} onClick={() => save(false)} disabled={saving || loading}>Save only</button>
          <button type="button" className={BTN_PRIMARY_SM} onClick={() => save(true)} disabled={saving || loading}>{saving ? 'Saving…' : 'Copy and save'}</button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

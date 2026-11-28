import { useCallback, useEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { api, isAppError } from '../services/api'
import { useFocusTrap } from '../components/a11y'
import { useToast } from './state'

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
      setStale(false)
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

  const save = async (copy: boolean) => {
    setSaving(true)
    try {
      const r = await api.diagnosticsReport(description)
      onSaved?.(r.path)
      const copied = copy ? await navigator.clipboard.writeText(r.text).then(() => true, () => false) : false
      toast('ok', copied ? 'Report copied and saved. Tokens and private addresses are removed.' : 'Report saved. Tokens and private addresses are removed.')
      onClose()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not save the report')
      setSaving(false)
    }
  }

  // In a portal: the stats panel has a blurred backdrop, which would otherwise trap a fixed-position dialog inside it.
  return createPortal(
    <div className="modal-scrim" onClick={onClose} onDoubleClick={(e) => e.stopPropagation()}>
      <div
        ref={dialog}
        className="modal report-dialog"
        role="dialog"
        aria-modal="true"
        aria-labelledby="report-title"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          e.stopPropagation()
          // Escape that closes an IME candidate window is not a request to close the dialog.
          if (e.key === 'Escape' && !e.nativeEvent.isComposing) onClose()
        }}
      >
        <h2 id="report-title">Report a problem</h2>
        <label htmlFor="report-what">What happened? <span className="faint">(optional, but it helps a lot)</span></label>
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
        />
        <div className="report-meta">
          <span className="faint">{description.length}/{MAX}</span>
          <button className="btn sm ghost" onClick={() => load(description)} disabled={loading || !stale}>
            {loading ? 'Building…' : stale ? 'Refresh preview' : 'Preview is up to date'}
          </button>
        </div>
        <div className="report-preview-head">Exactly what will be saved{stale ? ' (without your latest edit until you refresh)' : ''}</div>
        <pre className="report-preview" tabIndex={0} role="region" aria-label="Report preview">
          {problem ?? (loading && preview === null ? 'Collecting…' : preview)}
        </pre>
        <p className="faint report-note">Tokens, passwords and the private parts of web addresses are removed. Nothing is sent anywhere: you choose where it goes.</p>
        <div className="report-actions">
          <button className="btn sm ghost" onClick={onClose} disabled={saving}>Cancel</button>
          <button className="btn sm" onClick={() => save(false)} disabled={saving || loading}>Save only</button>
          <button className="btn sm primary" onClick={() => save(true)} disabled={saving || loading}>{saving ? 'Saving…' : 'Copy and save'}</button>
        </div>
      </div>
    </div>,
    document.body,
  )
}

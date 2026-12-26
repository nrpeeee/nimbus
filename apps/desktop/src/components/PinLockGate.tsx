import { useState } from 'react'
import { Eye, EyeOff, Lock, ShieldCheck } from 'lucide-react'
import { isAppError } from '../services/api'
import type { KioskLockView } from '../services/types'
import { useKiosk } from '../app/kiosk'
import { BTN_PRIMARY_SM } from './glass'

const digitsOnly = (raw: string) => raw.replace(/\D/g, '').slice(0, 8)

export function PinLockGateView({
  area,
  lock,
  pin,
  showPin,
  busy,
  error,
  onPinChange,
  onToggleShowPin,
  onSubmit,
}: {
  area: string
  lock: KioskLockView
  pin: string
  showPin: boolean
  busy: boolean
  error: string | null
  onPinChange: (next: string) => void
  onToggleShowPin: () => void
  onSubmit: () => void
}) {
  const prompt =
    lock.mode === 'profile' && lock.profileName
      ? `Enter the PIN for ${lock.profileName} to change ${area.toLowerCase()}.`
      : `Enter the Settings PIN to change ${area.toLowerCase()}.`

  return (
    <section
      aria-labelledby="kiosk-pin-gate-title"
      className="mx-auto my-8 flex max-w-md flex-col items-center rounded-xl p-8 text-center nimbus-glass-elevated"
    >
      <div className="flex h-14 w-14 items-center justify-center rounded-full border border-accent/30 bg-accent/10 text-accent-soft">
        <Lock className="h-6 w-6" aria-hidden="true" />
      </div>
      <h2 id="kiosk-pin-gate-title" className="mt-4 text-lg font-semibold text-pearl">
        {area} locked
      </h2>
      <p className="mt-1.5 text-sm leading-relaxed text-muted">{prompt}</p>

      <form
        className="mt-6 flex w-full max-w-xs flex-col items-center gap-3"
        onSubmit={(e) => {
          e.preventDefault()
          onSubmit()
        }}
      >
        <div className="relative flex w-full items-center">
          <input
            type={showPin ? 'text' : 'password'}
            inputMode="numeric"
            autoComplete="off"
            maxLength={8}
            value={pin}
            onChange={(e) => onPinChange(digitsOnly(e.target.value))}
            placeholder="4–8 digit PIN"
            aria-label="Settings PIN"
            aria-invalid={!!error}
            aria-describedby={error ? 'kiosk-pin-gate-error' : undefined}
            className="h-11 w-full rounded-lg border border-white/15 bg-well pl-4 pr-11 text-center font-mono text-lg tracking-[0.35em] text-pearl outline-none placeholder:tracking-normal placeholder:font-sans placeholder:text-sm placeholder:text-muted focus-visible:border-accent/60 focus-visible:ring-2 focus-visible:ring-accent/30"
          />
          <button
            type="button"
            data-nav
            onClick={onToggleShowPin}
            aria-label={showPin ? 'Hide PIN' : 'Show PIN'}
            aria-pressed={showPin}
            className="absolute right-1.5 flex h-8 w-8 cursor-pointer items-center justify-center rounded-md text-muted hover:bg-white/[0.08] hover:text-pearl nimbus-focus"
          >
            {showPin ? <EyeOff className="h-4 w-4" aria-hidden="true" /> : <Eye className="h-4 w-4" aria-hidden="true" />}
          </button>
        </div>

        {error && (
          <p id="kiosk-pin-gate-error" role="alert" className="text-sm text-danger">
            {error}
          </p>
        )}

        <button type="submit" data-nav className={`${BTN_PRIMARY_SM} h-10 w-full text-sm`} disabled={busy || pin.length < 4}>
          <ShieldCheck className="h-4 w-4" aria-hidden="true" />
          {busy ? 'Checking…' : `Unlock ${area}`}
        </button>
      </form>
    </section>
  )
}

/**
 * Protects Extensions and System settings behind an optional caregiver or profile PIN.
 */
export function PinLockGate({ area }: { area: string }) {
  const { lock, unlockWithPin } = useKiosk()
  const [pin, setPin] = useState('')
  const [showPin, setShowPin] = useState(false)
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  if (!lock || !lock.enabled || lock.unlocked) return null

  const submit = async () => {
    if (pin.length < 4 || busy) return
    setBusy(true)
    setError(null)
    try {
      await unlockWithPin(pin)
      setPin('')
    } catch (e) {
      setError(isAppError(e) ? e.message : "That PIN isn't right")
      setPin('')
    } finally {
      setBusy(false)
    }
  }

  return (
    <PinLockGateView
      area={area}
      lock={lock}
      pin={pin}
      showPin={showPin}
      busy={busy}
      error={error}
      onPinChange={(next) => {
        setError(null)
        setPin(next)
      }}
      onToggleShowPin={() => setShowPin((v) => !v)}
      onSubmit={() => void submit()}
    />
  )
}

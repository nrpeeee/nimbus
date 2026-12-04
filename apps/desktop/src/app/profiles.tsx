// Profiles: who is watching. The picker covers the whole window at start-up (when there is more than one
// profile) and whenever someone chooses "Switch profile"; choosing remounts the app so every page loads that
// person's library, history and settings.
import { invalidateDetails } from '../services/detailsCache'
import { createContext, Fragment, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { api, isAppError } from '../services/api'
import type { ProfileView, ProfilesView } from '../services/types'
import { useAppEvents, useToast } from './state'
import { Lock } from 'lucide-react'
import { NimbusLogo } from '../components/NimbusLogo'
import { BTN_GLASS_SM, BTN_PRIMARY_SM } from '../components/glass'

interface Ctx {
  view: ProfilesView | null
  active: ProfileView | null
  openPicker: () => void
  reload: () => void
}
const ProfilesContext = createContext<Ctx>({ view: null, active: null, openPicker: () => {}, reload: () => {} })
export const useProfiles = () => useContext(ProfilesContext)

export function Avatar({ profile, size = 40 }: { profile: Pick<ProfileView, 'name' | 'color'>; size?: number }) {
  return (
    <span
      aria-hidden
      className="inline-flex flex-none select-none items-center justify-center rounded-full font-display font-bold text-canvas shadow-[inset_0_1px_0_rgba(255,255,255,0.25)]"
      style={{ width: size, height: size, background: profile.color, fontSize: size * 0.44 }}
    >
      {profile.name.trim().charAt(0).toUpperCase() || '?'}
    </span>
  )
}

function PinPad({ profile, onDone, onCancel }: { profile: ProfileView; onDone: (pin: string) => Promise<void>; onCancel: () => void }) {
  const [pin, setPin] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  useEffect(() => input.current?.focus(), [])
  const submit = async () => {
    if (pin.length < 4 || busy) return
    setBusy(true)
    try {
      await onDone(pin)
    } catch (e) {
      setError(isAppError(e) ? e.message : 'That did not work')
      setPin('')
      input.current?.focus()
    } finally {
      setBusy(false)
    }
  }
  return (
    <form
      className="flex w-full max-w-sm flex-col items-center rounded-[22px] p-8 text-center shadow-[0_32px_90px_rgba(0,0,0,0.85)] nimbus-glass-elevated animate-[nimbus-pop_.2s_cubic-bezier(.2,.7,.2,1)_both]"
      onSubmit={(e) => (e.preventDefault(), submit())}
      onKeyDown={(e) => e.key === 'Escape' && onCancel()}
    >
      <Avatar profile={profile} size={72} />
      <h2 className="mt-4 font-display text-2xl font-bold text-pearl">{profile.name}</h2>
      <p className="mt-1 text-sm text-muted">Enter this profile's PIN</p>
      <input
        ref={input}
        type="password"
        inputMode="numeric"
        autoComplete="off"
        maxLength={8}
        value={pin}
        onChange={(e) => {
          setError(null)
          setPin(e.target.value.replace(/\D/g, ''))
        }}
        aria-label="PIN"
        aria-invalid={!!error}
        aria-describedby={error ? 'pin-error' : undefined}
        className="mt-6 w-48 rounded-xl border border-white/10 bg-white/[0.04] px-4 py-3 text-center font-mono text-2xl tracking-[0.5em] text-pearl outline-none focus-visible:border-celeste/60 focus-visible:ring-2 focus-visible:ring-celeste/30"
      />
      {error && (
        <p id="pin-error" role="alert" className="mt-3 text-sm text-danger">
          {error}
        </p>
      )}
      <div className="mt-6 flex gap-3">
        <button type="button" className={BTN_GLASS_SM} onClick={onCancel}>
          Back
        </button>
        <button className={BTN_PRIMARY_SM} disabled={pin.length < 4 || busy}>
          Open
        </button>
      </div>
    </form>
  )
}

function ProfilePicker({ view, onChosen, onCancel }: { view: ProfilesView; onChosen: () => void; onCancel?: () => void }) {
  const toast = useToast()
  const [locked, setLocked] = useState<ProfileView | null>(null)
  const choose = async (p: ProfileView, pin?: string) => {
    await api.selectProfile(p.id, pin ?? null)
    onChosen()
  }
  const onPick = async (p: ProfileView) => {
    if (p.hasPin) return setLocked(p)
    try {
      await choose(p)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not open that profile')
    }
  }
  return (
    <div
      data-overlay
      role="dialog"
      aria-label="Who's watching?"
      onKeyDown={(e) => e.key === 'Escape' && !locked && onCancel?.()}
      className="fixed inset-0 z-[70] flex flex-col items-center justify-center overflow-y-auto bg-canvas bg-[radial-gradient(ellipse_at_50%_35%,rgba(110,139,255,0.16),transparent_60%)] p-8 animate-[nimbus-fade_.2s_ease_both]"
    >
      {locked ? (
        <PinPad profile={locked} onDone={(pin) => choose(locked, pin)} onCancel={() => setLocked(null)} />
      ) : (
        <>
          <NimbusLogo size={56} decorative />
          <h1 className="mt-6 font-display text-4xl font-extrabold tracking-tight text-pearl sm:text-5xl">Who's watching?</h1>
          <div className="mt-12 flex max-w-4xl flex-wrap justify-center gap-6">
            {view.profiles.map((p, i) => {
              const current = p.id === view.activeId
              return (
                <button
                  key={p.id}
                  type="button"
                  onClick={() => onPick(p)}
                  autoFocus={i === 0}
                  aria-label={`${p.name}${p.hasPin ? ', has a PIN' : ''}${current ? ', in use' : ''}`}
                  className={`group relative flex w-40 cursor-pointer flex-col items-center gap-4 rounded-[22px] p-6 transition-[transform,border-color,background-color] duration-200 nimbus-glass hover:-translate-y-1 hover:border-celeste/60 hover:bg-white/[0.07] nimbus-focus ${
                    current ? 'border-celeste/40' : ''
                  }`}
                >
                  <Avatar profile={p} size={96} />
                  <span className="max-w-full truncate font-display text-lg font-semibold text-mist group-hover:text-pearl">{p.name}</span>
                  {p.hasPin && (
                    <span className="absolute right-3 top-3 flex h-7 w-7 items-center justify-center rounded-full bg-canvas/80 text-muted" aria-hidden="true">
                      <Lock className="h-3.5 w-3.5" />
                    </span>
                  )}
                </button>
              )
            })}
          </div>
          {onCancel && (
            <button type="button" className={`${BTN_GLASS_SM} mt-10`} onClick={onCancel}>
              Cancel
            </button>
          )}
        </>
      )}
    </div>
  )
}

/** Wraps the app: shows the picker when it's needed and remounts the children whenever the active profile changes. */
export function ProfileGate({ children }: { children: ReactNode }) {
  const [view, setView] = useState<ProfilesView | null>(null)
  const [picking, setPicking] = useState(false)
  const [epoch, setEpoch] = useState(0)
  const lastActive = useRef<string | null>(null)

  const seq = useRef(0)
  const load = useCallback(() => {
    // An answer that arrives after a newer request was made is out of date.
    const mine = ++seq.current
    api.profiles().then(
      (v) => {
        if (mine !== seq.current) return
        setView(v)
        if (lastActive.current !== null && lastActive.current !== v.activeId) setEpoch((n) => n + 1)
        lastActive.current = v.activeId
      },
      () => mine === seq.current && setView(null), // an older backend without profiles: carry on as one profile
    )
  }, [])
  useEffect(load, [load])
  useAppEvents((e) => {
    if (e.kind === 'libraryChanged' || e.kind === 'profileChanged') invalidateDetails()
    if (e.kind === 'profileChanged') load()
  })

  const value = useMemo<Ctx>(
    () => ({ view, active: view?.profiles.find((p) => p.id === view.activeId) ?? null, openPicker: () => setPicking(true), reload: load }),
    [view, load],
  )
  if (view && (view.needsChoice || picking)) {
    return (
      <ProfilesContext.Provider value={value}>
        <ProfilePicker view={view} onChosen={() => (setPicking(false), load())} onCancel={view.needsChoice ? undefined : () => setPicking(false)} />
      </ProfilesContext.Provider>
    )
  }
  return (
    <ProfilesContext.Provider value={value}>
      <Fragment key={epoch}>{children}</Fragment>
    </ProfilesContext.Provider>
  )
}

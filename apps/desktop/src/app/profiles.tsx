// Profiles: who is watching. The picker covers the whole window at start-up (when there is more than one
// profile) and whenever someone chooses "Switch profile"; choosing remounts the app so every page loads that
// person's library, history and settings.
import { invalidateDetails } from '../services/detailsCache'
import { createContext, Fragment, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { api, isAppError } from '../services/api'
import type { ProfileView, ProfilesView } from '../services/types'
import { useAppEvents, useToast } from './state'
import * as Icon from '../components/Icons'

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
    <span className="avatar" style={{ width: size, height: size, background: profile.color, fontSize: size * 0.46 }} aria-hidden>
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
    <form className="pin-pad" onSubmit={(e) => (e.preventDefault(), submit())} onKeyDown={(e) => e.key === 'Escape' && onCancel()}>
      <Avatar profile={profile} size={72} />
      <h2>{profile.name}</h2>
      <p className="muted">Enter this profile's PIN</p>
      <input
        ref={input}
        className="input pin-input"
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
      />
      {error && <div className="pin-error" role="alert">{error}</div>}
      <div className="pin-actions">
        <button type="button" className="btn ghost" onClick={onCancel}>Back</button>
        <button className="btn primary" disabled={pin.length < 4 || busy}>Open</button>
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
    <div className="profile-gate" role="dialog" aria-label="Who's watching?">
      {locked ? (
        <PinPad profile={locked} onDone={(pin) => choose(locked, pin)} onCancel={() => setLocked(null)} />
      ) : (
        <>
          <h1>Who's watching?</h1>
          <div className="profile-grid">
            {view.profiles.map((p, i) => (
              <button key={p.id} className={`profile-tile${p.id === view.activeId ? ' current' : ''}`} onClick={() => onPick(p)} autoFocus={i === 0}>
                <Avatar profile={p} size={112} />
                <span className="name">{p.name}</span>
                {p.hasPin && <span className="lock" role="img" aria-label="Has a PIN"><Icon.Shield width={14} /></span>}
              </button>
            ))}
          </div>
          {onCancel && <button className="btn ghost" onClick={onCancel}>Cancel</button>}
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

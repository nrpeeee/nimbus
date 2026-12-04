// Profiles: who is watching. The picker covers the whole window at every start-up (when there is more than one
// profile) and whenever someone chooses "Switch profile"; choosing remounts the app so every page loads that
// person's library, history and settings.
import { invalidateDetails } from '../services/detailsCache'
import { createContext, Fragment, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import { api, isAppError } from '../services/api'
import type { ProfileView, ProfilesView } from '../services/types'
import { useAppEvents, useToast } from './state'
import { Lock, X } from 'lucide-react'
import { NimbusLogo } from '../components/NimbusLogo'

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
    <span className="nm-avatar" style={{ width: size, height: size, fontSize: size * 0.42, ['--av' as string]: profile.color }} aria-hidden>
      {profile.name.trim().charAt(0).toUpperCase() || '?'}
    </span>
  )
}

const GATE_FOCUS = 'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent focus-visible:ring-offset-2 focus-visible:ring-offset-canvas'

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
    <div role="dialog" aria-modal="true" aria-label={`Enter PIN for ${profile.name}`} className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm" onClick={onCancel}>
      <form
        onSubmit={(e) => (e.preventDefault(), submit())}
        onKeyDown={(e) => e.key === 'Escape' && onCancel()}
        onClick={(e) => e.stopPropagation()}
        className="w-full max-w-xs rounded-2xl border border-hairline bg-canvas/90 p-5 text-ink backdrop-blur-xl"
      >
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2.5">
            <Avatar profile={profile} size={32} />
            <div>
              <h2 className="text-sm font-semibold">Enter PIN</h2>
              <p className="text-[11px] text-faint">Profile: {profile.name}</p>
            </div>
          </div>
          <button type="button" aria-label="Close PIN prompt" onClick={onCancel} className="flex h-7 w-7 items-center justify-center rounded-full text-muted hover:bg-ink/10">
            <X className="h-4 w-4" />
          </button>
        </div>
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
          placeholder="Profile PIN"
          aria-label="PIN"
          className="mt-4 h-10 w-full rounded-lg border border-hairline-strong bg-ink/[0.04] px-3 text-sm tracking-widest text-ink placeholder:text-faint focus:outline-none focus:ring-2 focus:ring-accent"
        />
        {error && <p className="mt-2 text-xs text-rose-400" role="alert">{error}</p>}
        <div className="mt-4 flex justify-end gap-2">
          <button type="button" onClick={onCancel} className="cursor-pointer rounded-full border border-hairline-strong px-4 py-1.5 text-xs font-medium text-ink-2 hover:bg-ink/[0.06]">Cancel</button>
          <button disabled={pin.length < 4 || busy} className="cursor-pointer rounded-full bg-accent px-4 py-1.5 text-xs font-semibold text-[#090A0F] hover:brightness-110 disabled:opacity-50">Unlock</button>
        </div>
      </form>
    </div>
  )
}

function ProfilePicker({ view, onChosen, onCancel }: { view: ProfilesView; onChosen: () => void; onCancel?: () => void }) {
  const toast = useToast()
  const [locked, setLocked] = useState<ProfileView | null>(null)
  const [focused, setFocused] = useState(() => Math.max(0, view.profiles.findIndex((p) => p.id === view.activeId)))
  const tiles = useRef<(HTMLButtonElement | null)[]>([])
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
  const onKey = (e: React.KeyboardEvent, i: number) => {
    const n = view.profiles.length
    if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return
    e.preventDefault()
    const next = (i + (e.key === 'ArrowRight' ? 1 : n - 1)) % n
    setFocused(next)
    tiles.current[next]?.focus()
  }
  // "Manage profiles" lives in Settings: close the picker if it can be closed, or open the active profile first.
  const manage = async () => {
    if (onCancel) onCancel()
    else {
      const active = view.profiles.find((p) => p.id === view.activeId)
      if (!active || active.hasPin) return toast('info', 'Pick a profile first, then open Settings')
      try {
        await choose(active)
      } catch {
        return
      }
    }
    window.location.hash = '/settings'
  }
  return (
    <div className="relative flex min-h-screen w-full select-none flex-col items-center justify-center overflow-hidden bg-canvas px-6 py-12 text-ink" role="dialog" aria-label="Who's watching?">
      <div
        aria-hidden="true"
        className="pointer-events-none fixed inset-x-0 top-0 h-[440px]"
        style={{ background: 'radial-gradient(ellipse 65% 55% at 50% -10%, rgba(110, 139, 255, 0.16) 0%, rgba(110, 139, 255, 0.04) 45%, transparent 78%)' }}
      />
      <div className="absolute left-6 top-6 flex items-center gap-3">
        <NimbusLogo size={40} />
        <span className="text-sm font-semibold tracking-tight opacity-80">Nimbus</span>
      </div>
      <div className="relative z-10 flex w-full max-w-3xl flex-col items-center">
        <h1 className="text-center font-editorial text-4xl font-normal tracking-tight sm:text-[52px]">Who's watching?</h1>
        <p className="mt-2 text-center text-xs text-faint sm:text-sm">Select a profile to load its saved library, Continue Watching, and settings</p>
        <div className="mt-10 flex flex-wrap items-center justify-center gap-5 sm:gap-7">
          {view.profiles.map((p, i) => {
            const on = i === focused
            return (
              <button
                key={p.id}
                ref={(el) => { tiles.current[i] = el }}
                type="button"
                onClick={() => onPick(p)}
                onMouseEnter={() => setFocused(i)}
                onFocus={() => setFocused(i)}
                onKeyDown={(e) => onKey(e, i)}
                autoFocus={i === focused}
                aria-label={`Select profile ${p.name}${p.hasPin ? ' (PIN protected)' : ''}`}
                className={`group flex w-[138px] cursor-pointer flex-col items-center rounded-2xl border px-4 py-5 transition-all duration-200 ease-out sm:w-[152px] ${GATE_FOCUS} ${
                  on ? 'scale-[1.03] border-accent bg-ink/[0.04] ring-1 ring-accent/35' : 'border-hairline bg-ink/[0.02] hover:border-hairline-strong hover:bg-ink/[0.04]'
                }`}
              >
                <span className={`transition-transform duration-200 group-hover:scale-[1.04] ${on ? 'drop-shadow-[0_0_18px_rgba(110,139,255,0.35)]' : ''}`}>
                  <Avatar profile={p} size={96} />
                </span>
                <div className="mt-4 flex items-center gap-1.5">
                  <span className={`max-w-[100px] truncate text-sm font-medium ${on ? 'font-semibold text-ink' : 'text-muted'}`}>{p.name}</span>
                  {p.hasPin && <Lock className="h-3 w-3 shrink-0 text-faint" aria-label="Has a PIN" />}
                </div>
              </button>
            )
          })}
        </div>
        <button type="button" onClick={manage} className={`mt-10 cursor-pointer rounded-full border border-hairline bg-ink/[0.04] px-5 py-2 text-xs font-medium text-muted backdrop-blur-xl transition-colors hover:bg-ink/[0.08] hover:text-ink ${GATE_FOCUS}`}>
          Manage profiles
        </button>
      </div>
      {locked && <PinPad profile={locked} onDone={(pin) => choose(locked, pin)} onCancel={() => setLocked(null)} />}
    </div>
  )
}

/** Wraps the app: shows the picker when it's needed and remounts the children whenever the active profile changes. */
export function ProfileGate({ children }: { children: ReactNode }) {
  const [view, setView] = useState<ProfilesView | null>(null)
  const [picking, setPicking] = useState(false)
  // Every launch opens on "Who's watching?" when there is more than one profile; once someone is picked it's gone.
  const [atLaunch, setAtLaunch] = useState(true)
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
  const launchChoice = atLaunch && view !== null && view.profiles.length > 1
  if (view && (view.needsChoice || picking || launchChoice)) {
    return (
      <ProfilesContext.Provider value={value}>
        <ProfilePicker
          view={view}
          onChosen={() => (setPicking(false), setAtLaunch(false), load())}
          onCancel={view.needsChoice || launchChoice ? undefined : () => setPicking(false)}
        />
      </ProfilesContext.Provider>
    )
  }
  return (
    <ProfilesContext.Provider value={value}>
      <Fragment key={epoch}>{children}</Fragment>
    </ProfilesContext.Provider>
  )
}

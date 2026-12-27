import { useState } from 'react'
import { Lock, Plus, Trash2 } from 'lucide-react'
import { api, isAppError } from '../../services/api'
import type { ProfileView } from '../../services/types'
import { useToast } from '../../app/state'
import { Avatar, useProfiles } from '../../app/profiles'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM } from '../../components/glass'
import { Switch, TextField } from '../../components/controls'
import { BTN_DANGER_SM, Group, Row, TAG, TAG_ACCENT } from './rows'

const COLORS = ['#6E8BFF', '#F59E0B', '#FB7185', '#34D399', '#60A5FA', '#2DD4BF', '#F472B6', '#A3E635']

function Swatches({ value, onPick }: { value: string; onPick: (c: string) => void }) {
  return (
    <span role="group" aria-label="Profile color" className="flex items-center gap-1.5">
      {COLORS.map((c) => {
        const on = value.toUpperCase() === c
        return (
          <button
            key={c}
            type="button"
            aria-label={c}
            aria-pressed={on}
            onClick={() => onPick(c)}
            style={{ background: c }}
            className={`h-6 w-6 cursor-pointer rounded-full nimbus-focus ${on ? 'outline-2 outline-offset-2 outline-pearl focus-visible:outline-accent' : ''}`}
          />
        )
      })}
    </span>
  )
}

type PinAction = { id: string; mode: 'set' | 'remove' | 'delete' }

/** Add, rename, recolor, lock and delete profiles. Everything here applies to this device. */
export function ProfilesSection() {
  const { view, error, reload } = useProfiles()
  const toast = useToast()
  const [editing, setEditing] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [color, setColor] = useState<string>(COLORS[0] ?? '')
  const [pinAction, setPinAction] = useState<PinAction | null>(null)
  const [curPin, setCurPin] = useState('')
  const [newPin, setNewPin] = useState('')
  const [addName, setAddName] = useState('')
  const [addColor, setAddColor] = useState<string>(COLORS[0] ?? '')
  const [addPin, setAddPin] = useState('')
  const [busy, setBusy] = useState(false)

  if (!view) {
    if (!error) return null
    return (
      <Group id="profiles" title="Profiles">
        <Row label="Profiles couldn't be loaded" help={<span role="alert" className="text-warn">{error}</span>}>
          <button type="button" data-nav className={BTN_GLASS_SM} onClick={reload}>
            Try again
          </button>
        </Row>
      </Group>
    )
  }
  const fail = (e: unknown) => toast('error', isAppError(e) ? e.message : 'That did not work')
  const run = async (f: () => Promise<unknown>, ok?: string) => {
    setBusy(true)
    try {
      await f()
      if (ok) toast('ok', ok)
      reload()
      return true
    } catch (e) {
      fail(e)
      return false
    } finally {
      setBusy(false)
    }
  }
  const digits = (s: string) => s.replace(/\D/g, '').slice(0, 8)
  const beginEdit = (p: ProfileView) => {
    setEditing(p.id)
    setName(p.name)
    setColor(p.color)
    setPinAction(null)
  }
  const openPin = (p: ProfileView, mode: PinAction['mode']) => {
    setPinAction({ id: p.id, mode })
    setCurPin('')
    setNewPin('')
    setEditing(null)
  }
  const submitPin = async (p: ProfileView) => {
    if (!pinAction) return
    const ok = await run(
      () =>
        pinAction.mode === 'delete'
          ? api.deleteProfile(p.id, p.hasPin ? curPin : null)
          : api.setProfilePin(p.id, pinAction.mode === 'set' ? newPin : null, p.hasPin ? curPin : null),
      pinAction.mode === 'delete' ? `${p.name} deleted` : pinAction.mode === 'set' ? 'PIN set' : 'PIN removed',
    )
    if (ok) setPinAction(null)
  }
  const add = async () => {
    const trimmed = addName.trim()
    if (!trimmed) return
    const ok = await run(() => api.createProfile(trimmed, addColor, addPin || null), `${trimmed} added`)
    if (ok) {
      setAddName('')
      setAddPin('')
    }
  }

  return (
    <Group
      id="profiles"
      title="Profiles"
      intro="Each profile has its own saved titles, watch history and settings, so everyone gets their own Continue watching row. Extensions are shared. When you sign in to sync, every profile and its library follow your account to your other devices. PINs stay on the device where you set them. A PIN keeps someone from opening a profile by accident; it isn't strong security."
    >
      <ul className="divide-y divide-white/[0.06]">
        {view.profiles.map((p) => {
          const active = p.id === view.activeId
          const pinOpen = pinAction?.id === p.id
          return (
            <li key={p.id} className="px-4 py-3">
              <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between sm:gap-4">
                <div className="flex min-w-0 flex-1 items-center gap-3">
                  <Avatar profile={p} size={32} />
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-pearl">
                      <span className="truncate">{p.name}</span>
                      {active && <span className={TAG_ACCENT}>In use</span>}
                      {p.hasPin && (
                        <span className={TAG}>
                          <Lock className="h-3 w-3" aria-hidden="true" /> PIN
                        </span>
                      )}
                    </div>
                    <span className="block text-xs text-muted">{p.isDefault ? 'Main profile' : 'Own library and settings'}</span>
                  </div>
                </div>
                <div className="flex shrink-0 flex-wrap items-center gap-2 pl-11 sm:justify-end sm:pl-0">
                  <button type="button" className={BTN_GLASS_SM} aria-expanded={editing === p.id} onClick={() => (editing === p.id ? setEditing(null) : beginEdit(p))}>
                    Edit
                  </button>
                  <button type="button" className={BTN_GLASS_SM} onClick={() => openPin(p, 'set')}>
                    {p.hasPin ? 'Change PIN' : 'Set PIN'}
                  </button>
                  {p.hasPin && (
                    <button type="button" className={BTN_GHOST_SM} onClick={() => openPin(p, 'remove')}>
                      Remove PIN
                    </button>
                  )}
                  {!p.isDefault && (
                    <button
                      type="button"
                      disabled={active}
                      title={active ? 'Switch to another profile first' : `Delete ${p.name}`}
                      aria-label={`Delete ${p.name}`}
                      onClick={() => openPin(p, 'delete')}
                      className="flex h-8 w-8 cursor-pointer items-center justify-center rounded-lg text-muted transition-colors hover:bg-white/[0.08] hover:text-danger disabled:cursor-not-allowed disabled:opacity-40 nimbus-focus"
                    >
                      <Trash2 className="h-4 w-4" aria-hidden="true" />
                    </button>
                  )}
                </div>
              </div>
              {editing === p.id && (
                <form
                  className="mt-3 flex flex-wrap items-center gap-3 pl-11"
                  onSubmit={(e) => (e.preventDefault(), run(() => api.updateProfile(p.id, { name: name.trim(), color }), 'Saved').then((ok) => ok && setEditing(null)))}
                >
                  <TextField value={name} maxLength={24} onChange={(e) => setName(e.target.value)} aria-label="Profile name" className="w-44" />
                  <Swatches value={color} onPick={setColor} />
                  <button className={BTN_PRIMARY_SM} disabled={busy || !name.trim()}>Save</button>
                </form>
              )}
              {pinOpen && pinAction && (
                <form className="mt-3 flex flex-wrap items-center gap-3 pl-11" onSubmit={(e) => (e.preventDefault(), submitPin(p))}>
                  {pinAction.mode === 'delete' && <span className="text-sm text-mist">Delete {p.name} and everything in it, on every synced device too?</span>}
                  {p.hasPin && (
                    <TextField
                      type="password"
                      inputMode="numeric"
                      autoComplete="off"
                      placeholder="Current PIN"
                      value={curPin}
                      onChange={(e) => setCurPin(digits(e.target.value))}
                      aria-label="Current PIN"
                      className="w-36"
                    />
                  )}
                  {pinAction.mode === 'set' && (
                    <TextField
                      type="password"
                      inputMode="numeric"
                      autoComplete="off"
                      placeholder="New PIN (4–8 digits)"
                      value={newPin}
                      onChange={(e) => setNewPin(digits(e.target.value))}
                      aria-label="New PIN"
                      className="w-44"
                    />
                  )}
                  <button
                    className={pinAction.mode === 'delete' ? BTN_DANGER_SM : BTN_PRIMARY_SM}
                    disabled={busy || (p.hasPin && curPin.length < 4) || (pinAction.mode === 'set' && newPin.length < 4)}
                  >
                    {pinAction.mode === 'delete' ? 'Delete' : pinAction.mode === 'set' ? 'Save PIN' : 'Remove PIN'}
                  </button>
                  <button type="button" className={BTN_GHOST_SM} onClick={() => setPinAction(null)}>
                    Cancel
                  </button>
                </form>
              )}
            </li>
          )
        })}
      </ul>

      <div className="px-4 py-3.5">
        {view.profiles.length < 8 ? (
          <form className="space-y-3" onSubmit={(e) => (e.preventDefault(), addName.trim() && add())}>
            <div>
              <h3 className="text-[13px] font-medium text-pearl">Add a profile</h3>
              <p className="mt-0.5 text-xs text-muted">It starts with a copy of the main profile's settings. A PIN is optional.</p>
            </div>
            <div className="flex flex-wrap items-end gap-x-4 gap-y-3">
              <div className="flex flex-col gap-1">
                <label htmlFor="new-profile-name" className="text-[11px] font-medium text-muted">Name</label>
                <TextField id="new-profile-name" placeholder="Name" value={addName} maxLength={24} onChange={(e) => setAddName(e.target.value)} className="w-44" />
              </div>
              <div className="flex flex-col gap-1">
                <span className="text-[11px] font-medium text-muted">Color</span>
                <div className="flex h-8 items-center">
                  <Swatches value={addColor} onPick={setAddColor} />
                </div>
              </div>
              <div className="flex flex-col gap-1">
                <label htmlFor="new-profile-pin" className="text-[11px] font-medium text-muted">PIN (optional)</label>
                <TextField
                  id="new-profile-pin"
                  type="password"
                  inputMode="numeric"
                  autoComplete="off"
                  placeholder="4–8 digits"
                  value={addPin}
                  onChange={(e) => setAddPin(digits(e.target.value))}
                  className="w-36"
                />
              </div>
              <button className={BTN_PRIMARY_SM} disabled={busy || !addName.trim() || (addPin.length > 0 && addPin.length < 4)}>
                <Plus className="h-4 w-4" aria-hidden="true" /> Add
              </button>
            </div>
          </form>
        ) : (
          <p className="text-xs text-muted">Up to 8 profiles</p>
        )}
      </div>

      {view.profiles.length > 1 && (
        <Row
          label="Ask who's watching when Nimbus starts"
          help="Off: Nimbus opens straight to whoever used it last (unless that profile has a PIN). You can always switch from the rail."
        >
          <Switch checked={view.askAtLaunch} onChange={(v) => run(() => api.setAskAtLaunch(v))} label="Ask who's watching at start-up" />
        </Row>
      )}
    </Group>
  )
}

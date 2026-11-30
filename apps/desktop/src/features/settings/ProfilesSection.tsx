import { useState } from 'react'
import { api, isAppError } from '../../services/api'
import type { ProfileView } from '../../services/types'
import { useToast } from '../../app/state'
import { Avatar, useProfiles } from '../../app/profiles'
import * as Icon from '../../components/Icons'

const COLORS = ['#F59E0B', '#FB7185', '#34D399', '#60A5FA', '#FDBA74', '#2DD4BF', '#F472B6', '#A3E635']

function Swatches({ value, onPick }: { value: string; onPick: (c: string) => void }) {
  return (
    <span className="color-field" role="group" aria-label="Profile color">
      {COLORS.map((c) => (
        <button key={c} type="button" className={`swatch${value.toUpperCase() === c ? ' on' : ''}`} style={{ background: c }} aria-label={c} aria-pressed={value.toUpperCase() === c} onClick={() => onPick(c)} />
      ))}
    </span>
  )
}

type PinAction = { id: string; mode: 'set' | 'remove' | 'delete' }

/** Add, rename, recolor, lock and delete profiles. Everything here applies to this device. */
export function ProfilesSection() {
  const { view, reload } = useProfiles()
  const toast = useToast()
  const [editing, setEditing] = useState<string | null>(null)
  const [name, setName] = useState('')
  const [color, setColor] = useState<string>(COLORS[0] ?? '')
  const [pinAction, setPinAction] = useState<PinAction | null>(null)
  const [curPin, setCurPin] = useState('')
  const [newPin, setNewPin] = useState('')
  const [addName, setAddName] = useState('')
  const [addColor, setAddColor] = useState<string>(COLORS[1] ?? '')
  const [addPin, setAddPin] = useState('')
  const [busy, setBusy] = useState(false)

  if (!view) return null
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
    <div className="card set-group">
      <h2>Profiles</h2>
      <div className="set-row" style={{ alignItems: 'flex-start' }}>
        <div>
          <div className="label">Who's watching</div>
          <div className="help">
            Each profile has its own saved titles, watch history and settings, so everyone gets their own Continue Watching. Add-ons are shared. When you sign in to sync, every profile and its library follow your account to your other devices. PINs stay on the device where you set them. A PIN keeps someone from opening a profile by accident; it isn't strong security.
          </div>
        </div>
      </div>
      <div className="profile-list">
        {view.profiles.map((p) => {
          const active = p.id === view.activeId
          const pinOpen = pinAction?.id === p.id
          return (
            <div key={p.id} className="profile-row">
              <Avatar profile={p} size={40} />
              <div className="grow">
                <span className="nm">
                  {p.name} {active && <span className="chip accent">In use</span>} {p.hasPin && <span className="chip"><Icon.Shield /> PIN</span>}
                </span>
                <span className="faint" style={{ fontSize: 12.5 }}>{p.isDefault ? 'Main profile' : 'Own library and settings'}</span>
              </div>
              <div className="acts">
                <button className="btn sm" onClick={() => (editing === p.id ? setEditing(null) : beginEdit(p))}>Edit</button>
                <button className="btn sm" onClick={() => openPin(p, 'set')}>{p.hasPin ? 'Change PIN' : 'Set PIN'}</button>
                {p.hasPin && <button className="btn sm ghost" onClick={() => openPin(p, 'remove')}>Remove PIN</button>}
                {!p.isDefault && (
                  <button className="icon-btn" disabled={active} title={active ? 'Switch to another profile first' : `Delete ${p.name}`} aria-label={`Delete ${p.name}`} onClick={() => openPin(p, 'delete')}>
                    <Icon.Trash />
                  </button>
                )}
              </div>
              {editing === p.id && (
                <form className="profile-edit" onSubmit={(e) => (e.preventDefault(), run(() => api.updateProfile(p.id, { name: name.trim(), color }), 'Saved').then((ok) => ok && setEditing(null)))}>
                  <input className="input" value={name} maxLength={24} onChange={(e) => setName(e.target.value)} aria-label="Profile name" style={{ width: 180 }} />
                  <Swatches value={color} onPick={setColor} />
                  <button className="btn sm primary" disabled={busy || !name.trim()}>Save</button>
                </form>
              )}
              {pinOpen && pinAction && (
                <form className="profile-edit" onSubmit={(e) => (e.preventDefault(), submitPin(p))}>
                  {pinAction.mode === 'delete' && <span className="muted" style={{ fontSize: 13 }}>Delete {p.name} and everything in it, on every synced device too?</span>}
                  {p.hasPin && (
                    <input className="input" type="password" inputMode="numeric" autoComplete="off" placeholder="Current PIN" value={curPin} onChange={(e) => setCurPin(digits(e.target.value))} aria-label="Current PIN" style={{ width: 140 }} />
                  )}
                  {pinAction.mode === 'set' && (
                    <input className="input" type="password" inputMode="numeric" autoComplete="off" placeholder="New PIN (4–8 digits)" value={newPin} onChange={(e) => setNewPin(digits(e.target.value))} aria-label="New PIN" style={{ width: 170 }} />
                  )}
                  <button
                    className={`btn sm ${pinAction.mode === 'delete' ? 'danger' : 'primary'}`}
                    disabled={busy || (p.hasPin && curPin.length < 4) || (pinAction.mode === 'set' && newPin.length < 4)}
                  >
                    {pinAction.mode === 'delete' ? 'Delete' : pinAction.mode === 'set' ? 'Save PIN' : 'Remove PIN'}
                  </button>
                  <button type="button" className="btn sm ghost" onClick={() => setPinAction(null)}>Cancel</button>
                </form>
              )}
            </div>
          )
        })}
      </div>

      {view.profiles.length < 8 ? (
        <form className="set-row" style={{ alignItems: 'flex-start', flexWrap: 'wrap' }} onSubmit={(e) => (e.preventDefault(), addName.trim() && add())}>
          <div>
            <div className="label">Add a profile</div>
            <div className="help">It starts with a copy of the main profile's settings. A PIN is optional.</div>
          </div>
          <div className="ctl">
            <input className="input" placeholder="Name" value={addName} maxLength={24} onChange={(e) => setAddName(e.target.value)} aria-label="New profile name" style={{ width: 150 }} />
            <Swatches value={addColor} onPick={setAddColor} />
            <input className="input" type="password" inputMode="numeric" autoComplete="off" placeholder="PIN (optional)" value={addPin} onChange={(e) => setAddPin(digits(e.target.value))} aria-label="PIN for the new profile" style={{ width: 130 }} />
            <button className="btn primary" disabled={busy || !addName.trim() || (addPin.length > 0 && addPin.length < 4)}><Icon.Plus /> Add</button>
          </div>
        </form>
      ) : (
        <div className="set-row"><div className="help">That's the most profiles (8).</div></div>
      )}

      {view.profiles.length > 1 && (
        <div className="set-row">
          <div>
            <div className="label">Ask who's watching when Nimbus starts</div>
            <div className="help">Off: Nimbus opens straight to whoever used it last (unless that profile has a PIN). You can always switch from the account menu in the top bar.</div>
          </div>
          <div className="ctl">
            <input className="switch" type="checkbox" checked={view.askAtLaunch} onChange={(e) => run(() => api.setAskAtLaunch(e.target.checked))} aria-label="Ask who's watching at start-up" />
          </div>
        </div>
      )}
    </div>
  )
}

import { useCallback, useEffect, useState } from 'react'
import {
  Bluetooth,
  Download,
  Eye,
  EyeOff,
  HardDrive,
  Headphones,
  Lock,
  Moon,
  Power,
  RefreshCw,
  RotateCcw,
  Shield,
  Sun,
  Trash2,
  Volume2,
  VolumeX,
  Wifi,
  WifiOff,
} from 'lucide-react'
import { api, isAppError } from '../../services/api'
import type {
  AudioSystemStatus,
  BluetoothDevice,
  BrightnessInfo,
  KioskLockMode,
  KioskLockView,
  NetworkStatus,
  OsUpdateStatus,
  PowerAction,
  ProfileView,
  WifiNetwork,
} from '../../services/types'
import { useKiosk } from '../../app/kiosk'
import { useProfiles } from '../../app/profiles'
import { useToast } from '../../app/state'
import { Notice, Spinner } from '../../components/ui'
import { PinLockGate } from '../../components/PinLockGate'
import { BTN_GHOST_SM, BTN_GLASS_SM, BTN_PRIMARY_SM, TAG, TAG_ACCENT, TAG_DANGER, TAG_OK, TAG_WARN } from '../../components/glass'
import { TextField } from '../../components/controls'
import { RangeField } from './controls'
import { BTN_DANGER_GLASS_SM, BTN_DANGER_SM, Group, Row, Select } from './rows'

const digitsOnly = (s: string) => s.replace(/\D/g, '').slice(0, 8)

export const POWER_COPY: Record<PowerAction, { label: string; confirmTitle: string; confirmBody: string; confirmAction: string }> = {
  sleep: {
    label: 'Sleep',
    confirmTitle: 'Put this computer to sleep?',
    confirmBody: 'Playback will stop and the screen will turn off. Press the power button or a key to wake it up.',
    confirmAction: 'Sleep now',
  },
  restart: {
    label: 'Restart',
    confirmTitle: 'Restart this computer?',
    confirmBody: 'Nimbus will close and restart the system. It will open back into Nimbus automatically.',
    confirmAction: 'Restart now',
  },
  shutdown: {
    label: 'Shut Down',
    confirmTitle: 'Shut down this computer?',
    confirmBody: 'The computer will power off completely. Press the power button when you want to watch again.',
    confirmAction: 'Shut down now',
  },
}

// ───────────────────────────── Wi-Fi Manager ─────────────────────────────

export function WifiManagerCard({
  network,
  networks,
  scanning,
  busySsid,
  selectedSsid,
  password,
  showPassword,
  supported,
  onScan,
  onSelectSsid,
  onPasswordChange,
  onToggleShowPassword,
  onConnect,
  onForget,
}: {
  network: NetworkStatus | null
  networks: WifiNetwork[]
  scanning: boolean
  busySsid: string | null
  selectedSsid: string | null
  password: string
  showPassword: boolean
  supported: boolean
  onScan: () => void
  onSelectSsid: (ssid: string | null) => void
  onPasswordChange: (pw: string) => void
  onToggleShowPassword: () => void
  onConnect: (ssid: string, password: string | null) => void
  onForget: (ssid: string) => void
}) {
  const statusTag = network?.connected ? (
    <span className={TAG_OK}>
      <Wifi className="h-3 w-3" aria-hidden="true" />
      {network.kind === 'ethernet' ? 'Wired' : network.ssid ?? 'Connected'}
      {network.signal != null ? ` · ${network.signal}%` : ''}
    </span>
  ) : (
    <span className={TAG_WARN}>
      <WifiOff className="h-3 w-3" aria-hidden="true" />
      Offline
    </span>
  )

  return (
    <Group
      id="kiosk-wifi"
      title="Wi-Fi"
      extra={statusTag}
      intro="Connect this device to a wireless network using NetworkManager."
    >
      <div className="space-y-3 p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-muted">
            {networks.length > 0 ? `${networks.length} nearby ${networks.length === 1 ? 'network' : 'networks'}` : 'Scan to find nearby Wi-Fi networks.'}
          </p>
          <button type="button" data-nav className={BTN_GLASS_SM} onClick={onScan} disabled={scanning || !supported}>
            {scanning ? <Spinner small /> : <RefreshCw className="h-4 w-4" aria-hidden="true" />}
            {scanning ? 'Scanning…' : 'Scan Wi-Fi'}
          </button>
        </div>

        {networks.length > 0 && (
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.08]" aria-label="Nearby Wi-Fi networks">
            {networks.map((net) => {
              const isOpen = net.security === 'Open'
              const expanded = selectedSsid === net.ssid
              const working = busySsid === net.ssid
              return (
                <li key={net.ssid} className="px-3 py-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div className="min-w-0 flex-1">
                      <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-pearl">
                        <Wifi className="h-4 w-4 flex-none text-mist" aria-hidden="true" />
                        <span className="truncate">{net.ssid}</span>
                        {net.inUse && <span className={TAG_OK}>Connected</span>}
                        {net.saved && !net.inUse && <span className={TAG}>Saved</span>}
                      </div>
                      <p className="mt-0.5 pl-6 text-xs text-muted">
                        Signal {net.signal}% · {isOpen ? 'Open' : net.security}
                      </p>
                    </div>
                    <div className="flex flex-wrap items-center gap-2">
                      {!net.inUse && (
                        <button
                          type="button"
                          data-nav
                          className={BTN_PRIMARY_SM}
                          disabled={working || !supported}
                          onClick={() => {
                            if (isOpen || net.saved) onConnect(net.ssid, null)
                            else onSelectSsid(expanded ? null : net.ssid)
                          }}
                        >
                          {working ? <Spinner small /> : null}
                          Connect
                        </button>
                      )}
                      {(net.saved || net.inUse) && (
                        <button
                          type="button"
                          data-nav
                          className={BTN_GHOST_SM}
                          disabled={working || !supported}
                          onClick={() => onForget(net.ssid)}
                          aria-label={`Forget ${net.ssid}`}
                        >
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                          Forget
                        </button>
                      )}
                    </div>
                  </div>

                  {expanded && (
                    <form
                      className="mt-3 flex flex-wrap items-center gap-2 pl-6"
                      onSubmit={(e) => {
                        e.preventDefault()
                        onConnect(net.ssid, password)
                      }}
                    >
                      <div className="relative flex w-64 items-center">
                        <TextField
                          type={showPassword ? 'text' : 'password'}
                          autoComplete="off"
                          value={password}
                          onChange={(e) => onPasswordChange(e.target.value)}
                          placeholder={`Password for ${net.ssid}`}
                          aria-label={`Wi-Fi password for ${net.ssid}`}
                          className="w-full pr-9"
                        />
                        <button
                          type="button"
                          onClick={onToggleShowPassword}
                          aria-label={showPassword ? 'Hide password' : 'Show password'}
                          aria-pressed={showPassword}
                          className="absolute right-1 flex h-6 w-6 cursor-pointer items-center justify-center rounded text-muted hover:text-pearl nimbus-focus"
                        >
                          {showPassword ? <EyeOff className="h-3.5 w-3.5" aria-hidden="true" /> : <Eye className="h-3.5 w-3.5" aria-hidden="true" />}
                        </button>
                      </div>
                      <button type="submit" data-nav className={BTN_PRIMARY_SM} disabled={working || password.length === 0}>
                        {working ? <Spinner small /> : null}
                        Join
                      </button>
                      <button type="button" data-nav className={BTN_GHOST_SM} onClick={() => onSelectSsid(null)}>
                        Cancel
                      </button>
                    </form>
                  )}
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </Group>
  )
}

// ───────────────────────────── Bluetooth Manager ─────────────────────────────

export function BluetoothManagerCard({
  devices,
  scanning,
  busyAddress,
  supported,
  onScan,
  onConnect,
  onDisconnect,
  onRemove,
}: {
  devices: BluetoothDevice[]
  scanning: boolean
  busyAddress: string | null
  supported: boolean
  onScan: () => void
  onConnect: (address: string) => void
  onDisconnect: (address: string) => void
  onRemove: (address: string) => void
}) {
  return (
    <Group
      id="kiosk-bluetooth"
      title="Bluetooth"
      intro="Pair and connect Bluetooth headphones, speakers, or remote controls via BlueZ."
    >
      <div className="space-y-3 p-4">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <p className="text-xs text-muted">
            {devices.length > 0
              ? `${devices.length} Bluetooth ${devices.length === 1 ? 'device' : 'devices'}`
              : 'Put your headphones or remote into pairing mode, then scan.'}
          </p>
          <button type="button" data-nav className={BTN_GLASS_SM} onClick={onScan} disabled={scanning || !supported}>
            {scanning ? <Spinner small /> : <Bluetooth className="h-4 w-4" aria-hidden="true" />}
            {scanning ? 'Scanning (6s)…' : 'Scan Bluetooth'}
          </button>
        </div>

        {devices.length > 0 && (
          <ul className="divide-y divide-white/[0.06] overflow-hidden rounded-lg border border-white/[0.08]" aria-label="Bluetooth devices">
            {devices.map((dev) => {
              const working = busyAddress === dev.address
              return (
                <li key={dev.address} className="flex flex-wrap items-center justify-between gap-3 px-3 py-2.5">
                  <div className="min-w-0 flex-1">
                    <div className="flex flex-wrap items-center gap-2 text-[13px] font-medium text-pearl">
                      <Headphones className="h-4 w-4 flex-none text-mist" aria-hidden="true" />
                      <span className="truncate">{dev.name}</span>
                      {dev.connected && <span className={TAG_OK}>Connected</span>}
                      {dev.paired && !dev.connected && <span className={TAG}>Paired</span>}
                    </div>
                    <p className="mt-0.5 pl-6 font-mono text-[11px] text-muted">{dev.address}</p>
                  </div>
                  <div className="flex flex-wrap items-center gap-2">
                    {dev.connected ? (
                      <button type="button" data-nav className={BTN_GLASS_SM} disabled={working || !supported} onClick={() => onDisconnect(dev.address)}>
                        {working ? <Spinner small /> : null}
                        Disconnect
                      </button>
                    ) : (
                      <button type="button" data-nav className={BTN_PRIMARY_SM} disabled={working || !supported} onClick={() => onConnect(dev.address)}>
                        {working ? <Spinner small /> : null}
                        {dev.paired ? 'Connect' : 'Pair & connect'}
                      </button>
                    )}
                    {dev.paired && (
                      <button
                        type="button"
                        data-nav
                        className={BTN_GHOST_SM}
                        disabled={working || !supported}
                        onClick={() => onRemove(dev.address)}
                        aria-label={`Remove ${dev.name}`}
                      >
                        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        Remove
                      </button>
                    )}
                  </div>
                </li>
              )
            })}
          </ul>
        )}
      </div>
    </Group>
  )
}

// ───────────────────────────── Display & Audio ─────────────────────────────

export function DisplayAudioCard({
  brightness,
  audio,
  supported,
  onSetBrightness,
  onSetVolume,
  onToggleMute,
  onSelectSink,
}: {
  brightness: BrightnessInfo
  audio: AudioSystemStatus
  supported: boolean
  onSetBrightness: (percent: number) => void
  onSetVolume: (percent: number) => void
  onToggleMute: (muted: boolean) => void
  onSelectSink: (sinkId: string) => void
}) {
  const activeSink = audio.sinks.find((s) => s.isDefault)?.id ?? audio.sinks[0]?.id ?? ''

  return (
    <Group id="kiosk-display-audio" title="Display & audio" intro="Adjust screen brightness, system volume, and audio output.">
      <Row
        label={
          <span className="inline-flex items-center gap-2">
            <Sun className="h-4 w-4 text-accent-soft" aria-hidden="true" />
            Screen brightness
          </span>
        }
        help={
          brightness.available
            ? 'Kept at 5% or higher so the display can never be turned completely black by accident.'
            : 'No adjustable laptop backlight detected on this display.'
        }
      >
        {brightness.available ? (
          <RangeField
            label="Screen brightness"
            value={Math.max(5, brightness.percent)}
            min={5}
            max={100}
            step={5}
            format={(n) => `${n}%`}
            onCommit={onSetBrightness}
          />
        ) : (
          <span className="text-xs text-muted">Unavailable</span>
        )}
      </Row>

      <Row
        label={
          <span className="inline-flex items-center gap-2">
            {audio.muted ? <VolumeX className="h-4 w-4 text-warn" aria-hidden="true" /> : <Volume2 className="h-4 w-4 text-pearl" aria-hidden="true" />}
            System volume
          </span>
        }
        help={audio.available ? `Controlled via ${audio.backend ?? 'system audio'}.` : 'System audio controls require PipeWire or PulseAudio on Linux.'}
      >
        {audio.available ? (
          <div className="flex flex-wrap items-center gap-3">
            <RangeField
              label="System volume"
              value={audio.volumePercent}
              min={0}
              max={100}
              step={5}
              format={(n) => (audio.muted ? `${n}% (muted)` : `${n}%`)}
              onCommit={onSetVolume}
            />
            <button
              type="button"
              data-nav
              className={audio.muted ? BTN_PRIMARY_SM : BTN_GLASS_SM}
              onClick={() => onToggleMute(!audio.muted)}
              disabled={!supported}
              aria-pressed={audio.muted}
            >
              {audio.muted ? <Volume2 className="h-4 w-4" aria-hidden="true" /> : <VolumeX className="h-4 w-4" aria-hidden="true" />}
              {audio.muted ? 'Unmute' : 'Mute'}
            </button>
          </div>
        ) : (
          <span className="text-xs text-muted">Unavailable</span>
        )}
      </Row>

      {audio.sinks.length > 0 && (
        <Row labelId="kiosk-audio-sink-label" label="Audio output" help="Choose between built-in speakers, HDMI, or Bluetooth headphones.">
          <Select
            aria-labelledby="kiosk-audio-sink-label"
            value={activeSink}
            disabled={!supported}
            onChange={(e) => onSelectSink(e.target.value)}
          >
            {audio.sinks.map((sink) => (
              <option key={sink.id} value={sink.id}>
                {sink.name}
              </option>
            ))}
          </Select>
        </Row>
      )}
    </Group>
  )
}

// ───────────────────────────── Caregiver / Settings PIN Lock ─────────────────────────────

export function CaregiverPinLockCard({
  lock,
  profiles,
  draftMode,
  draftProfileId,
  draftPin,
  showDraftPin,
  busy,
  onModeChange,
  onProfileChange,
  onPinChange,
  onToggleShowPin,
  onSave,
  onRelock,
}: {
  lock: KioskLockView
  profiles: ProfileView[]
  draftMode: KioskLockMode
  draftProfileId: string
  draftPin: string
  showDraftPin: boolean
  busy: boolean
  onModeChange: (mode: KioskLockMode) => void
  onProfileChange: (id: string) => void
  onPinChange: (pin: string) => void
  onToggleShowPin: () => void
  onSave: () => void
  onRelock: () => void
}) {
  const pinProfiles = profiles.filter((p) => p.hasPin)
  const canSave =
    draftMode === 'off' ||
    (draftMode === 'profile' && !!draftProfileId) ||
    (draftMode === 'caregiver' && draftPin.length >= 4)

  return (
    <Group
      id="kiosk-pin-lock"
      title="Settings PIN lock"
      extra={
        lock.enabled ? (
          <span className={TAG_ACCENT}>
            <Lock className="h-3 w-3" aria-hidden="true" />
            {lock.mode === 'profile' ? `Profile PIN (${lock.profileName ?? 'profile'})` : 'Settings PIN active'}
          </span>
        ) : (
          <span className={TAG}>Off</span>
        )
      }
      intro="Lock Extensions and System settings behind an existing profile PIN or a dedicated Settings PIN — great for shared living-room TVs, guests, kids, or family members so nobody accidentally removes extensions or disconnects Wi-Fi."
    >
      <Row labelId="kiosk-lock-mode-label" label="Protection mode" help="Applies to the Extensions page and Settings → System on this device.">
        <Select
          aria-labelledby="kiosk-lock-mode-label"
          value={draftMode}
          onChange={(e) => onModeChange(e.target.value as KioskLockMode)}
        >
          <option value="off">Off (unlocked)</option>
          <option value="caregiver">Dedicated Settings PIN</option>
          <option value="profile" disabled={pinProfiles.length === 0}>
            {pinProfiles.length > 0 ? 'Existing profile PIN' : 'Existing profile PIN (no profile has a PIN yet)'}
          </option>
        </Select>
      </Row>

      {draftMode === 'profile' && (
        <Row labelId="kiosk-lock-profile-label" label="Profile PIN to require" help="Only profiles with a PIN set under Settings → General → Profiles appear here.">
          <Select
            aria-labelledby="kiosk-lock-profile-label"
            value={draftProfileId}
            onChange={(e) => onProfileChange(e.target.value)}
          >
            {pinProfiles.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </Select>
        </Row>
      )}

      {draftMode === 'caregiver' && (
        <Row label="Settings PIN" help="Choose a 4 to 8 digit PIN stored locally on this device.">
          <div className="relative flex w-48 items-center">
            <TextField
              type={showDraftPin ? 'text' : 'password'}
              inputMode="numeric"
              autoComplete="off"
              maxLength={8}
              value={draftPin}
              onChange={(e) => onPinChange(digitsOnly(e.target.value))}
              placeholder="4–8 digits"
              aria-label="New Settings PIN"
              className="w-full pr-9 font-mono"
            />
            <button
              type="button"
              onClick={onToggleShowPin}
              aria-label={showDraftPin ? 'Hide Settings PIN' : 'Show Settings PIN'}
              aria-pressed={showDraftPin}
              className="absolute right-1 flex h-6 w-6 cursor-pointer items-center justify-center rounded text-muted hover:text-pearl nimbus-focus"
            >
              {showDraftPin ? <EyeOff className="h-3.5 w-3.5" aria-hidden="true" /> : <Eye className="h-3.5 w-3.5" aria-hidden="true" />}
            </button>
          </div>
        </Row>
      )}

      <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
        <div className="flex flex-wrap items-center gap-2">
          <button type="button" data-nav className={BTN_PRIMARY_SM} disabled={busy || !canSave} onClick={onSave}>
            <Shield className="h-4 w-4" aria-hidden="true" />
            Save PIN lock
          </button>
          {lock.enabled && (
            <button type="button" data-nav className={BTN_GLASS_SM} disabled={busy} onClick={onRelock}>
              <Lock className="h-4 w-4" aria-hidden="true" />
              Lock now
            </button>
          )}
        </div>
        {lock.enabled && <span className="text-xs text-muted">Locks automatically next time Nimbus starts.</span>}
      </div>
    </Group>
  )
}

// ───────────────────────────── Nimbus OS RAUC A/B Updates ─────────────────────────────

function bootHealthBadge(health: string) {
  switch (health) {
    case 'good':
      return <span className={TAG_OK}>Healthy</span>
    case 'verifying':
      return <span className={TAG_ACCENT}>Verifying boot…</span>
    case 'unconfirmed':
      return <span className={TAG_WARN}>Unconfirmed</span>
    case 'bad':
      return <span className={TAG_DANGER}>Degraded</span>
    default:
      return <span className={TAG}>Unknown</span>
  }
}

export function OsUpdateCard({
  status,
  busy,
  supported,
  onRefresh,
  onTriggerUpdate,
  onRequestReboot,
}: {
  status: OsUpdateStatus | null
  busy: boolean
  supported: boolean
  onRefresh: () => void
  onTriggerUpdate: () => void
  onRequestReboot: () => void
}) {
  const available = Boolean(status?.available)
  const updating = Boolean(status?.updating)
  const rebootRequired = Boolean(status?.rebootRequired)

  const extraTag = !available ? (
    <span className={TAG}>Not on Nimbus OS</span>
  ) : updating ? (
    <span className={TAG_ACCENT}>Updating…</span>
  ) : rebootRequired ? (
    <span className={TAG_OK}>Update ready</span>
  ) : (
    bootHealthBadge(status?.bootHealth ?? 'unknown')
  )

  return (
    <Group
      id="kiosk-os-updates"
      title="Nimbus OS updates"
      extra={extraTag}
      intro="Signed A/B system image updates delivered via RAUC. New releases install into the inactive partition and activate on reboot with automatic rollback protection."
    >
      {!available ? (
        <Row
          label="A/B system status"
          help="RAUC A/B slot status and OS image updates appear here when running on Nimbus OS."
        >
          <span className="text-xs text-muted">Unavailable</span>
        </Row>
      ) : (
        <>
          <Row
            label={
              <span className="inline-flex items-center gap-2">
                <HardDrive className="h-4 w-4 text-mist" aria-hidden="true" />
                Active system slot
              </span>
            }
            help="The read-only root partition currently booted."
          >
            <div className="flex flex-wrap items-center gap-2 text-xs text-mist">
              <span className={TAG_ACCENT}>Slot {status?.activeSlot ?? '?'}</span>
              {status?.activeVersion && <span className="font-mono text-pearl">v{status.activeVersion}</span>}
              {bootHealthBadge(status?.bootHealth ?? 'unknown')}
            </div>
          </Row>

          <Row
            label="Inactive slot (staged update)"
            help={
              rebootRequired
                ? 'A newer signed Nimbus OS image is staged and ready to activate on the next restart.'
                : 'No pending update is staged in the inactive slot.'
            }
          >
            {status?.stagedVersion ? (
              <span className={TAG_OK}>v{status.stagedVersion} staged</span>
            ) : (
              <span className="text-xs text-muted">Up to date</span>
            )}
          </Row>

          {status?.detail && (
            <div className="px-4 py-3">
              <Notice kind={status.updateState === 'failed' ? 'error' : 'info'}>{status.detail}</Notice>
            </div>
          )}

          <div className="flex flex-wrap items-center justify-between gap-3 px-4 py-3">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="button"
                data-nav
                className={rebootRequired ? BTN_GLASS_SM : BTN_PRIMARY_SM}
                disabled={busy || updating || !supported}
                onClick={onTriggerUpdate}
              >
                {updating || busy ? <Spinner small /> : <Download className="h-4 w-4" aria-hidden="true" />}
                {updating ? 'Installing OS update…' : 'Check / Install OS Update'}
              </button>
              {rebootRequired && (
                <button
                  type="button"
                  data-nav
                  className={BTN_PRIMARY_SM}
                  disabled={busy || updating || !supported}
                  onClick={onRequestReboot}
                >
                  <RotateCcw className="h-4 w-4" aria-hidden="true" />
                  Reboot to Apply
                </button>
              )}
              <button
                type="button"
                data-nav
                className={BTN_GHOST_SM}
                disabled={busy}
                onClick={onRefresh}
              >
                <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                Refresh
              </button>
            </div>
          </div>
        </>
      )}
    </Group>
  )
}

// ───────────────────────────── Power Controls ─────────────────────────────

export function PowerControlsCard({
  pendingAction,
  busy,
  supported,
  onRequestAction,
  onConfirmAction,
  onCancelAction,
}: {
  pendingAction: PowerAction | null
  busy: boolean
  supported: boolean
  onRequestAction: (action: PowerAction) => void
  onConfirmAction: (action: PowerAction) => void
  onCancelAction: () => void
}) {
  const copy = pendingAction ? POWER_COPY[pendingAction] : null

  return (
    <Group id="kiosk-power" title="Power" intro="Put the laptop to sleep, restart it, or turn it off safely.">
      <div className="space-y-4 p-4">
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
          <button
            type="button"
            data-nav
            disabled={busy || !supported}
            onClick={() => onRequestAction('sleep')}
            className="flex h-16 cursor-pointer items-center justify-center gap-3 rounded-xl border border-white/15 bg-raised px-4 text-base font-semibold text-pearl transition-colors hover:border-white/30 hover:bg-active disabled:cursor-not-allowed disabled:opacity-50 nimbus-focus"
          >
            <Moon className="h-5 w-5 text-accent-soft" aria-hidden="true" />
            Sleep
          </button>
          <button
            type="button"
            data-nav
            disabled={busy || !supported}
            onClick={() => onRequestAction('restart')}
            className="flex h-16 cursor-pointer items-center justify-center gap-3 rounded-xl border border-white/15 bg-raised px-4 text-base font-semibold text-pearl transition-colors hover:border-white/30 hover:bg-active disabled:cursor-not-allowed disabled:opacity-50 nimbus-focus"
          >
            <RotateCcw className="h-5 w-5 text-warn" aria-hidden="true" />
            Restart
          </button>
          <button
            type="button"
            data-nav
            disabled={busy || !supported}
            onClick={() => onRequestAction('shutdown')}
            className="flex h-16 cursor-pointer items-center justify-center gap-3 rounded-xl border border-danger/40 bg-danger/10 px-4 text-base font-semibold text-danger transition-colors hover:bg-danger/20 disabled:cursor-not-allowed disabled:opacity-50 nimbus-focus"
          >
            <Power className="h-5 w-5" aria-hidden="true" />
            Shut Down
          </button>
        </div>

        {pendingAction && copy && (
          <div
            role="alertdialog"
            aria-labelledby="power-confirm-title"
            aria-describedby="power-confirm-body"
            className="flex flex-col gap-3 rounded-xl border border-warn/40 bg-panel p-4 sm:flex-row sm:items-center sm:justify-between"
          >
            <div>
              <h3 id="power-confirm-title" className="text-sm font-semibold text-pearl">
                {copy.confirmTitle}
              </h3>
              <p id="power-confirm-body" className="mt-0.5 text-xs text-muted">
                {copy.confirmBody}
              </p>
            </div>
            <div className="flex flex-none flex-wrap items-center gap-2">
              <button
                type="button"
                data-nav
                disabled={busy}
                className={pendingAction === 'shutdown' ? BTN_DANGER_SM : BTN_PRIMARY_SM}
                onClick={() => onConfirmAction(pendingAction)}
              >
                {busy ? <Spinner small /> : null}
                {copy.confirmAction}
              </button>
              <button type="button" data-nav disabled={busy} className={BTN_DANGER_GLASS_SM} onClick={onCancelAction}>
                Cancel
              </button>
            </div>
          </div>
        )}
      </div>
    </Group>
  )
}

// ───────────────────────────── Main Settings → System Tab ─────────────────────────────

export function SystemTab() {
  const kiosk = useKiosk()
  const { view: profilesView } = useProfiles()
  const toast = useToast()

  const [networks, setNetworks] = useState<WifiNetwork[]>([])
  const [wifiScanning, setWifiScanning] = useState(false)
  const [wifiBusySsid, setWifiBusySsid] = useState<string | null>(null)
  const [selectedSsid, setSelectedSsid] = useState<string | null>(null)
  const [wifiPassword, setWifiPassword] = useState('')
  const [showWifiPassword, setShowWifiPassword] = useState(false)

  const [btDevices, setBtDevices] = useState<BluetoothDevice[]>([])
  const [btScanning, setBtScanning] = useState(false)
  const [btBusyAddr, setBtBusyAddr] = useState<string | null>(null)

  const [brightness, setBrightness] = useState<BrightnessInfo>({ available: false, percent: 100, device: null })
  const [audio, setAudio] = useState<AudioSystemStatus>({ available: false, volumePercent: 100, muted: false, sinks: [], backend: null })

  const [pendingPower, setPendingPower] = useState<PowerAction | null>(null)
  const [powerBusy, setPowerBusy] = useState(false)
  const [osUpdate, setOsUpdate] = useState<OsUpdateStatus | null>(null)
  const [osUpdateBusy, setOsUpdateBusy] = useState(false)

  const lock = kiosk.lock ?? { enabled: false, mode: 'off' as const, profileId: null, profileName: null, unlocked: true }
  const profiles = profilesView?.profiles ?? []
  const firstPinProfile = profiles.find((p) => p.hasPin)?.id ?? ''

  const [draftLockMode, setDraftLockMode] = useState<KioskLockMode>(lock.mode)
  const [draftProfileId, setDraftProfileId] = useState<string>(lock.profileId ?? firstPinProfile)
  const [draftCaregiverPin, setDraftCaregiverPin] = useState('')
  const [showCaregiverPin, setShowCaregiverPin] = useState(false)
  const [lockBusy, setLockBusy] = useState(false)

  useEffect(() => {
    setDraftLockMode(lock.mode)
    setDraftProfileId(lock.profileId ?? firstPinProfile)
  }, [lock.mode, lock.profileId, firstPinProfile])

  useEffect(() => {
    if (!kiosk.status) return
    setBrightness(kiosk.status.brightness)
    setAudio(kiosk.status.audio)
  }, [kiosk.status])

  const locked = lock.enabled && !lock.unlocked

  const loadDevices = useCallback(async () => {
    if (!kiosk.systemControlsSupported) return
    const [bt, br, au, os] = await Promise.all([
      api.kioskBluetoothList(false).catch(() => []),
      api.kioskBrightnessGet().catch(() => ({ available: false, percent: 100, device: null })),
      api.kioskAudioGet().catch(() => ({ available: false, volumePercent: 100, muted: false, sinks: [], backend: null })),
      api.kioskOsUpdateStatus().catch(() => null),
    ])
    setBtDevices(bt)
    setBrightness(br)
    setAudio(au)
    setOsUpdate(os)
  }, [kiosk.systemControlsSupported])

  useEffect(() => {
    if (!locked) void loadDevices()
  }, [locked, loadDevices])

  const refreshOsUpdate = useCallback(async () => {
    if (!kiosk.systemControlsSupported) return
    try {
      setOsUpdate(await api.kioskOsUpdateStatus())
    } catch {
      /* ignore transient read error */
    }
  }, [kiosk.systemControlsSupported])

  useEffect(() => {
    if (locked || !osUpdate?.updating) return
    const id = window.setInterval(() => {
      void refreshOsUpdate()
    }, 3000)
    return () => window.clearInterval(id)
  }, [locked, osUpdate?.updating, refreshOsUpdate])

  if (locked) {
    return <PinLockGate area="System settings" />
  }

  const scanWifi = async () => {
    setWifiScanning(true)
    try {
      const list = await api.kioskWifiScan()
      setNetworks(list)
      kiosk.refreshStatus()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Wi-Fi scan failed')
    } finally {
      setWifiScanning(false)
    }
  }

  const connectWifi = async (ssid: string, password: string | null) => {
    setWifiBusySsid(ssid)
    try {
      await api.kioskWifiConnect(ssid, password)
      toast('ok', `Connected to ${ssid}`)
      setSelectedSsid(null)
      setWifiPassword('')
      kiosk.refreshStatus()
      const list = await api.kioskWifiScan().catch(() => null)
      if (list) setNetworks(list)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : `Could not connect to ${ssid}`)
    } finally {
      setWifiBusySsid(null)
    }
  }

  const forgetWifi = async (ssid: string) => {
    setWifiBusySsid(ssid)
    try {
      await api.kioskWifiForget(ssid)
      toast('ok', `Forgot ${ssid}`)
      kiosk.refreshStatus()
      const list = await api.kioskWifiScan().catch(() => null)
      if (list) setNetworks(list)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : `Could not forget ${ssid}`)
    } finally {
      setWifiBusySsid(null)
    }
  }

  const scanBluetooth = async () => {
    setBtScanning(true)
    try {
      const list = await api.kioskBluetoothList(true)
      setBtDevices(list)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Bluetooth scan failed')
    } finally {
      setBtScanning(false)
    }
  }

  const runBluetooth = async (address: string, action: () => Promise<void>, okText: string) => {
    setBtBusyAddr(address)
    try {
      await action()
      toast('ok', okText)
      const list = await api.kioskBluetoothList(false).catch(() => null)
      if (list) setBtDevices(list)
      kiosk.refreshStatus()
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Bluetooth action failed')
    } finally {
      setBtBusyAddr(null)
    }
  }

  const changeBrightness = async (percent: number) => {
    try {
      setBrightness(await api.kioskBrightnessSet(percent))
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not change brightness')
    }
  }

  const changeVolume = async (percent: number) => {
    try {
      setAudio(await api.kioskAudioSetVolume(percent))
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not change volume')
    }
  }

  const toggleMute = async (muted: boolean) => {
    try {
      setAudio(await api.kioskAudioSetMute(muted))
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not change mute')
    }
  }

  const selectSink = async (sinkId: string) => {
    try {
      setAudio(await api.kioskAudioSetSink(sinkId))
      toast('ok', 'Audio output changed')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not switch audio output')
    }
  }

  const saveLock = async () => {
    setLockBusy(true)
    try {
      await kiosk.configureLock({
        mode: draftLockMode,
        profileId: draftLockMode === 'profile' ? draftProfileId : null,
        newPin: draftLockMode === 'caregiver' ? draftCaregiverPin : null,
      })
      setDraftCaregiverPin('')
      toast('ok', draftLockMode === 'off' ? 'Settings PIN lock disabled' : 'Settings PIN lock saved')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not update PIN lock')
    } finally {
      setLockBusy(false)
    }
  }

  const doRelock = async () => {
    setLockBusy(true)
    try {
      await kiosk.relock()
      toast('info', 'Extensions and System settings locked')
    } finally {
      setLockBusy(false)
    }
  }

  const triggerOsUpdate = async () => {
    setOsUpdateBusy(true)
    try {
      const next = await api.kioskOsUpdateTrigger()
      setOsUpdate(next)
      toast('info', 'Checking for Nimbus OS updates…')
    } catch (e) {
      toast('error', isAppError(e) ? e.message : 'Could not start OS update')
    } finally {
      setOsUpdateBusy(false)
    }
  }

  const confirmPower = async (action: PowerAction) => {
    setPowerBusy(true)
    try {
      await api.kioskPowerAction(action)
      setPendingPower(null)
    } catch (e) {
      toast('error', isAppError(e) ? e.message : `Could not ${action}`)
    } finally {
      setPowerBusy(false)
    }
  }

  return (
    <div className="space-y-4">
      {!kiosk.systemControlsSupported && (
        <Notice kind="info" title="Appliance mode preview">
          Live Wi-Fi, Bluetooth, brightness, audio, and power controls run on Linux (Nimbus OS). Settings PIN lock works on every platform.
        </Notice>
      )}

      <WifiManagerCard
        network={kiosk.status?.network ?? null}
        networks={networks}
        scanning={wifiScanning}
        busySsid={wifiBusySsid}
        selectedSsid={selectedSsid}
        password={wifiPassword}
        showPassword={showWifiPassword}
        supported={kiosk.systemControlsSupported}
        onScan={() => void scanWifi()}
        onSelectSsid={(ssid) => {
          setSelectedSsid(ssid)
          setWifiPassword('')
          setShowWifiPassword(false)
        }}
        onPasswordChange={setWifiPassword}
        onToggleShowPassword={() => setShowWifiPassword((v) => !v)}
        onConnect={(ssid, pw) => void connectWifi(ssid, pw)}
        onForget={(ssid) => void forgetWifi(ssid)}
      />

      <BluetoothManagerCard
        devices={btDevices}
        scanning={btScanning}
        busyAddress={btBusyAddr}
        supported={kiosk.systemControlsSupported}
        onScan={() => void scanBluetooth()}
        onConnect={(addr) => void runBluetooth(addr, () => api.kioskBluetoothConnect(addr), 'Bluetooth device connected')}
        onDisconnect={(addr) => void runBluetooth(addr, () => api.kioskBluetoothDisconnect(addr), 'Bluetooth device disconnected')}
        onRemove={(addr) => void runBluetooth(addr, () => api.kioskBluetoothRemove(addr), 'Bluetooth device removed')}
      />

      <DisplayAudioCard
        brightness={brightness}
        audio={audio}
        supported={kiosk.systemControlsSupported}
        onSetBrightness={(p) => void changeBrightness(p)}
        onSetVolume={(p) => void changeVolume(p)}
        onToggleMute={(m) => void toggleMute(m)}
        onSelectSink={(id) => void selectSink(id)}
      />

      <CaregiverPinLockCard
        lock={lock}
        profiles={profiles}
        draftMode={draftLockMode}
        draftProfileId={draftProfileId}
        draftPin={draftCaregiverPin}
        showDraftPin={showCaregiverPin}
        busy={lockBusy}
        onModeChange={setDraftLockMode}
        onProfileChange={setDraftProfileId}
        onPinChange={setDraftCaregiverPin}
        onToggleShowPin={() => setShowCaregiverPin((v) => !v)}
        onSave={() => void saveLock()}
        onRelock={() => void doRelock()}
      />

      {(kiosk.fromEnv || osUpdate?.available) && (
        <OsUpdateCard
          status={osUpdate}
          busy={osUpdateBusy}
          supported={kiosk.systemControlsSupported}
          onRefresh={() => void refreshOsUpdate()}
          onTriggerUpdate={() => void triggerOsUpdate()}
          onRequestReboot={() => setPendingPower('restart')}
        />
      )}

      <PowerControlsCard
        pendingAction={pendingPower}
        busy={powerBusy}
        supported={kiosk.systemControlsSupported}
        onRequestAction={setPendingPower}
        onConfirmAction={(a) => void confirmPower(a)}
        onCancelAction={() => setPendingPower(null)}
      />
    </div>
  )
}

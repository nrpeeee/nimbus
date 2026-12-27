import { describe, expect, it, vi } from 'vitest'
import { renderToStaticMarkup } from 'react-dom/server'
import {
  KioskStatusBadgeView,
  batteryToneClass,
  formatBatteryLabel,
  formatNetworkLabel,
} from '../../components/KioskStatusBadge'
import { PinLockGateView } from '../../components/PinLockGate'
import {
  BluetoothManagerCard,
  CaregiverPinLockCard,
  DisplayAudioCard,
  OsUpdateCard,
  POWER_COPY,
  PowerControlsCard,
  WifiManagerCard,
} from './SystemTab'
import { shouldPollKioskStatus } from '../../app/kiosk'
import windowControlsCode from '../../components/WindowControls.tsx?raw'
import addonsPageCode from '../providers/AddonsPage.tsx?raw'
import aboutTabCode from './AboutTab.tsx?raw'
import networkTabCode from './NetworkTab.tsx?raw'
import allowedHostsCode from './AllowedHosts.tsx?raw'
import type {
  AudioSystemStatus,
  BluetoothDevice,
  BrightnessInfo,
  KioskLockView,
  KioskSystemStatus,
  OsUpdateStatus,
  ProfileView,
  WifiNetwork,
} from '../../services/types'

const noop = vi.fn()

describe('KioskStatusBadgeView', () => {
  it('renders Wi-Fi signal and laptop battery percentage + charging indicator', () => {
    const status: KioskSystemStatus = {
      network: { connected: true, kind: 'wifi', ssid: 'Home WiFi', signal: 84, device: 'wlp2s0' },
      battery: { percent: 72, charging: true, status: 'Charging', name: 'BAT0' },
      brightness: { available: true, percent: 80, device: 'intel_backlight' },
      audio: { available: true, volumePercent: 60, muted: false, sinks: [], backend: 'wpctl' },
    }
    const html = renderToStaticMarkup(<KioskStatusBadgeView status={status} onOpenSystem={noop} />)
    expect(html).toContain('84%')
    expect(html).toContain('72%')
    expect(html).toContain('Home WiFi · 84%')
    expect(html).toContain('Battery 72%, charging')
    expect(html).toContain('Open System settings')
  })

  it('omits battery cleanly when no battery is present (desktop / VM fallback)', () => {
    const status: KioskSystemStatus = {
      network: { connected: true, kind: 'ethernet', ssid: null, signal: null, device: 'eth0' },
      battery: null,
      brightness: { available: false, percent: 100, device: null },
      audio: { available: false, volumePercent: 100, muted: false, sinks: [], backend: null },
    }
    const html = renderToStaticMarkup(<KioskStatusBadgeView status={status} onOpenSystem={noop} />)
    expect(html).toContain('Wired')
    expect(html).not.toContain('Battery')
  })

  it('renders Offline state and formats labels accurately', () => {
    const html = renderToStaticMarkup(<KioskStatusBadgeView status={null} onOpenSystem={noop} />)
    expect(html).toContain('Offline')
    expect(formatNetworkLabel(null)).toBe('Offline')
    expect(formatBatteryLabel({ percent: 12, charging: false, status: 'Discharging', name: 'BAT0' })).toBe('Battery 12%')
    expect(batteryToneClass({ percent: 12, charging: false, status: 'Discharging', name: 'BAT0' })).toBe('text-danger')
    expect(batteryToneClass({ percent: 12, charging: true, status: 'Charging', name: 'BAT0' })).toBe('text-ok')
  })
})

describe('WifiManagerCard', () => {
  const networks: WifiNetwork[] = [
    { ssid: 'LivingRoom', signal: 92, security: 'WPA2', inUse: true, saved: true },
    { ssid: 'GuestNet', signal: 64, security: 'WPA2 WPA3', inUse: false, saved: false },
  ]

  it('renders nearby SSIDs, password field with show/hide toggle, and forget button', () => {
    const hiddenHtml = renderToStaticMarkup(
      <WifiManagerCard
        network={{ connected: true, kind: 'wifi', ssid: 'LivingRoom', signal: 92, device: 'wlan0' }}
        networks={networks}
        scanning={false}
        busySsid={null}
        selectedSsid="GuestNet"
        password="secret"
        showPassword={false}
        supported={true}
        onScan={noop}
        onSelectSsid={noop}
        onPasswordChange={noop}
        onToggleShowPassword={noop}
        onConnect={noop}
        onForget={noop}
      />,
    )
    expect(hiddenHtml).toContain('LivingRoom')
    expect(hiddenHtml).toContain('Connected')
    expect(hiddenHtml).toContain('Forget LivingRoom')
    expect(hiddenHtml).toContain('type="password"')
    expect(hiddenHtml).toContain('aria-label="Show password"')

    const shownHtml = renderToStaticMarkup(
      <WifiManagerCard
        network={{ connected: true, kind: 'wifi', ssid: 'LivingRoom', signal: 92, device: 'wlan0' }}
        networks={networks}
        scanning={false}
        busySsid={null}
        selectedSsid="GuestNet"
        password="secret"
        showPassword={true}
        supported={true}
        onScan={noop}
        onSelectSsid={noop}
        onPasswordChange={noop}
        onToggleShowPassword={noop}
        onConnect={noop}
        onForget={noop}
      />,
    )
    expect(shownHtml).toContain('type="text"')
    expect(shownHtml).toContain('aria-label="Hide password"')
  })
})

describe('BluetoothManagerCard', () => {
  it('renders connected, paired, and unpaired Bluetooth devices with right actions', () => {
    const devices: BluetoothDevice[] = [
      { address: 'AA:BB:CC:DD:EE:01', name: 'Sony Headphones', paired: true, connected: true, trusted: true, icon: 'audio-headphones' },
      { address: 'AA:BB:CC:DD:EE:02', name: 'TV Remote', paired: true, connected: false, trusted: true, icon: 'input-gaming' },
      { address: 'AA:BB:CC:DD:EE:03', name: 'New Speaker', paired: false, connected: false, trusted: false, icon: null },
    ]
    const html = renderToStaticMarkup(
      <BluetoothManagerCard
        devices={devices}
        scanning={false}
        busyAddress={null}
        supported={true}
        onScan={noop}
        onConnect={noop}
        onDisconnect={noop}
        onRemove={noop}
      />,
    )
    expect(html).toContain('Sony Headphones')
    expect(html).toContain('Disconnect')
    expect(html).toContain('TV Remote')
    expect(html).toContain('Paired')
    expect(html).toContain('New Speaker')
    expect(html).toContain('Pair &amp; connect')
    expect(html).toContain('Remove Sony Headphones')
  })
})

describe('DisplayAudioCard', () => {
  it('renders brightness slider, volume slider, mute toggle, and audio sink dropdown', () => {
    const brightness: BrightnessInfo = { available: true, percent: 75, device: 'intel_backlight' }
    const audio: AudioSystemStatus = {
      available: true,
      volumePercent: 60,
      muted: false,
      backend: 'wpctl',
      sinks: [
        { id: '47', name: 'Built-in Speakers', isDefault: true },
        { id: '53', name: 'Bluetooth Headphones', isDefault: false },
      ],
    }
    const html = renderToStaticMarkup(
      <DisplayAudioCard
        brightness={brightness}
        audio={audio}
        supported={true}
        onSetBrightness={noop}
        onSetVolume={noop}
        onToggleMute={noop}
        onSelectSink={noop}
      />,
    )
    expect(html).toContain('aria-label="Screen brightness"')
    expect(html).toContain('75%')
    expect(html).toContain('aria-label="System volume"')
    expect(html).toContain('60%')
    expect(html).toContain('Mute')
    expect(html).not.toContain('<select')
    expect(html).toContain('role="combobox"')
    expect(html).toContain('aria-labelledby="kiosk-audio-sink-label"')
    expect(html).toContain('Built-in Speakers')

    const btHtml = renderToStaticMarkup(
      <DisplayAudioCard
        brightness={brightness}
        audio={{
          ...audio,
          sinks: [
            { id: '47', name: 'Built-in Speakers', isDefault: false },
            { id: '53', name: 'Bluetooth Headphones', isDefault: true },
          ],
        }}
        supported={true}
        onSetBrightness={noop}
        onSetVolume={noop}
        onToggleMute={noop}
        onSelectSink={noop}
      />,
    )
    expect(btHtml).toContain('Bluetooth Headphones')
  })

  it('shows clean Unavailable fallback when backlight is absent', () => {
    const html = renderToStaticMarkup(
      <DisplayAudioCard
        brightness={{ available: false, percent: 100, device: null }}
        audio={{ available: false, volumePercent: 100, muted: true, sinks: [], backend: null }}
        supported={true}
        onSetBrightness={noop}
        onSetVolume={noop}
        onToggleMute={noop}
        onSelectSink={noop}
      />,
    )
    expect(html).toContain('No adjustable laptop backlight detected')
    expect(html).toContain('Unavailable')
  })
})

describe('CaregiverPinLockCard and PinLockGateView', () => {
  const profiles: ProfileView[] = [
    { id: 'default', name: 'Caregiver', color: '#F59E0B', hasPin: true, isDefault: true },
    { id: 'guest', name: 'Grandma', color: '#34D399', hasPin: false, isDefault: false },
  ]

  it('renders caregiver and profile PIN lock options plus Lock now action', () => {
    const lock: KioskLockView = { enabled: true, mode: 'caregiver', profileId: null, profileName: null, unlocked: true }
    const html = renderToStaticMarkup(
      <CaregiverPinLockCard
        lock={lock}
        profiles={profiles}
        draftMode="profile"
        draftProfileId="default"
        draftPin=""
        showDraftPin={false}
        busy={false}
        onModeChange={noop}
        onProfileChange={noop}
        onPinChange={noop}
        onToggleShowPin={noop}
        onSave={noop}
        onRelock={noop}
      />,
    )
    expect(html).toContain('Settings PIN active')
    expect(html).toContain('Caregiver')
    expect(html).not.toContain('>Grandma<')
    expect(html).toContain('Lock now')
  })

  it('renders PinLockGateView with accessible alert and unlock controls', () => {
    const lock: KioskLockView = { enabled: true, mode: 'profile', profileId: 'default', profileName: 'Caregiver', unlocked: false }
    const html = renderToStaticMarkup(
      <PinLockGateView
        area="Extensions"
        lock={lock}
        pin="1234"
        showPin={false}
        busy={false}
        error="That PIN isn't right"
        onPinChange={noop}
        onToggleShowPin={noop}
        onSubmit={noop}
      />,
    )
    expect(html).toContain('Extensions locked')
    expect(html).toContain('Enter the PIN for Caregiver')
    expect(html).toContain('role="alert"')
    expect(html).toContain('Unlock Extensions')
  })
})

describe('PowerControlsCard', () => {
  it('renders large Sleep, Restart, and Shut Down buttons and confirmation prompt', () => {
    const idleHtml = renderToStaticMarkup(
      <PowerControlsCard
        pendingAction={null}
        busy={false}
        supported={true}
        onRequestAction={noop}
        onConfirmAction={noop}
        onCancelAction={noop}
      />,
    )
    expect(idleHtml).toContain('Sleep')
    expect(idleHtml).toContain('Restart')
    expect(idleHtml).toContain('Shut Down')
    expect(idleHtml).not.toContain('role="alertdialog"')

    const confirmHtml = renderToStaticMarkup(
      <PowerControlsCard
        pendingAction="shutdown"
        busy={false}
        supported={true}
        onRequestAction={noop}
        onConfirmAction={noop}
        onCancelAction={noop}
      />,
    )
    expect(confirmHtml).toContain('role="alertdialog"')
    expect(confirmHtml).toContain(POWER_COPY.shutdown.confirmTitle)
    expect(confirmHtml).toContain(POWER_COPY.shutdown.confirmAction)
    expect(confirmHtml).toContain('Cancel')
  })
})

describe('Kiosk guards in shell and extensions', () => {
  it('hides WindowControls and WindowFrame whenever kiosk mode is enabled', () => {
    expect(windowControlsCode).toContain('useKiosk()')
    expect(windowControlsCode).toContain('if (!customFrame || kiosk.enabled) return null')
  })

  it('protects Extensions, Devices & sync and allowed hosts behind PinLockGate when locked', () => {
    expect(addonsPageCode).toContain('<PinLockGate area="Extensions" />')
    expect(addonsPageCode).toContain('kiosk.lock?.enabled && !kiosk.lock.unlocked')
    expect(networkTabCode).toContain('<PinLockGate area="Devices & sync" />')
    expect(allowedHostsCode).toContain('<PinLockGate area="Allowed local hosts" />')
  })

  it('hides Tauri desktop updater and .deb/.rpm hints in AboutTab when in Nimbus OS kiosk mode', () => {
    expect(aboutTabCode).toContain("kiosk.fromEnv || install.data?.kind === 'nimbusOs'")
    expect(aboutTabCode).toContain('Nimbus OS updates')
  })
})

describe('OsUpdateCard', () => {
  it('renders active slot, version, boot health, staged update, and Reboot to Apply button', () => {
    const status: OsUpdateStatus = {
      available: true,
      activeSlot: 'A',
      activeVersion: '0.5.0',
      stagedVersion: '0.5.1',
      bootHealth: 'good',
      rebootRequired: true,
      updating: false,
      updateState: 'staged',
      detail: null,
    }
    const html = renderToStaticMarkup(
      <OsUpdateCard
        status={status}
        busy={false}
        supported={true}
        onRefresh={noop}
        onTriggerUpdate={noop}
        onRequestReboot={noop}
      />,
    )
    expect(html).toContain('Slot A')
    expect(html).toContain('v0.5.0')
    expect(html).toContain('v0.5.1 staged')
    expect(html).toContain('Healthy')
    expect(html).toContain('Check / Install OS Update')
    expect(html).toContain('Reboot to Apply')
  })

  it('renders clean fallback when not on Nimbus OS', () => {
    const html = renderToStaticMarkup(
      <OsUpdateCard
        status={{
          available: false,
          activeSlot: null,
          activeVersion: null,
          stagedVersion: null,
          bootHealth: 'unknown',
          rebootRequired: false,
          updating: false,
          updateState: 'idle',
          detail: null,
        }}
        busy={false}
        supported={false}
        onRefresh={noop}
        onTriggerUpdate={noop}
        onRequestReboot={noop}
      />,
    )
    expect(html).toContain('Not on Nimbus OS')
    expect(html).not.toContain('Reboot to Apply')
  })
})

describe('shouldPollKioskStatus', () => {
  it('disables polling when systemControlsSupported is false', () => {
    expect(
      shouldPollKioskStatus({
        enabled: true,
        systemControlsSupported: false,
        playbackState: 'idle',
        pathname: '/',
      }),
    ).toBe(false)
  })

  it('pauses polling during active playback when Settings is closed, but polls in Settings or when paused/idle', () => {
    expect(
      shouldPollKioskStatus({
        enabled: true,
        systemControlsSupported: true,
        playbackState: 'playing',
        pathname: '/player',
      }),
    ).toBe(false)
    expect(
      shouldPollKioskStatus({
        enabled: true,
        systemControlsSupported: true,
        playbackState: 'buffering',
        pathname: '/',
      }),
    ).toBe(false)
    expect(
      shouldPollKioskStatus({
        enabled: true,
        systemControlsSupported: true,
        playbackState: 'playing',
        pathname: '/settings',
      }),
    ).toBe(true)
    expect(
      shouldPollKioskStatus({
        enabled: true,
        systemControlsSupported: true,
        playbackState: 'paused',
        pathname: '/player',
      }),
    ).toBe(true)
  })
})

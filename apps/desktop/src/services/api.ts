// One typed entry point per Rust command. Inside Tauri these go over IPC; in a
// plain browser (dev only) they go to the dev bridge at /api.
import { invoke } from '@tauri-apps/api/core'
import type * as T from './types'

export const inTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

export function isAppError(e: unknown): e is T.AppError {
  return typeof e === 'object' && e !== null && 'code' in e && 'message' in e
}

function toAppError(e: unknown): T.AppError {
  if (isAppError(e)) return e
  if (typeof e === 'string') return { code: 'invalid', message: e }
  if (e instanceof Error) return { code: 'network', message: e.message }
  return { code: 'invalid', message: 'Something went wrong' }
}

async function call<R>(cmd: string, args: Record<string, unknown> = {}): Promise<R> {
  if (inTauri) {
    try {
      return await invoke<R>(cmd, args)
    } catch (e) {
      throw toAppError(e)
    }
  }
  let res: Response
  try {
    res = await fetch(`/api/${cmd}`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', 'X-Nimbus-Dev': '1' },
      body: JSON.stringify(args),
    })
  } catch (e) {
    throw toAppError(e)
  }
  const body = await res.json().catch(() => null)
  // Not JSON (a proxy's plain-text or HTML error page): say what the server did answer.
  if (!res.ok) throw body ? toAppError(body) : { code: 'network', message: `HTTP ${res.status}` }
  return body as R
}

/** Keys from the system media controls that the frontend has to act on (the shell handles play, pause and stop itself). */
export function onMediaKey(cb: (key: 'next') => void): () => void {
  if (!inTauri) return () => {}
  let un: (() => void) | undefined
  let canceled = false
  import('@tauri-apps/api/event')
    .then(({ listen }) => {
      // Unsubscribed before the event module arrived: don't register a listener only to drop it.
      if (canceled) return
      return listen<string>('nimbus://media-key', (e) => {
        if (e.payload === 'next') cb('next')
      }).then((u) => {
        if (canceled) u()
        else un = u
      })
    })
    .catch(() => {})
  return () => {
    canceled = true
    un?.()
  }
}

/** Subscribe to incoming `stremio://` deep-link URLs forwarded by the desktop shell. */
export function onDeepLink(cb: (url: string) => void): () => void {
  if (!inTauri) return () => {}
  let un: (() => void) | undefined
  let canceled = false
  import('@tauri-apps/api/event')
    .then(({ listen }) => {
      if (canceled) return
      return listen<string>('nimbus://deep-link', (e) => {
        if (typeof e.payload === 'string' && e.payload.trim()) cb(e.payload)
      }).then((u) => {
        if (canceled) u()
        else un = u
      })
    })
    .catch(() => {})
  return () => {
    canceled = true
    un?.()
  }
}

/** Subscribe to core events. Returns an unsubscribe function. */
export function onAppEvent(cb: (e: T.AppEvent) => void): () => void {
  if (inTauri) {
    let un: (() => void) | undefined
    let canceled = false
    import('@tauri-apps/api/event')
      .then(({ listen }) => {
        if (canceled) return
        return listen<T.AppEvent>('nimbus://event', (e) => cb(e.payload)).then((u) => {
          if (canceled) u()
          else un = u
        })
      })
      .catch(() => {})
    return () => {
      canceled = true
      un?.()
    }
  }
  if (typeof EventSource === 'undefined') return () => {}
  const es = new EventSource('/api/events')
  es.onmessage = (m) => {
    try {
      cb(JSON.parse(m.data))
    } catch {
      /* ignore malformed */
    }
  }
  return () => es.close()
}

let enginePromise: Promise<T.EngineStatus> | null = null

/** Engine status is fixed for the app's lifetime, so it's fetched once. */
function engine(): Promise<T.EngineStatus> {
  enginePromise ??= call<T.EngineStatus>('player_engine')
    .then((e) => {
      // Dev aid: preview the embedded-video overlay in a normal browser.
      let force = false
      try {
        force = import.meta.env.DEV && localStorage.getItem('nimbus.embedOverlay') === '1'
      } catch {
        /* storage unavailable */
      }
      return force ? { ...e, embedded: true } : e
    })
    .catch((e) => {
      enginePromise = null
      throw e
    })
  return enginePromise
}

export const api = {
  startupFailure: () => call<T.StartupFailure | null>('startup_failure'),
  startupOpenDataFolder: () => call<void>('startup_open_data_folder'),
  /** Resolves with where the database is now. */
  startupSetDatabaseAside: () => call<string>('startup_set_database_aside'),
  status: () => call<T.AppStatus>('app_status'),
  /** Drain any `stremio://` deep-link URLs captured on cold start and mark the webview ready for live events. */
  takePendingDeepLinks: () => (inTauri ? call<string[]>('deep_link_take_pending') : Promise.resolve([])),
  installInfo: () => call<T.InstallInfo>('install_info'),
  /** Null when Windows can't say (or off Windows). */
  displayHdr: () => call<T.DisplayHdr | null>('display_hdr'),
  engine,
  /** Toggle (or set) window fullscreen; resolves to the new state. */
  fullscreen: (fullscreen?: boolean) => call<boolean>('window_fullscreen', { fullscreen: fullscreen ?? null }),

  settings: () => call<T.Settings>('settings_get'),
  saveSettings: (settings: T.Settings) => call<T.Settings>('settings_set', { settings }),
  network: () => call<T.NetworkSettings>('network_get'),
  setApprovedHosts: (hosts: string[]) => call<T.NetworkSettings>('network_set_hosts', { hosts }),
  approveHost: (host: string) => call<T.NetworkSettings>('network_approve_host', { host }),
  /** Active local network adapters on this machine (desktop only, for torrent VPN pinning). */
  networkAdapters: () => call<T.NetworkAdapter[]>('network_adapters_list'),
  /** Current local per-device torrent adapter binding setting and env override state. */
  torrentBind: () => call<T.TorrentBindStatus>('torrent_bind_get'),
  /** Update local per-device torrent adapter binding and reset any running torrent engine. */
  setTorrentBind: (enabled: boolean, adapter: string | null) =>
    call<T.TorrentBindStatus>('torrent_bind_set', { enabled, adapter }),

  providers: () => call<T.ProviderInfo[]>('providers_list'),
  previewProvider: (url: string) => call<T.ProviderPreview>('provider_preview', { url }),
  installProvider: (url: string) => call<T.ProviderInfo>('provider_install', { url }),
  testJellyfin: (credentials: T.JellyfinCredentials) => call<T.ProviderPreview>('provider_test_jellyfin', { credentials }),
  addJellyfin: (credentials: T.JellyfinCredentials) => call<T.ProviderInfo>('provider_add_jellyfin', { credentials }),
  removeProvider: (id: string) => call<void>('provider_remove', { id }),
  setProviderEnabled: (id: string, enabled: boolean) => call<void>('provider_set_enabled', { id, enabled }),
  moveProvider: (id: string, up: boolean) => call<void>('provider_move', { id, up }),
  refreshProvider: (id: string) => call<T.ProviderInfo>('provider_refresh', { id }),

  home: () => call<T.HomeView>('home'),
  discoverCatalogs: () => call<T.DiscoverCatalog[]>('discover_catalogs'),
  catalogPage: (query: { providerId: string; catalogId: string; mediaType: T.MediaType; genre?: string | null; skip: number }) =>
    call<T.CatalogPage>('catalog_page', { query }),
  search: (query: string) => call<T.SearchGroup[]>('search', { query }),
  searchHistory: () => call<string[]>('search_history'),
  addSearch: (query: string) => call<string[]>('search_history_add', { query }),
  /** Forget one search, or all of them. */
  removeSearch: (query: string | null) => call<string[]>('search_history_remove', { query }),
  details: (mediaType: T.MediaType, id: string, providerHint?: string | null) =>
    call<T.DetailsView>('details', { mediaType, id, providerHint: providerHint ?? null }),
  streams: (target: T.PlayableRef) => call<T.StreamsView>('streams', { target }),

  /** `startMs` replaces the saved resume point (switching source mid-title). */
  play: (streamId: string, fromStart: boolean, startMs?: number) => call<T.PlayerView>('play', { streamId, fromStart, startMs: startMs ?? null }),
  /** Plays a pasted stream address or magnet link that no add-on supplied. */
  playDirect: (source: string) => call<T.PlayerView>('play_direct', { source }),
  /** First-class per-profile collections and 1..=5 star ratings (synced). */
  collectionsList: () => call<T.CollectionView[]>('collections_list'),
  collectionCreate: (name: string) => call<T.CollectionView>('collection_create', { name }),
  collectionDelete: (id: string) => call<boolean>('collection_delete', { id }),
  collectionToggleItem: (collectionId: string, mediaType: T.MediaType, id: string, summary?: T.MediaSummary | null) =>
    call<boolean>('collection_toggle_item', { collectionId, mediaType, id, summary: summary ?? null }),
  ratingsList: () => call<T.RatingView[]>('ratings_list'),
  ratingSet: (mediaType: T.MediaType, id: string, stars: number | null, summary?: T.MediaSummary | null) =>
    call<void>('rating_set', { mediaType, id, stars, summary: summary ?? null }),
  /** Zero-knowledge client-encrypted extension vault. */
  vaultStatus: () => call<T.VaultStatusView>('vault_status'),
  vaultGeneratePairingKey: () => call<string>('vault_generate_pairing_key'),
  vaultEnable: (passphrase: string) => call<T.VaultStatusView>('vault_enable', { passphrase }),
  vaultUnlock: (passphrase: string) => call<T.VaultStatusView>('vault_unlock', { passphrase }),
  vaultDisable: () => call<T.VaultStatusView>('vault_disable'),
  vaultSyncNow: () => call<T.VaultStatusView>('vault_sync_now'),
  /** `null` plays the episode after the current one. */
  playEpisode: (videoId: string | null) => call<T.EpisodeStart>('player_play_episode', { videoId }),
  prefetchNextEpisode: () => call<void>('player_prefetch_next'),
  playerState: () => call<T.PlayerView>('player_state'),
  /** Where the video that is playing now comes from, for casting. */
  castTarget: () => call<T.CastTarget>('player_cast_target'),
  pause: () => call<void>('player_pause'),
  resume: () => call<void>('player_resume'),
  seek: (positionMs: number) => call<void>('player_seek', { positionMs: Math.max(0, Math.round(positionMs)) }),
  seekBy: (deltaMs: number) => call<void>('player_seek_by', { deltaMs: Math.round(deltaMs) }),
  selectAudio: (trackId: number) => call<void>('player_audio', { trackId }),
  selectSubtitle: (trackId: number | null) => call<void>('player_subtitle', { trackId }),
  setSubtitleDelay: (delayMs: number) => call<void>('player_sub_delay', { delayMs }),
  /** Decoder, codec, resolution, bitrate and dropped frames; `null` when nothing is playing. */
  playerStats: () => call<T.PlaybackStats | null>('player_stats'),
  /** Load a subtitle file from disk (its bytes, base64) and select it. */
  addSubtitleFile: (fileName: string, data: string) => call<void>('player_subtitle_file', { fileName, data }),
  /** Browser dev bridge only (base64 over JSON). The app uses [addVobSubPacked]. */
  addVobSub: (idxName: string, idxData: string, subName: string, subData: string) =>
    call<void>('player_subtitle_vobsub', { idxName, idxData, subName, subData }),
  /** A VobSub pair as one raw binary body (see `packVobSub`): the pictures can be 32 MB, so no base64 and no JSON. */
  addVobSubPacked: async (packed: Uint8Array): Promise<void> => {
    try {
      await invoke<void>('player_subtitle_vobsub', packed)
    } catch (e) {
      throw toAppError(e)
    }
  },
  /** Shift the sound against the picture, in milliseconds (positive is later). */
  setAudioDelay: (delayMs: number) => call<void>('player_audio_delay', { delayMs }),
  /** The audio outputs this computer offers. */
  audioDevices: () => call<T.AudioDevice[]>('audio_devices'),
  /** Report the connected audio sink's capabilities for sink-aware ranking. */
  setAudioCapabilities: (capabilities: T.AudioChainCapabilities) => call<void>('set_audio_capabilities', { capabilities }),
  /** Codecs that have struggled on this device, which the source ranking avoids. */
  compat: () => call<T.CompatEntry[]>('compat_list'),
  /** Forget what was learned about a codec; resolves to what is left. */
  forgetCompat: (codec: string) => call<T.CompatEntry[]>('compat_forget', { codec }),
  /** The installed add-ons as backup text to keep. The links can contain private tokens. */
  addonsBackup: () => call<string>('addons_backup'),
  /** Read backup text back into add-on links; rejects with a message that says what is wrong with it. */
  parseAddonsBackup: (text: string) => call<T.BackupEntry[]>('addons_backup_parse', { text }),
  profiles: () => call<T.ProfilesView>('profiles_list'),
  selectProfile: (id: string, pin?: string | null) => call<T.ProfilesView>('profile_select', { id, pin: pin ?? null }),
  createProfile: (name: string, color: string | null, pin: string | null) => call<T.ProfileView>('profile_create', { name, color, pin }),
  updateProfile: (id: string, patch: { name?: string; color?: string }) =>
    call<T.ProfileView>('profile_update', { id, name: patch.name ?? null, color: patch.color ?? null }),
  /** Set, change or (newPin null) remove a PIN; changing or removing one needs the current PIN. */
  setProfilePin: (id: string, newPin: string | null, currentPin: string | null) =>
    call<T.ProfileView>('profile_set_pin', { id, newPin, currentPin }),
  deleteProfile: (id: string, pin?: string | null) => call<T.ProfilesView>('profile_delete', { id, pin: pin ?? null }),
  setAskAtLaunch: (ask: boolean) => call<T.ProfilesView>('profile_ask_at_launch', { ask }),
  videoChoices: () => call<T.VideoChoices>('video_choices'),
  setVolume: (volume: number) => call<void>('player_volume', { volume }),
  setMuted: (muted: boolean) => call<void>('player_mute', { muted }),
  stop: () => call<void>('player_stop'),

  library: () => call<T.LibraryView>('library'),
  setFavorite: (mediaType: T.MediaType, id: string, favorite: boolean) => call<boolean>('favorite_set', { mediaType, id, favorite }),
  hideFromContinue: (id: string) => call<void>('continue_hide', { id }),
  /** Mark a movie, or one episode (`videoId`), watched or unwatched. */
  setWatched: (mediaType: T.MediaType, id: string, videoId: string | null, watched: boolean) =>
    call<void>('watched_set', { mediaType, id, videoId, watched }),
  /** Correct where a movie, or one episode (`videoId`), was left. Needs something already saved for it. */
  setPosition: (mediaType: T.MediaType, id: string, videoId: string | null, positionMs: number) =>
    call<void>('progress_set_position', { mediaType, id, videoId, positionMs }),
  /** Take a title out of the history (all episodes when `videoId` is null). */
  removeFromHistory: (mediaType: T.MediaType, id: string, videoId: string | null) =>
    call<void>('history_remove', { mediaType, id, videoId }),

  crashReports: () => call<T.CrashReport[]>('diagnostics_crashes'),
  clearCrashReports: () => call<void>('diagnostics_clear'),
  /** Build, save and return a redacted report with system info, player stats, add-on health and logs. */
  diagnosticsReport: (description = '') => call<T.DiagnosticReport>('diagnostics_report', { description }),
  diagnosticsPreview: (description = '') => call<string>('diagnostics_preview', { description }),
  /** Open the newest saved report in the default viewer, or the folder it's in. Desktop app only. */
  openDiagnosticReport: (folder: boolean) => call<void>('diagnostics_open', { folder }),

  syncStatus: () => call<T.SyncStatus>('sync_status'),
  syncSetServer: (url: string) => call<T.SyncStatus>('sync_set_server', { url }),
  /** In the app, `browser` also opens the system browser. */
  syncSignIn: (method: 'browser' | 'device') => call<T.LoginView>('sync_sign_in', { method }),
  syncOpenLoginPage: () => call<void>('sync_open_login_page'),
  syncCancelSignIn: () => call<T.SyncStatus>('sync_cancel_sign_in'),
  syncNow: () => call<T.SyncStatus>('sync_now'),
  syncSignOut: () => call<T.SyncStatus>('sync_sign_out'),
  syncDevices: () => call<T.SyncDevice[]>('sync_devices'),
  syncRevokeDevice: (id: string) => call<void>('sync_revoke_device', { id }),
  syncDeleteCloudData: () => call<T.SyncStatus>('sync_delete_cloud_data'),

  // Kiosk / Appliance mode
  kioskConfig: () => call<T.KioskConfig>('kiosk_config'),
  kioskSystemStatus: () => call<T.KioskSystemStatus>('kiosk_system_status'),
  kioskWifiScan: () => call<T.WifiNetwork[]>('kiosk_wifi_scan'),
  kioskWifiConnect: (ssid: string, password: string | null) => call<void>('kiosk_wifi_connect', { ssid, password }),
  kioskWifiForget: (ssid: string) => call<void>('kiosk_wifi_forget', { ssid }),
  kioskBluetoothList: (scan: boolean) => call<T.BluetoothDevice[]>('kiosk_bluetooth_list', { scan }),
  kioskBluetoothConnect: (address: string) => call<void>('kiosk_bluetooth_connect', { address }),
  kioskBluetoothDisconnect: (address: string) => call<void>('kiosk_bluetooth_disconnect', { address }),
  kioskBluetoothRemove: (address: string) => call<void>('kiosk_bluetooth_remove', { address }),
  kioskBrightnessGet: () => call<T.BrightnessInfo>('kiosk_brightness_get'),
  kioskBrightnessSet: (percent: number) => call<T.BrightnessInfo>('kiosk_brightness_set', { percent }),
  kioskAudioGet: () => call<T.AudioSystemStatus>('kiosk_audio_get'),
  kioskAudioSetVolume: (percent: number) => call<T.AudioSystemStatus>('kiosk_audio_set_volume', { percent }),
  kioskAudioSetMute: (muted: boolean) => call<T.AudioSystemStatus>('kiosk_audio_set_mute', { muted }),
  kioskAudioSetSink: (sinkId: string) => call<T.AudioSystemStatus>('kiosk_audio_set_sink', { sinkId }),
  kioskPowerAction: (action: T.PowerAction) => call<void>('kiosk_power_action', { action }),
  kioskOsUpdateStatus: () => call<T.OsUpdateStatus>('kiosk_os_update_status'),
  kioskOsUpdateTrigger: () => call<T.OsUpdateStatus>('kiosk_os_update_trigger'),
  kioskLockStatus: () => call<T.KioskLockView>('kiosk_lock_status'),
  kioskLockVerify: (pin: string) => call<T.KioskLockView>('kiosk_lock_verify', { pin }),
  kioskLockRelock: () => call<T.KioskLockView>('kiosk_lock_relock'),
  kioskLockConfigure: (params: {
    mode: T.KioskLockMode
    profileId?: string | null
    newPin?: string | null
    currentPin?: string | null
  }) =>
    call<T.KioskLockView>('kiosk_lock_configure', {
      mode: params.mode,
      profileId: params.profileId ?? null,
      newPin: params.newPin ?? null,
      currentPin: params.currentPin ?? null,
    }),

  // Nimbus Connect (zero-trust handoff & companion remote)
  connectStatus: () => call<T.ConnectStatusView>('connect_status'),
  connectSetEnabled: (enabled: boolean) => call<T.ConnectStatusView>('connect_set_enabled', { enabled }),
  connectDevices: () => call<T.ConnectTarget[]>('connect_devices'),
  connectPairStart: () => call<T.PairingSessionView>('connect_pair_start'),
  connectPairConfirm: (deviceId: string, code: string) => call<T.PairedDeviceView>('connect_pair_confirm', { deviceId, code }),
  connectUnpair: (deviceId: string) => call<void>('connect_unpair', { deviceId }),
  connectHandoff: (deviceId: string, request: T.HandoffRequest) => call<T.RemotePlaybackStatus>('connect_handoff', { deviceId, request }),
  connectSendAction: (deviceId: string, action: Record<string, unknown>) =>
    call<T.RemotePlaybackStatus>('connect_send_action', { deviceId, action }),
  connectAcceptPendingHandoff: (pin: string) => call<T.RemotePlaybackStatus>('connect_accept_pending_handoff', { pin }),
  connectDismissPendingHandoff: () => call<void>('connect_dismiss_pending_handoff'),
  connectClearRemote: () => call<void>('connect_clear_remote'),
}

// Mirrors the Rust view types (crates/application/src/views.rs and friends).

export type MediaType = 'movie' | 'series' | 'episode' | 'channel' | 'tv'
export type Resolution = '480p' | '720p' | '1080p' | '2160p'

export type PosterShape = 'poster' | 'landscape' | 'square'

export interface ProgramSlot {
  title: string
  startUtc?: string | null
  endUtc?: string | null
}

export interface MediaSummary {
  id: string
  mediaType: MediaType
  name: string
  poster?: string | null
  posterShape: PosterShape
  releaseInfo?: string | null
  rating?: number | null
  genres: string[]
  description?: string | null
  providerId: string
  alternateIds?: string[]
  epgNow?: ProgramSlot | null
  epgNext?: ProgramSlot | null
}

export interface Video {
  id: string
  title: string
  season?: number | null
  episode?: number | null
  released?: string | null
  thumbnail?: string | null
  overview?: string | null
}

export interface MediaDetails extends MediaSummary {
  background?: string | null
  logo?: string | null
  runtime?: string | null
  cast: string[]
  directors: string[]
  videos: Video[]
}

export interface PlaybackProgress {
  key: { mediaId: string; videoId: string }
  positionMs: number
  durationMs: number
  completed: boolean
  updatedAt: string
  revision: number
}

export interface WatchEntry {
  summary: MediaSummary
  progress: PlaybackProgress
  videoTitle?: string | null
}

export interface CatalogDef {
  id: string
  mediaType: MediaType
  name: string
  supportsSearch: boolean
  searchOnly: boolean
  supportsSkip: boolean
  genres: string[]
  genreRequired: boolean
}

export type ResourceName = 'catalog' | 'meta' | 'stream' | 'subtitles'

export interface ProviderManifest {
  id: string
  version: string
  name: string
  description?: string | null
  logo?: string | null
  protocol: 'stremio' | 'nimbusV1' | 'jellyfin'
  types: MediaType[]
  resources: { resource: ResourceName; types: MediaType[]; idPrefixes?: string[] | null }[]
  catalogs: CatalogDef[]
  expiringUrls: boolean
  requiresAuth: boolean
}

export interface ProviderHealth {
  requests: number
  failures: number
  averageMs?: number | null
  slowestMs?: number | null
  lastMs?: number | null
  lastError?: string | null
  lastAt?: string | null
}

/** One add-on in a backup. */
export interface BackupEntry {
  url: string
  enabled: boolean
}

/** How an add-on is reached: personal server, on this network, over HTTPS, or over plain HTTP. */
export type ProviderTrust = 'personal' | 'local' | 'encrypted' | 'unencrypted'

export interface JellyfinCredentials {
  serverUrl: string
  apiKey?: string | null
  username?: string | null
  password?: string | null
  /** The user was told that the address isn't encrypted, and wants to sign in anyway. */
  allowUnencrypted?: boolean
}

export interface ProviderInfo {
  manifest: ProviderManifest
  manifestUrl: string
  trust: ProviderTrust
  enabled: boolean
  /** How its recent requests went. */
  health: ProviderHealth
  /** Why it couldn't be loaded, if it couldn't. For `localNeedsApproval`, `host` is the address to allow. */
  problem?: AppError | null
}

/** What the player is doing right now. Every field is optional: players report different things. */
export interface PlaybackStats {
  engine?: string | null
  videoOutput?: string | null
  hwdec?: string | null
  videoCodec?: string | null
  width?: number | null
  height?: number | null
  fps?: number | null
  displayFps?: number | null
  /** Bits per second. */
  videoBitrate?: number | null
  audioCodec?: string | null
  audioBitrate?: number | null
  /** Channel layout in the file, e.g. `5.1(side)`, and what reaches the sound device. */
  audioChannels?: string | null
  audioOutChannels?: string | null
  gamma?: string | null
  container?: string | null
  droppedFrames?: number | null
  decoderDroppedFrames?: number | null
}

export interface DiagnosticReport {
  /** Where the file was saved. */
  path: string
  text: string
}

export interface ProviderPreview {
  manifest: ProviderManifest
  manifestUrl: string
  trust: ProviderTrust
  alreadyInstalled: boolean
}

export interface CatalogRow {
  providerId: string
  providerName: string
  catalogId: string
  mediaType: MediaType
  title: string
  items: MediaSummary[]
  error?: string | null
  stale: boolean
  /** Stable identity of the row: what the saved Home layout lists. */
  key: string
  /** Hidden from Home; listed so that it can be shown again. */
  hidden: boolean
}

export interface HomeView {
  continueWatching: WatchEntry[]
  rows: CatalogRow[]
}

export interface DiscoverCatalog {
  providerId: string
  providerName: string
  catalog: CatalogDef
}

export interface CatalogPage {
  items: MediaSummary[]
  hasMore: boolean
}

export interface ResumeHint {
  videoId?: string | null
  label: string
  positionMs: number
  durationMs: number
}

export interface DetailsView {
  details: MediaDetails
  favorite: boolean
  progress: PlaybackProgress[]
  resume?: ResumeHint | null
  offline: boolean
}

export type StreamSource =
  | { kind: 'url'; url: string }
  | { kind: 'torrent'; infoHash: string; fileIdx?: number | null }
  | { kind: 'youTube'; id: string }
  | { kind: 'external'; url: string }

export interface SubtitleDescriptor {
  id: string
  url: string
  lang: string
  label?: string | null
  providerId: string
  headers?: { name: string; value: string }[]
}

export interface StreamDescriptor {
  providerId: string
  providerName: string
  source: StreamSource
  name?: string | null
  description?: string | null
  filename?: string | null
  sizeBytes?: number | null
  bingeGroup?: string | null
  headers: { name: string; value: string }[]
  expires: boolean
  subtitles: SubtitleDescriptor[]
}

export type CacheStatus = 'cached' | 'uncached'

export interface QualityInfo {
  resolution?: Resolution | null
  hdr: boolean
  dolbyVision: boolean
  codec?: string | null
  source?: 'cam' | 'web' | 'bluRay' | 'remux' | null
  audio?: string | null
  sizeBytes?: number | null
  languages: string[]
  multiAudio: boolean
  seeders?: number | null
  cacheStatus?: CacheStatus | null
}

export interface RankedStream {
  id: string
  stream: StreamDescriptor
  playable: boolean
  unsupportedReason?: string | null
  quality: QualityInfo
  score: number
  reasons: string[]
}

export interface StreamsView {
  streams: RankedStream[]
  failures: { providerId: string; providerName: string; message: string }[]
  extraSubtitles: SubtitleDescriptor[]
}

export interface PlayableRef {
  mediaType: MediaType
  id: string
  videoId?: string | null
}

export type PlaybackState = 'idle' | 'resolving' | 'ready' | 'playing' | 'paused' | 'buffering' | 'ended' | 'failed'

export interface Track {
  id: number
  kind: 'video' | 'audio' | 'subtitle'
  title?: string | null
  lang?: string | null
  codec?: string | null
  selected: boolean
  external: boolean
  /** Where an external track was loaded from (URL or file path). */
  source?: string | null
}

export type ChapterKind = 'normal' | 'recap' | 'intro' | 'credits' | 'preview'

export interface Chapter {
  title?: string | null
  startMs: number
  endMs: number
  kind: ChapterKind
}

export interface PlayerSnapshot {
  state: PlaybackState
  positionMs: number
  durationMs: number
  volume: number
  muted: boolean
  subtitleDelayMs: number
  /** Positive plays the sound later than the picture. */
  audioDelayMs?: number
  tracks: Track[]
  title?: string | null
  error?: string | null
  /** Network read speed, bytes per second (0 when idle or unknown). */
  netBytesPerSec?: number
  /** Media buffered ahead of the playhead, milliseconds. */
  bufferedMs?: number
  /** Connected BitTorrent peers when playing a torrent; null/absent for non-torrent streams. */
  swarmPeers?: number | null
  /** Total BitTorrent peers discovered for the active torrent. */
  swarmSeenPeers?: number | null
  /** Container-native chapters, sanitized and bounded. */
  chapters?: Chapter[]
}

export interface NextVideo {
  id: string
  title: string
  season?: number | null
  episode?: number | null
}

export interface NowPlayingInfo {
  summary: MediaSummary
  bingeGroup?: string | null
  nextVideo?: NextVideo | null
  videoId?: string | null
  videoTitle?: string | null
  streamId: string
  streamLabel: string
  providerName: string
  /** When "Up next" should appear. */
  upNext: { leadSecs: number; shortLeadSecs: number; shortUpToSecs: number }
}

export interface EpisodeStart {
  outcome: 'started' | 'noSource' | 'superseded'
  player: PlayerView
}

export interface PlayerView {
  snapshot: PlayerSnapshot
  nowPlaying?: NowPlayingInfo | null
  chapters?: Chapter[]
}

export type PlayerEvent =
  | { type: 'stateChanged'; state: PlaybackState }
  | { type: 'position'; positionMs: number; durationMs: number }
  | { type: 'tracksChanged'; tracks: Track[] }
  | { type: 'chaptersChanged'; chapters: Chapter[] }
  | { type: 'volumeChanged'; volume: number; muted: boolean }
  | { type: 'subtitleDelayChanged'; delayMs: number }
  | { type: 'audioDelayChanged'; delayMs: number }
  | { type: 'netStats'; bytesPerSec: number; bufferedMs: number }
  | { type: 'swarmStats'; connectedPeers: number; seenPeers: number; bytesPerSec: number }
  | { type: 'error'; message: string }
  | { type: 'closed' }

export type AppEvent =
  | { kind: 'player'; event: PlayerEvent }
  | { kind: 'libraryChanged' }
  | { kind: 'progressChanged' }
  | { kind: 'homeChanged' }
  | { kind: 'providersChanged' }
  | { kind: 'settingsChanged' }
  | { kind: 'profileChanged' }
  | { kind: 'syncChanged' }
  | { kind: 'connectChanged' }
  | { kind: 'remoteStatus'; status: RemotePlaybackStatus }
  | { kind: 'remoteSearch'; query: string }
  | { kind: 'profileUnlockRequired'; profileId: string; fromDeviceName: string; request: HandoffRequest }
  | { kind: 'notice'; message: string }
  | { kind: 'playbackResumed' }

export interface LibraryView {
  favorites: MediaSummary[]
  continueWatching: WatchEntry[]
  history: WatchEntry[]
}

export interface SearchGroup {
  providerId: string
  providerName: string
  catalogName: string
  mediaType: MediaType
  items: MediaSummary[]
  error?: string | null
}

export type Theme = 'dark' | 'light' | 'system'

export interface Settings {
  preferredResolution: Resolution | null
  audioLanguages: string[]
  subtitleLanguages: string[]
  hardwareDecoding: boolean
  theme: Theme
  /** Per device: stronger text, borders and focus marks. */
  highContrast: boolean
  quickPlay: boolean
  autoplayNext: boolean
  torrentEnabled: boolean
  torrentProfile: TorrentProfile
  /** Per device: max torrent ring-buffer cache budget in MiB. `null` = Auto, `0` = Full file. */
  torrentCacheBudgetMb: number | null
  autoSwitchSource: boolean
  preferredCodec: CodecPreference | null
  hdrPreference: HdrPreference
  audioFormat: AudioFormatPreference
  /** Mbit/s; sources needing more are ranked far down. `null` is no limit. */
  maxBitrateMbps: number | null
  // Per device: buffering
  bufferCacheMib: number
  bufferResumeSecs: number
  networkTimeoutSecs: number
  // Per device: subtitle appearance
  subtitleSizePercent: number
  /** 0 is the top of the picture, 100 the bottom. */
  subtitlePosition: number
  subtitleOutline: number
  subtitleShadow: number
  subtitleBackground: boolean
  /** Font family for text subtitles; empty is the player's default. */
  subtitleFont: string
  /** `#RRGGBB` */
  subtitleColor: string
  /** Per device: keep the delay you set for each language and apply it next time. */
  rememberSubtitleDelay: boolean
  // Per device: audio
  audioDownmix: boolean
  audioProcessing: AudioProcessing
  /** HDMI / S/PDIF bitstream passthrough mode. */
  audioPassthrough: AudioPassthrough
  /** The output device's name from `audioDevices`; empty is the system default. */
  audioDevice: string
  /** Match display refresh rate to content frame rate in fullscreen. */
  matchFrameRate: boolean
  /** Used by the phone app only; carried so saving here never changes it. */
  backgroundAudio: boolean
  // Per device, expert: see `videoChoices` for the values on this computer
  videoDecoder: string
  videoRenderer: string
  videoGraphicsApi: string
  videoToneMapping: string
  videoDeinterlace: boolean
  videoHdrOutput: boolean
  videoQuality: 'fast' | 'balanced' | 'high' | (string & {})
  // Per profile, this device: Home layout. Row keys are `providerId/mediaType/catalogId`.
  homeRowOrder: string[]
  homeRowsHidden: string[]
  homeShowFeatured: boolean
  homeShowContinue: boolean
  /** Share of a title that has to play before it counts as watched, 50 to 100. */
  watchedPercent: number
  /** Offer the subtitles that add-ons supply (those inside the video file always stay). */
  addonSubtitles: boolean
  /** Show what's playing on the user's Discord profile. */
  discordRichPresence: boolean
}

export interface Choice {
  value: string
  label: string
}

/** The expert video choices that make sense on this computer. */
export interface VideoChoices {
  decoders: Choice[]
  renderers: Choice[]
  graphicsApis: Choice[]
  toneMappings: Choice[]
  refreshRateMatchingSupported: boolean
}

export type AudioProcessing = 'off' | 'normalize' | 'night'
export type AudioPassthrough = 'off' | 'auto' | 'ac3Eac3' | 'allHd'

export interface AudioChainCapabilities {
  maxChannels: number
  supportsEac3Atmos: boolean
  supportsTruehd: boolean
  supportsDtsHd: boolean
}

/** One person's profile: their own saved titles, history and settings. */
export interface ProfileView {
  id: string
  name: string
  /** `#RRGGBB` */
  color: string
  hasPin: boolean
  /** The original profile: it keeps syncing, and can't be deleted. */
  isDefault: boolean
}

export interface ProfilesView {
  profiles: ProfileView[]
  activeId: string
  /** Show "Who's watching?" before anything else. */
  needsChoice: boolean
  askAtLaunch: boolean
}

/** A codec that has struggled on this device (decoded in software, or dropped many frames). */
export interface CompatEntry {
  codec: string
  reason: string
  times: number
  at: string
}

export interface AudioDevice {
  name: string
  description: string
}

export type CodecPreference = 'av1' | 'hevc' | 'h264'
export type HdrPreference = 'any' | 'hdr' | 'sdr'
export type AudioFormatPreference = 'any' | 'atmos' | 'surround' | 'stereo'

export type TorrentProfile = 'soft' | 'standard' | 'fast' | 'ultraFast'

export interface NetworkSettings {
  approvedHosts: string[]
}

/** One active local network adapter reported by the desktop shell for torrent VPN pinning. */
export interface NetworkAdapter {
  name: string
  ips: string[]
  isLikelyVpn: boolean
}

/** Local per-device torrent network adapter binding status (never synced across devices). */
export interface TorrentBindStatus {
  enabled: boolean
  savedAdapter: string | null
  envOverride: string | null
  effectiveAdapter: string | null
}

/** How this copy was installed, which decides how it can be updated. */
export interface InstallInfo {
  kind: 'installer' | 'portable' | 'appimage' | 'deb' | 'rpm' | 'flatpak' | 'arch' | 'package' | 'nimbusOs' | 'other'
  canSelfUpdate: boolean
}

export interface AppStatus {
  version: string
  dataDir: string
  deviceId: string
  outboxPending: number
  torrentAvailable: boolean
}

/** What Windows reports about HDR on the active displays (true if any one qualifies). */
export interface DisplayHdr {
  supported: boolean
  enabled: boolean
}

/** Why Nimbus couldn't start. `other`: the database itself may be fine. */
export interface StartupFailure {
  problem: 'newerDatabase' | 'damagedDatabase' | 'other'
  message: string
  dataDir: string
}

export interface EngineStatus {
  available: boolean
  detail: string
  /** Video is drawn inside the app window, under the UI. */
  embedded: boolean
}

export type ErrorCode = 'invalid' | 'notFound' | 'network' | 'blocked' | 'localNeedsApproval' | 'notEncrypted' | 'provider' | 'player' | 'storage'

export interface AppError {
  code: ErrorCode
  message: string
  host?: string | null
}

// ───────── account sync ─────────

export type LoginView =
  | { kind: 'browser'; url: string }
  | {
      kind: 'device'
      userCode: string
      verificationUri: string
      verificationUriComplete?: string | null
      /** QR modules, rows of '1' (dark) and '0'. */
      qr: string[]
      expiresAt: string
    }

export type SyncPhase = 'off' | 'signingIn' | 'syncing' | 'idle' | 'error'

export interface SyncStatus {
  available: boolean
  serverUrl?: string | null
  signedIn: boolean
  accountName?: string | null
  phase: SyncPhase
  lastSyncAt?: string | null
  lastError?: string | null
  pending: number
  login?: LoginView | null
  supportsBrowser: boolean
  supportsDevice: boolean
  deviceName?: string | null
}

export interface SyncDevice {
  id: string
  name: string
  platform: string
  createdAt: string
  lastSeenAt: string
  revokedAt?: string | null
  current: boolean
}

export interface CollectionView {
  id: string
  name: string
  items: MediaSummary[]
  updatedAt: string
}

export interface RatingView {
  media: MediaSummary
  stars: number
  updatedAt: string
}

export interface VaultStatusView {
  enabled: boolean
  unlocked: boolean
  hasRemote: boolean
  pendingLocalHosts: string[]
  lastUpdatedAt?: string | null
  lastError?: string | null
}

export interface CrashReport {
  file: string
  createdAt: string
  /** Already redacted: no URLs with secrets, tokens or home paths. */
  text: string
}

/** Where the playing video comes from, for casting it to another device. */
export interface CastTarget {
  url: string
  headers: Record<string, string>
  /** The address is the local torrent engine's. */
  torrent: boolean
  /** The provider's name for the file, when it gave one. */
  fileName?: string | null
}

// ───────── kiosk / appliance mode ─────────

export interface KioskConfig {
  envEnabled: boolean
  platform: string
  systemControlsSupported: boolean
}

export interface BatteryStatus {
  percent: number
  charging: boolean
  status: string
  name: string
}

export interface NetworkStatus {
  connected: boolean
  kind: 'wifi' | 'ethernet' | 'disconnected' | (string & {})
  ssid?: string | null
  signal?: number | null
  device?: string | null
}

export interface WifiNetwork {
  ssid: string
  signal: number
  security: string
  inUse: boolean
  saved: boolean
}

export interface BluetoothDevice {
  address: string
  name: string
  paired: boolean
  connected: boolean
  trusted: boolean
  icon?: string | null
}

export interface BrightnessInfo {
  available: boolean
  percent: number
  device?: string | null
}

export interface AudioSink {
  id: string
  name: string
  isDefault: boolean
}

export interface AudioSystemStatus {
  available: boolean
  volumePercent: number
  muted: boolean
  sinks: AudioSink[]
  backend?: string | null
}

export interface KioskSystemStatus {
  network: NetworkStatus
  battery?: BatteryStatus | null
  brightness: BrightnessInfo
  audio: AudioSystemStatus
}

export type PowerAction = 'sleep' | 'restart' | 'shutdown'

export interface OsUpdateStatus {
  available: boolean
  activeSlot?: string | null
  activeVersion?: string | null
  stagedVersion?: string | null
  bootHealth: 'good' | 'verifying' | 'unconfirmed' | 'bad' | 'unknown' | (string & {})
  rebootRequired: boolean
  updating: boolean
  updateState: 'idle' | 'running' | 'staged' | 'failed' | (string & {})
  detail?: string | null
}

export type KioskLockMode = 'off' | 'profile' | 'caregiver'

export interface KioskLockView {
  enabled: boolean
  mode: KioskLockMode
  profileId?: string | null
  profileName?: string | null
  unlocked: boolean
}

// ───────────────────── Nimbus Connect ─────────────────────

export interface ConnectTarget {
  deviceId: string
  deviceName: string
  platform: string
  paired: boolean
  lanReachable: boolean
  syncOnline: boolean
  certFingerprint?: string | null
  lanAddr?: string | null
}

export interface HandoffRequest {
  profileId: string
  target: PlayableRef
  providerHint?: string | null
  bingeGroup?: string | null
  positionMs: number
  audioLang?: string | null
  subtitleLang?: string | null
  subDelayMs?: number | null
}

export type TrackKindArg = 'audio' | 'subtitle'

export type RemoteAction =
  | { kind: 'pause' }
  | { kind: 'resume' }
  | { kind: 'seek'; positionMs: number }
  | { kind: 'selectTrack'; trackKind: TrackKindArg; trackId?: number | null }
  | { kind: 'stop' }
  | { kind: 'sendSearchQuery'; query: string }

export interface RemotePlaybackStatus {
  deviceId: string
  deviceName: string
  state: string
  title?: string | null
  positionMs: number
  durationMs: number
  volume: number
  muted: boolean
}

export interface PairedDeviceView {
  deviceId: string
  deviceName: string
  platform: string
  certFingerprint: string
  pairedAt: string
  lastSeenAt: string
}

export interface PairingSessionView {
  code: string
  qr: string[]
  expiresAt: string
  payload: string
}

export interface ConnectStatusView {
  enabled: boolean
  deviceId: string
  deviceName: string
  platform: string
  certFingerprint: string
  lanPort?: number | null
  pairing?: PairingSessionView | null
  pairedDevices: PairedDeviceView[]
  remoteControl?: RemotePlaybackStatus | null
}

/** The core's `MIN_VAULT_PASSPHRASE_CHARS`. Only new vaults need it: existing ones open with whatever they have. */
export const MIN_VAULT_PASSPHRASE_CHARS = 12
export const vaultPassphraseTooShort = (creating: boolean, passphrase: string) =>
  creating && [...passphrase.trim()].length < MIN_VAULT_PASSPHRASE_CHARS

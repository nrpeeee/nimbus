// The fixed lists Settings offers. The core keeps every value inside the same lists (see `Settings::clamped`), so
// these are only what the screen shows.
import type { AudioFormatPreference, AudioPassthrough, AudioProcessing, CodecPreference, HdrPreference, Resolution, TorrentProfile } from '../../services/types'

export const TORRENT_PROFILES: { v: TorrentProfile; label: string; help: string }[] = [
  { v: 'soft', label: 'Soft', help: 'Gentle on your connection: up to 30 peers and about 25 Mbit/s. Good on slow or shared internet; high-bitrate video may stall.' },
  { v: 'standard', label: 'Default', help: 'Up to 80 peers and about 100 Mbit/s. Fine for most streams, including 1080p.' },
  { v: 'fast', label: 'Fast', help: 'Up to 200 peers, no speed cap. Starts faster and holds high bitrates.' },
  { v: 'ultraFast', label: 'Ultra fast', help: 'Up to 500 peers, no speed cap. Uses as much of your connection as it can; other devices may slow down.' },
]

export const TORRENT_CACHE_BUDGETS: { v: number | null; label: string; help: string }[] = [
  { v: null, label: 'Auto', help: 'Uses a bounded ring buffer automatically when free space is tight (up to 1.5 GB).' },
  { v: 1024, label: '1 GB', help: 'Keeps torrent data inside a 1 GB ring buffer on disk.' },
  { v: 2048, label: '2 GB', help: 'Keeps torrent data inside a 2 GB ring buffer on disk.' },
  { v: 4096, label: '4 GB', help: 'Keeps torrent data inside a 4 GB ring buffer on disk.' },
  { v: 0, label: 'Full file', help: 'Stores the full file on disk while playing (requires enough free space for the whole file).' },
]

export const RESOLUTIONS: { v: Resolution | null; label: string }[] = [
  { v: null, label: 'Any' },
  { v: '480p', label: '480p' },
  { v: '720p', label: '720p' },
  { v: '1080p', label: '1080p' },
  { v: '2160p', label: '4K' },
]

export const CODECS: { v: CodecPreference | null; label: string }[] = [
  { v: null, label: 'Any' },
  { v: 'av1', label: 'AV1' },
  { v: 'hevc', label: 'HEVC' },
  { v: 'h264', label: 'H.264' },
]

export const HDR_CHOICES: { v: HdrPreference; label: string; help: string }[] = [
  { v: 'any', label: 'Any', help: 'HDR or SDR doesn\'t affect the order.' },
  { v: 'hdr', label: 'HDR', help: 'Sources labeled HDR or Dolby Vision rank higher. Needs a screen that can show HDR.' },
  { v: 'sdr', label: 'SDR', help: 'HDR and Dolby Vision sources rank lower. HDR on a screen that can\'t show it looks washed out.' },
]

export const AUDIO_FORMATS: { v: AudioFormatPreference; label: string; help: string }[] = [
  { v: 'any', label: 'Any', help: 'The sound format doesn\'t affect the order.' },
  { v: 'atmos', label: 'Atmos', help: 'Dolby Atmos sources rank higher, then other surround. Needs a receiver or TV that decodes Atmos.' },
  { v: 'surround', label: 'Surround', help: 'Sources labeled 5.1, 7.1 or Atmos rank higher.' },
  { v: 'stereo', label: 'Stereo', help: 'Sources labeled stereo rank higher, and surround ones lower. Saves bandwidth on headphones and two speakers.' },
]

export const BITRATE_LIMITS: { v: number | null; label: string }[] = [
  { v: null, label: 'No limit' },
  { v: 10, label: '10' },
  { v: 25, label: '25' },
  { v: 50, label: '50' },
  { v: 100, label: '100' },
]

// Common families; the player falls back to its own choice if one isn't installed.
export const SUBTITLE_FONTS = ['Arial', 'Segoe UI', 'Verdana', 'Tahoma', 'Trebuchet MS', 'Georgia', 'Times New Roman', 'Courier New']

export const SUBTITLE_COLORS: { v: string; label: string }[] = [
  { v: '#FFFFFF', label: 'White' },
  { v: '#FFD400', label: 'Yellow' },
  { v: '#8EE3FF', label: 'Light blue' },
  { v: '#A6F5A6', label: 'Light green' },
  { v: '#FFB3B3', label: 'Pink' },
]

export const AUDIO_PROCESSING: { v: AudioProcessing; label: string; help: string }[] = [
  { v: 'off', label: 'Off', help: 'Sound is played as it comes.' },
  { v: 'normalize', label: 'Even out', help: 'Evens out loud and quiet stretches so dialogue and action sit closer together.' },
  { v: 'night', label: 'Night mode', help: 'Strong compression with a limiter: explosions stay down, whispers stay audible. Good late at night.' },
]

export const AUDIO_PASSTHROUGH: { v: AudioPassthrough; label: string; help: string }[] = [
  { v: 'off', label: 'Off', help: 'Decode audio to PCM on this device. Works with volume leveling and stereo downmix.' },
  { v: 'auto', label: 'Auto', help: 'Pass through AC3, E-AC3 (DD+) and DTS bitstreams directly to your receiver or soundbar.' },
  { v: 'ac3Eac3', label: 'DD / DD+', help: 'Pass through Dolby Digital and Dolby Digital Plus only (best for optical S/PDIF and ARC).' },
  { v: 'allHd', label: 'All HD', help: 'Pass through AC3, E-AC3, DTS, DTS-HD and TrueHD with exclusive output (for HDMI eARC / AVR).' },
]

export const CACHE_SIZES = [50, 150, 300, 600, 1200]
export const RESUME_WAITS = [2, 4, 8, 15]
export const TIMEOUTS = [15, 30, 60, 90]

export const ON_OFF: { v: boolean; label: string }[] = [
  { v: false, label: 'Off' },
  { v: true, label: 'On' },
]

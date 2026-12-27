// Mirrors the Rust view types (crates/application/src/views.rs and friends),
// the same shapes the desktop UI uses in services/types.ts.
package dev.nimbus.media.tv.core

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive

@Serializable
data class ProgramSlot(
    val title: String,
    val startUtc: String? = null,
    val endUtc: String? = null,
)

@Serializable
data class MediaSummary(
    val id: String,
    val mediaType: String,
    val name: String,
    val poster: String? = null,
    val posterShape: String = "poster",
    val releaseInfo: String? = null,
    val rating: Double? = null,
    val genres: List<String> = emptyList(),
    val description: String? = null,
    val providerId: String = "",
    val alternateIds: List<String> = emptyList(),
    val epgNow: ProgramSlot? = null,
    val epgNext: ProgramSlot? = null,
) {
    val wide: Boolean get() = posterShape == "landscape"
}

@Serializable
data class Video(
    val id: String,
    val title: String,
    val season: Int? = null,
    val episode: Int? = null,
    val released: String? = null,
    val thumbnail: String? = null,
    val overview: String? = null,
)

@Serializable
data class MediaDetails(
    val id: String,
    val mediaType: String,
    val name: String,
    val poster: String? = null,
    val posterShape: String = "poster",
    val releaseInfo: String? = null,
    val rating: Double? = null,
    val genres: List<String> = emptyList(),
    val description: String? = null,
    val providerId: String = "",
    val background: String? = null,
    val logo: String? = null,
    val runtime: String? = null,
    val cast: List<String> = emptyList(),
    val directors: List<String> = emptyList(),
    val videos: List<Video> = emptyList(),
    val alternateIds: List<String> = emptyList(),
)

@Serializable
data class ProgressKey(val mediaId: String, val videoId: String)

@Serializable
data class PlaybackProgress(
    val key: ProgressKey,
    val positionMs: Long,
    val durationMs: Long,
    val completed: Boolean = false,
    /** When this was last written (an ISO time) and its revision, which sync uses to order updates. */
    val updatedAt: String? = null,
    val revision: Long = 0,
) {
    val fraction: Float get() = if (durationMs > 0) (positionMs.toFloat() / durationMs).coerceIn(0f, 1f) else 0f
}

@Serializable
data class WatchEntry(val summary: MediaSummary, val progress: PlaybackProgress, val videoTitle: String? = null)

@Serializable
data class CatalogRow(
    val providerId: String,
    val providerName: String,
    val catalogId: String,
    val mediaType: String,
    val title: String,
    val items: List<MediaSummary> = emptyList(),
    val error: String? = null,
    val stale: Boolean = false,
    /** Stable identity of the row: what the saved Home layout lists. */
    val key: String = "",
    /** Hidden from Home; listed so that it can be shown again. */
    val hidden: Boolean = false,
)

@Serializable
data class HomeView(val continueWatching: List<WatchEntry> = emptyList(), val rows: List<CatalogRow> = emptyList())

@Serializable
data class ResumeHint(val videoId: String? = null, val label: String, val positionMs: Long, val durationMs: Long)

@Serializable
data class DetailsView(
    val details: MediaDetails,
    val favorite: Boolean = false,
    val progress: List<PlaybackProgress> = emptyList(),
    val resume: ResumeHint? = null,
    val offline: Boolean = false,
)

@Serializable
data class PlayableRef(val mediaType: String, val id: String, val videoId: String? = null)

@Serializable
data class StreamSource(
    /** `url`, `torrent`, `youTube` or `external`. */
    val kind: String,
    /** A direct address (`url`) or a web page to open in a browser (`external`). */
    val url: String? = null,
    /** `torrent`: the info hash, the file within it (when the add-on named one) and the trackers it listed. */
    val infoHash: String? = null,
    val fileIdx: Int? = null,
    val trackers: List<String> = emptyList(),
    /** `youTube`: the video id. */
    val id: String? = null,
)

@Serializable
data class StreamDescriptor(
    val providerId: String,
    val providerName: String,
    val source: StreamSource,
    val name: String? = null,
    val description: String? = null,
    val filename: String? = null,
    val sizeBytes: Long? = null,
    val bingeGroup: String? = null,
    val headers: List<HttpHeader> = emptyList(),
    /** The add-on says this link expires and must not be stored. */
    val expires: Boolean = false,
    val subtitles: List<SubtitleDescriptor> = emptyList(),
)

@Serializable
data class QualityInfo(
    val resolution: String? = null,
    val hdr: Boolean = false,
    val dolbyVision: Boolean = false,
    val codec: String? = null,
    val source: String? = null,
    val audio: String? = null,
    val sizeBytes: Long? = null,
    val languages: List<String> = emptyList(),
    val multiAudio: Boolean = false,
    val seeders: Int? = null,
    val cacheStatus: String? = null,
)

@Serializable
data class RankedStream(
    val id: String,
    val stream: StreamDescriptor,
    val playable: Boolean,
    val unsupportedReason: String? = null,
    val quality: QualityInfo = QualityInfo(),
    val score: Double = 0.0,
    val reasons: List<String> = emptyList(),
)

@Serializable
data class StreamFailure(val providerId: String, val providerName: String, val message: String)

@Serializable
data class AddonBackupEntry(val url: String, val enabled: Boolean = true)

@Serializable
data class SubtitleDescriptor(
    val id: String,
    val url: String,
    val lang: String,
    val label: String? = null,
    val providerId: String,
    val headers: List<HttpHeader> = emptyList(),
)

@Serializable
data class StreamsView(
    val streams: List<RankedStream> = emptyList(),
    val failures: List<StreamFailure> = emptyList(),
    /** Subtitles from subtitle-only add-ons, added to whichever stream plays. */
    val extraSubtitles: List<SubtitleDescriptor> = emptyList(),
)

@Serializable
data class NextVideo(val id: String, val title: String, val season: Int? = null, val episode: Int? = null)

@Serializable
data class NowPlayingInfo(
    val summary: MediaSummary,
    val bingeGroup: String? = null,
    val nextVideo: NextVideo? = null,
    val videoId: String? = null,
    val videoTitle: String? = null,
    val streamId: String,
    val streamLabel: String,
    val providerName: String,
    val upNext: UpNextTiming = UpNextTiming(),
) {
    /** Seconds before the end at which "Up next" appears. */
    fun upNextAtS(durationMs: Long): Long =
        (if (durationMs > upNext.shortUpToSecs * 1000L) upNext.leadSecs else upNext.shortLeadSecs).toLong()
}

/** Set by the core, so that every screen agrees. */
@Serializable
data class UpNextTiming(val leadSecs: Int = 40, val shortLeadSecs: Int = 20, val shortUpToSecs: Int = 600)

/** [outcome] is `started`, `noSource` or `superseded`. */
@Serializable
data class EpisodeStart(val outcome: String)

@Serializable
data class Track(
    val id: Long,
    val kind: String,
    val title: String? = null,
    val lang: String? = null,
    val codec: String? = null,
    val selected: Boolean = false,
    val external: Boolean = false,
    /** For an external track, the file or URL it was loaded from (the desktop uses it to cast subtitles). */
    val source: String? = null,
)

@Serializable
enum class ChapterKind(val wire: String) {
    @SerialName("normal") Normal("normal"),
    @SerialName("recap") Recap("recap"),
    @SerialName("intro") Intro("intro"),
    @SerialName("credits") Credits("credits"),
    @SerialName("preview") Preview("preview"),
}

@Serializable
data class Chapter(
    val title: String? = null,
    val startMs: Long = 0,
    val endMs: Long = 0,
    val kind: ChapterKind = ChapterKind.Normal,
)

@Serializable
data class PlayerSnapshot(
    val state: String = "idle",
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val tracks: List<Track> = emptyList(),
    val title: String? = null,
    val error: String? = null,
    val volume: Double = 100.0,
    val muted: Boolean = false,
    val subtitleDelayMs: Long = 0,
    val audioDelayMs: Long = 0,
    val netBytesPerSec: Long = 0,
    val bufferedMs: Long = 0,
    val swarmPeers: Int? = null,
    val swarmSeenPeers: Int? = null,
    val chapters: List<Chapter> = emptyList(),
)

@Serializable
data class PlayerView(
    val snapshot: PlayerSnapshot = PlayerSnapshot(),
    val nowPlaying: NowPlayingInfo? = null,
    val chapters: List<Chapter> = emptyList(),
)

@Serializable
data class LibraryView(
    val favorites: List<MediaSummary> = emptyList(),
    val continueWatching: List<WatchEntry> = emptyList(),
    val history: List<WatchEntry> = emptyList(),
)

@Serializable
data class SearchGroup(
    val providerId: String,
    val providerName: String,
    val catalogName: String,
    val mediaType: String,
    val items: List<MediaSummary> = emptyList(),
    val error: String? = null,
)

@Serializable
data class CatalogDef(
    val id: String,
    val mediaType: String,
    val name: String,
    val supportsSearch: Boolean = false,
    val searchOnly: Boolean = false,
    val supportsSkip: Boolean = false,
    val genres: List<String> = emptyList(),
    val genreRequired: Boolean = false,
)

@Serializable
data class DiscoverCatalog(
    val providerId: String,
    val providerName: String,
    val catalog: CatalogDef,
)

@Serializable
data class CatalogPage(val items: List<MediaSummary> = emptyList(), val hasMore: Boolean = false)

@Serializable
data class ProviderResource(val resource: String, val types: List<String> = emptyList(), val idPrefixes: List<String>? = null)

@Serializable
data class ProviderHealth(
    val requests: Int = 0,
    val failures: Int = 0,
    val averageMs: Long? = null,
    val slowestMs: Long? = null,
    val lastMs: Long? = null,
    val lastError: String? = null,
    val lastAt: String? = null,
)

@Serializable
data class ProviderManifest(
    val id: String,
    val version: String,
    val name: String,
    val description: String? = null,
    val logo: String? = null,
    val protocol: String,
    val types: List<String> = emptyList(),
    val resources: List<ProviderResource> = emptyList(),
    val catalogs: List<CatalogDef> = emptyList(),
    val expiringUrls: Boolean = false,
    val requiresAuth: Boolean = false,
)

@Serializable
data class ProviderInfo(
    val manifest: ProviderManifest,
    val manifestUrl: String,
    /** How the add-on is reached: `local`, `encrypted` or `unencrypted`. */
    val trust: String = "encrypted",
    val enabled: Boolean,
    val health: ProviderHealth = ProviderHealth(),
    /** Why it couldn't be loaded, if it couldn't. */
    val problem: ProviderProblem? = null,
)

/** Why an extension couldn't be loaded. For `localNeedsApproval`, [host] is the address to allow. */
@Serializable
data class ProviderProblem(val code: String, val message: String, val host: String? = null) {
    /** The address that has to be allowed before the extension can load, if that is what is wrong. */
    val hostToAllow: String? get() = host.takeIf { code == "localNeedsApproval" }

    /** What to tell the user. */
    val explanation: String
        get() = "Couldn't load. " + (hostToAllow?.let { "$it is on your own network and isn't an allowed address." } ?: message)
}

@Serializable
data class ProviderPreview(val manifest: ProviderManifest, val manifestUrl: String, val trust: String = "encrypted", val alreadyInstalled: Boolean = false)

@Serializable
data class JellyfinCredentials(
    val serverUrl: String,
    val apiKey: String? = null,
    val username: String? = null,
    val password: String? = null,
    /** The user was told that the address isn't encrypted, and wants to sign in anyway. */
    val allowUnencrypted: Boolean = false,
)

@Serializable
data class Settings(
    val preferredResolution: String? = null,
    val audioLanguages: List<String> = emptyList(),
    val subtitleLanguages: List<String> = emptyList(),
    val hardwareDecoding: Boolean = true,
    val theme: String = "dark",
    /** Per device: stronger text, borders and focus marks. */
    val highContrast: Boolean = false,
    val quickPlay: Boolean = false,
    val autoplayNext: Boolean = true,
    // Stream ranking preferences, for the whole account.
    val preferredCodec: String? = null,
    val hdrPreference: String = "any",
    /** `any`, `atmos`, `surround` or `stereo`. */
    val audioFormat: String = "any",
    val maxBitrateMbps: Int? = null,
    // Per-device choices. The TV shows some of them; it carries all of them (with the core's defaults), or saving
    // here would reset the rest to the core's defaults.
    val torrentEnabled: Boolean = true,
    val torrentProfile: String = "standard",
    val torrentCacheBudgetMb: Long? = null,
    val autoSwitchSource: Boolean = true,
    val bufferCacheMib: Int = 150,
    val bufferResumeSecs: Int = 4,
    val networkTimeoutSecs: Int = 30,
    val subtitleSizePercent: Int = 100,
    val subtitlePosition: Int = 100,
    val subtitleOutline: Int = 3,
    val subtitleShadow: Int = 0,
    val subtitleBackground: Boolean = false,
    val subtitleFont: String = "",
    val subtitleColor: String = "#FFFFFF",
    val rememberSubtitleDelay: Boolean = false,
    val audioDownmix: Boolean = false,
    val audioProcessing: String = "off",
    val audioPassthrough: String = "off",
    val audioDevice: String = "",
    val matchFrameRate: Boolean = false,
    /** Phones: carry on with the sound when the app leaves the screen. */
    val backgroundAudio: Boolean = false,
    val videoDecoder: String = "auto-safe",
    val videoRenderer: String = "auto",
    val videoGraphicsApi: String = "auto",
    val videoToneMapping: String = "auto",
    val videoDeinterlace: Boolean = false,
    val videoQuality: String = "balanced",
    val homeRowOrder: List<String> = emptyList(),
    val homeRowsHidden: List<String> = emptyList(),
    val homeShowFeatured: Boolean = true,
    val homeShowContinue: Boolean = true,
    // Account-wide (synced) choices the TV does not show yet; carried so saving here never resets them.
    val watchedPercent: Int = 92,
    val addonSubtitles: Boolean = true,
    val discordRichPresence: Boolean = false,
    // Desktop-only (local) choice; carried so saving on the TV never changes the field's default.
    val videoHdrOutput: Boolean = false,
)

/** One person's profile: their own saved titles, history and settings. */
@Serializable
data class ProfileView(
    val id: String,
    val name: String,
    /** `#RRGGBB` */
    val color: String = "#F59E0B",
    val hasPin: Boolean = false,
    val isDefault: Boolean = false,
)

@Serializable
data class ProfilesView(
    val profiles: List<ProfileView> = emptyList(),
    val activeId: String = "default",
    /** Show "Who's watching?" before anything else. */
    val needsChoice: Boolean = false,
    val askAtLaunch: Boolean = true,
)

@Serializable
data class NetworkSettings(val approvedHosts: List<String> = emptyList())

/** A codec this device struggled to play (decoded in software, or dropped many frames); sources using it rank lower. */
@Serializable
data class CompatEntry(val codec: String, val reason: String, val times: Int = 1, val at: String = "")

@Serializable
data class AppStatus(
    val version: String,
    val dataDir: String,
    val deviceId: String,
    val outboxPending: Long = 0,
    val torrentAvailable: Boolean = false,
)

/** A saved diagnostic report: where the file is, and its text. */
@Serializable
data class DiagnosticReport(val path: String, val text: String)

@Serializable
data class CrashReport(val file: String, val createdAt: String, val text: String)

/** Sign-in in progress: `device` (show the code and QR) or `browser`. */
@Serializable
data class LoginView(
    val kind: String,
    val url: String? = null,
    val userCode: String? = null,
    val verificationUri: String? = null,
    val verificationUriComplete: String? = null,
    val qr: List<String> = emptyList(),
    val expiresAt: String? = null,
)

@Serializable
data class SyncStatus(
    val available: Boolean = false,
    val serverUrl: String? = null,
    val signedIn: Boolean = false,
    val accountName: String? = null,
    /** off | signingIn | syncing | idle | error */
    val phase: String = "off",
    val lastSyncAt: String? = null,
    val lastError: String? = null,
    val pending: Long = 0,
    val login: LoginView? = null,
    val supportsBrowser: Boolean = false,
    val supportsDevice: Boolean = false,
    val deviceName: String? = null,
)

@Serializable
data class SyncDevice(
    val id: String,
    val name: String,
    val platform: String,
    val createdAt: String,
    val lastSeenAt: String,
    val revokedAt: String? = null,
    val current: Boolean = false,
)

@Serializable
data class CollectionView(
    val id: String,
    val name: String,
    val items: List<MediaSummary> = emptyList(),
    val updatedAt: String = "",
)

@Serializable
data class RatingView(
    val media: MediaSummary,
    val stars: Int,
    val updatedAt: String = "",
)

@Serializable
data class VaultStatusView(
    val enabled: Boolean = false,
    val unlocked: Boolean = false,
    val hasRemote: Boolean = false,
    val pendingLocalHosts: List<String> = emptyList(),
    val lastUpdatedAt: String? = null,
    val lastError: String? = null,
)

// ── Nimbus Connect ──

@Serializable
data class ConnectTarget(
    val deviceId: String,
    val deviceName: String,
    val platform: String = "unknown",
    val paired: Boolean = false,
    val lanReachable: Boolean = false,
    val syncOnline: Boolean = false,
    val certFingerprint: String? = null,
    val lanAddr: String? = null,
)

@Serializable
data class HandoffRequest(
    val profileId: String,
    val target: PlayableRef,
    val providerHint: String? = null,
    val bingeGroup: String? = null,
    val positionMs: Long = 0,
    val audioLang: String? = null,
    val subtitleLang: String? = null,
    val subDelayMs: Long? = null,
)

@Serializable
data class RemotePlaybackStatus(
    val deviceId: String,
    val deviceName: String,
    val state: String = "idle",
    val title: String? = null,
    val positionMs: Long = 0,
    val durationMs: Long = 0,
    val volume: Double = 100.0,
    val muted: Boolean = false,
)

@Serializable
data class PairedDeviceView(
    val deviceId: String,
    val deviceName: String,
    val platform: String = "unknown",
    val certFingerprint: String = "",
    val pairedAt: String = "",
    val lastSeenAt: String = "",
)

@Serializable
data class PairingSessionView(
    val code: String,
    val qr: List<String> = emptyList(),
    val expiresAt: String = "",
    val payload: String = "",
)

@Serializable
data class ConnectStatusView(
    val enabled: Boolean = false,
    val deviceId: String = "",
    val deviceName: String = "",
    val platform: String = "",
    val certFingerprint: String = "",
    val lanPort: Int? = null,
    val pairing: PairingSessionView? = null,
    val pairedDevices: List<PairedDeviceView> = emptyList(),
    val remoteControl: RemotePlaybackStatus? = null,
)

/** `MediaSource` as the core hands it to the native player. */
@Serializable
data class HttpHeader(val name: String, val value: String)

@Serializable
data class ExternalSubtitle(val url: String, val lang: String, val title: String? = null)

@Serializable
data class MediaSourceJson(
    val url: String,
    val headers: List<HttpHeader> = emptyList(),
    val title: String = "",
    val startMs: Long? = null,
    val subtitles: List<ExternalSubtitle> = emptyList(),
    val audioLanguages: List<String> = emptyList(),
    val subtitleLanguages: List<String> = emptyList(),
    val tuning: PlayerTuning = PlayerTuning(),
    /** Labeled Dolby Vision: profile 5 needs a renderer that applies its own color conversion. */
    val dolbyVision: Boolean = false,
    /** Which playback this is; every event about it carries the number back, so late ones aren't taken for the next title's. */
    val session: Long = 0,
    /** What mpv starts with, worked out by the core. */
    val mpvOptions: List<MpvOption> = emptyList(),
) {
    /** A player event about this source. */
    fun tag(event: JsonObject) = JsonObject(event + ("session" to JsonPrimitive(session)))
}

@Serializable
data class MpvOption(val name: String, val value: String)

/** Per-device buffering, subtitle look and audio choices that arrive with each video (video choices are mpv-on-desktop only). */
@Serializable
data class PlayerTuning(
    val buffer: BufferTuning = BufferTuning(),
    val subtitles: SubtitleStyle = SubtitleStyle(),
    val audio: AudioTuning = AudioTuning(),
    val video: VideoTuning = VideoTuning(),
    val matchFrameRate: Boolean = false,
)

@Serializable
data class VideoTuning(
    val decoder: String = "auto-safe",
    val renderer: String = "auto",
    val graphicsApi: String = "auto",
    val toneMapping: String = "auto",
    val deinterlace: Boolean = false,
    val hdrOutput: Boolean = false,
    val quality: String = "balanced",
)

@Serializable
data class BufferTuning(val cacheMib: Int = 150, val resumeAfterSecs: Int = 4, val networkTimeoutSecs: Int = 30)

@Serializable
data class SubtitleStyle(
    val sizePercent: Int = 100,
    val position: Int = 100,
    val outline: Int = 3,
    val shadow: Int = 0,
    val background: Boolean = false,
    val font: String = "",
    val color: String = "#FFFFFF",
)

@Serializable
data class AudioTuning(
    val downmix: Boolean = false,
    val processing: String = "off",
    val passthrough: String = "off",
    val device: String = "",
)

@Serializable
data class AudioChainCapabilities(
    val maxChannels: Int = 2,
    val supportsEac3Atmos: Boolean = false,
    val supportsTruehd: Boolean = false,
    val supportsDtsHd: Boolean = false,
)

/** The error every command can fail with; [code] is stable, [message] is safe to show. */
class AppException(val code: String, override val message: String, val host: String? = null) : Exception(message)

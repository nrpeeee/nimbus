package dev.nimbus.media.tv.player

import dev.nimbus.ffi.AddonSubtitleFile
import dev.nimbus.ffi.PlayerProperty
import android.content.Context
import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.view.Surface
import android.view.Window
import java.lang.ref.WeakReference
import androidx.annotation.OptIn
import androidx.media3.common.AudioAttributes
import androidx.media3.common.C
import androidx.media3.common.Format
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.Tracks
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.ResolvingDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.analytics.AnalyticsListener
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.exoplayer.upstream.DefaultBandwidthMeter
import dev.nimbus.media.tv.core.Chapter
import dev.nimbus.media.tv.core.CoreJson
import dev.nimbus.media.tv.core.MediaSourceJson
import dev.nimbus.media.tv.core.chaptersToJsonArray
import dev.nimbus.media.tv.core.normalizeChapters
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import java.util.concurrent.atomic.AtomicInteger

/**
 * The Android side of the playback contract, backed by Media3 ExoPlayer.
 *
 * The Rust core calls these methods from its own threads; every one hands
 * its work to the main looper (ExoPlayer is single-threaded) and returns
 * immediately. What happens is reported back as JSON `PlayerEvent`s through
 * [eventSink], the same events libmpv produces on desktop.
 */
@OptIn(UnstableApi::class)
class ExoNativePlayer(context: Context) : TvPlayer {
    private val app = context.applicationContext
    private val main = Handler(Looper.getMainLooper())

    @Volatile override var eventSink: ((String) -> Unit)? = null
    @Volatile override var statsSink: ((String) -> Unit)? = null
    override val engineName: String = "Media3 ExoPlayer"

    private val _player = MutableStateFlow<ExoPlayer?>(null)
    /** The live ExoPlayer for the UI's PlayerView; null when nothing is loaded. */
    val player: StateFlow<ExoPlayer?> = _player

    /** Track ids we reported -> where they live in Media3's track groups. */
    private var trackIndex: Map<Long, Pair<Tracks.Group, Int>> = emptyMap()
    private var lastState: String? = null
    /** Bumped by every prepare() and stop(), so a queued prepare that was overtaken does nothing. */
    private val prepareGen = AtomicInteger(0)
    private var userVolume = 1f
    /** What events are about; null before anything was loaded. */
    @Volatile private var source: MediaSourceJson? = null

    /** Media3's own estimate of what the connection delivers; it is the singleton ExoPlayer uses unless told otherwise. */
    private val bandwidth = DefaultBandwidthMeter.getSingletonInstance(app)
    /** Transfers measured since the video opened. Until there is one, the estimate is only a guess for the country. */
    private var bandwidthSamples = 0
    private val bandwidthListener = androidx.media3.exoplayer.upstream.BandwidthMeter.EventListener { _, _, _ -> bandwidthSamples++ }
    /** The video decoder Media3 opened, which says whether the picture is decoded in hardware. Main thread. */
    private var videoDecoderName: String? = null
    @Volatile private var hostWindow: WeakReference<Window>? = null
    @Volatile private var videoSurface: WeakReference<Surface>? = null
    private val frameRateMatcher = FrameRateMatcher()

    override fun attachWindow(window: Window?) {
        hostWindow = window?.let(::WeakReference)
    }

    /** Optional surface reference for API 31+ `Surface.setFrameRate`. */
    fun attachVideoSurface(surface: Surface?) {
        videoSurface = surface?.let(::WeakReference)
        if (surface != null && source?.tuning?.matchFrameRate == true) {
            val p = _player.value
            if (p != null && p.playbackState == Player.STATE_READY) {
                maybeMatchFrameRate(p)
            } else {
                frameRateMatcher.reapplyOnSurface(surface, hostWindow?.get())
            }
        }
    }

    private fun maybeMatchFrameRate(p: ExoPlayer) {
        if (source?.tuning?.matchFrameRate != true) return
        val fps = p.videoFormat?.frameRate?.takeIf { it != Format.NO_VALUE.toFloat() && it.isFinite() && it > 0f } ?: return
        frameRateMatcher.apply(fps, videoSurface?.get(), hostWindow?.get())
    }

    private val analytics = object : AnalyticsListener {
        override fun onVideoDecoderInitialized(
            eventTime: AnalyticsListener.EventTime, decoderName: String, initializedTimestampMs: Long, initializationDurationMs: Long,
        ) {
            videoDecoderName = decoderName
        }
    }

    private val ticker = object : Runnable {
        override fun run() {
            val p = _player.value ?: return
            reportPosition(p)
            reportNetStats(p)
            reportPlaybackStats(p)
            if (p.isPlaying) main.postDelayed(this, 1000)
        }
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) = reportState()
        override fun onPlayWhenReadyChanged(playWhenReady: Boolean, reason: Int) = reportState()
        override fun onIsPlayingChanged(isPlaying: Boolean) {
            reportState()
            main.removeCallbacks(ticker)
            if (isPlaying) main.post(ticker) else _player.value?.let(::reportPosition)
        }
        override fun onPositionDiscontinuity(oldPosition: Player.PositionInfo, newPosition: Player.PositionInfo, reason: Int) {
            _player.value?.let(::reportPosition)
        }
        override fun onTimelineChanged(timeline: androidx.media3.common.Timeline, reason: Int) {
            _player.value?.let(::reportTimelineChapters)
        }
        override fun onTracksChanged(tracks: Tracks) = reportTracks(tracks)
        override fun onVolumeChanged(volume: Float) {
            emit(buildJsonObject {
                put("type", "volumeChanged")
                put("volume", (volume * 100.0))
                put("muted", volume == 0f)
            })
        }
        override fun onPlayerError(error: PlaybackException) {
            emit(buildJsonObject {
                put("type", "error")
                put("message", describe(error))
            })
            setState("failed")
        }
    }

    private fun ensurePlayer(): ExoPlayer = _player.value ?: run {
        // Prefer hardware decoders but fall back to FFmpeg-less software ones.
        val renderers = DefaultRenderersFactory(app).setEnableDecoderFallback(true)
        // Audio focus and unplugged headphones: Media3 pauses (and reports it) by itself.
        val attributes = AudioAttributes.Builder().setUsage(C.USAGE_MEDIA).setContentType(C.AUDIO_CONTENT_TYPE_MOVIE).build()
        ExoPlayer.Builder(app, renderers)
            .setBandwidthMeter(bandwidth)
            .setAudioAttributes(attributes, /* handleAudioFocus = */ true)
            .setHandleAudioBecomingNoisy(true)
            .build().also {
            it.addListener(listener)
            it.addAnalyticsListener(analytics)
            bandwidth.addEventListener(main, bandwidthListener)
            _player.value = it
        }
    }

    override fun prepare(sourceJson: String) {
        val gen = prepareGen.incrementAndGet()
        val src = try {
            CoreJson.decodeFromString<MediaSourceJson>(sourceJson)
        } catch (_: Exception) {
            // Posted, not reported from in here: the core is still inside its call to prepare.
            main.post {
                if (gen != prepareGen.get()) return@post
                source = null // the failure isn't about the previous one
                lastState = null
                emit(buildJsonObject {
                    put("type", "error")
                    put("message", "Invalid playback source")
                })
                setState("failed")
            }
            return
        }
        main.post {
            if (gen != prepareGen.get()) return@post
            val p = ensurePlayer()
            source = src
            lastState = null
            videoDecoderName = null
            bandwidthSamples = 0
            val timeoutMs = src.tuning.buffer.networkTimeoutSecs.coerceIn(5, 120) * 1000
            val headers = src.headers.associate { it.name to it.value.replace('\r', ' ').replace('\n', ' ') } // a header value stays on one line
            val http = DefaultHttpDataSource.Factory()
                .setConnectTimeoutMs(timeoutMs)
                .setReadTimeoutMs(timeoutMs)
                .setAllowCrossProtocolRedirects(false)
                .setUserAgent(headers.entries.firstOrNull { it.key.equals("User-Agent", true) }?.value ?: defaultUserAgent)
            // The video's headers can hold a login, which its subtitles' hosts must not get.
            val videoHeaders = headers.filterKeys { !it.equals("User-Agent", true) }
            // External subtitles must arrive via the core's loopback StreamProxy (never direct external URLs).
            val safeSubtitles = src.subtitles.filter { isLoopbackProxyUrl(it.url) }
            val safeSrc = if (safeSubtitles.size == src.subtitles.size) src else src.copy(subtitles = safeSubtitles)
            val subtitleUris = safeSrc.subtitles.mapTo(HashSet()) { Uri.parse(it.url) }
            val source = ResolvingDataSource.Factory(http) { spec ->
                if (spec.uri in subtitleUris) spec else spec.withAdditionalHeaders(videoHeaders)
            }
            p.setMediaSource(
                DefaultMediaSourceFactory(source).createMediaSource(mediaItem(safeSrc)),
                safeSrc.startMs ?: 0L,
            )
            p.trackSelectionParameters = p.trackSelectionParameters.buildUpon()
                .clearOverrides()
                .setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                .setPreferredAudioLanguages(*src.audioLanguages.toTypedArray())
                .setPreferredTextLanguages(*src.subtitleLanguages.toTypedArray())
                .build()
            p.playWhenReady = AppVisibility.mayPlay
            p.prepare()
            emitChapters(emptyList())
        }
    }

    /** "Nimbus/<version> (Android TV)", with the installed version rather than a hardcoded one. */
    private val defaultUserAgent: String by lazy {
        val v = runCatching { app.packageManager.getPackageInfo(app.packageName, 0).versionName }.getOrNull()
            ?.substringBefore(' ')?.takeIf { it.isNotBlank() } ?: "0"
        "Nimbus/$v (Android TV)"
    }

    private fun mediaItem(src: MediaSourceJson): MediaItem {
        val uri = Uri.parse(src.url)
        val path = (uri.path ?: "").lowercase()
        val subs = src.subtitles.map { s ->
            MediaItem.SubtitleConfiguration.Builder(Uri.parse(s.url))
                .setMimeType(subtitleMime(s.url))
                .setLanguage(s.lang)
                .setLabel(s.title ?: s.lang)
                .build()
        }
        return MediaItem.Builder()
            .setUri(uri)
            .apply {
                // Many add-on URLs have no extension; help ExoPlayer pick adaptive formats.
                when {
                    path.endsWith(".m3u8") || src.url.contains("m3u8", ignoreCase = true) -> setMimeType(MimeTypes.APPLICATION_M3U8)
                    path.endsWith(".mpd") -> setMimeType(MimeTypes.APPLICATION_MPD)
                }
            }
            .setSubtitleConfigurations(subs)
            .build()
    }

    private fun subtitleMime(url: String): String {
        val p = (Uri.parse(url).path ?: "").lowercase()
        return when {
            p.endsWith(".vtt") -> MimeTypes.TEXT_VTT
            p.endsWith(".ass") || p.endsWith(".ssa") -> MimeTypes.TEXT_SSA
            p.endsWith(".ttml") || p.endsWith(".dfxp") -> MimeTypes.APPLICATION_TTML
            else -> MimeTypes.APPLICATION_SUBRIP // what most subtitle add-ons serve
        }
    }

    override fun play() = onMain { it.play() }
    override fun pause() = onMain { it.pause() }
    override fun seek(positionMs: Long) = onMain { it.seekTo(positionMs.coerceAtLeast(0)) }

    override fun selectAudioTrack(trackId: Long) = onMain { p ->
        val (group, index) = trackIndex[trackId] ?: return@onMain
        p.trackSelectionParameters = p.trackSelectionParameters.buildUpon()
            .setOverrideForType(TrackSelectionOverride(group.mediaTrackGroup, index))
            .build()
    }

    override fun selectSubtitleTrack(trackId: Long?) = onMain { p ->
        val b = p.trackSelectionParameters.buildUpon()
        val target = trackId?.let { trackIndex[it] }
        if (target == null) {
            b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, true)
        } else {
            b.setTrackTypeDisabled(C.TRACK_TYPE_TEXT, false)
                .setOverrideForType(TrackSelectionOverride(target.first.mediaTrackGroup, target.second))
        }
        p.trackSelectionParameters = b.build()
    }

    /** Media3 has no subtitle offset; the TV UI doesn't offer one. */
    override fun setSubtitleDelay(delayMs: Long) {
        emit(buildJsonObject {
            put("type", "subtitleDelayChanged")
            put("delayMs", 0)
        })
    }

    override fun setVolume(volume: Double) = onMain {
        userVolume = (volume / 100.0).toFloat().coerceIn(0f, 1f)
        it.volume = userVolume
    }
    override fun setMuted(muted: Boolean) = onMain { it.volume = if (muted) 0f else userVolume }

    /** Media3 has no audio offset or mpv properties; these are mpv-only controls. */
    override fun setAudioDelay(delayMs: Long) {}
    override fun setProperties(properties: List<PlayerProperty>) {}
    override fun addSubtitleFile(path: String) {}
    /** Media3 has to know every subtitle when it opens the video, so they come with the source. */
    override fun addsSubtitlesWhilePlaying() = false
    override fun addSubtitle(subtitle: AddonSubtitleFile) {}

    override fun stop() {
        prepareGen.incrementAndGet()
        main.post {
            main.removeCallbacks(ticker)
            frameRateMatcher.restore(videoSurface?.get(), hostWindow?.get())
            _player.value?.let {
                it.removeListener(listener)
                it.removeAnalyticsListener(analytics)
                it.release() // frees the hardware decoder for whatever plays next
            }
            bandwidth.removeEventListener(bandwidthListener)
            _player.value = null
            trackIndex = emptyMap()
            lastState = null
            videoDecoderName = null
        }
    }

    // ── reporting ──

    private fun reportState() {
        val p = _player.value ?: return
        val state = when (p.playbackState) {
            Player.STATE_BUFFERING -> "buffering"
            Player.STATE_READY -> {
                maybeMatchFrameRate(p)
                if (p.playWhenReady) "playing" else "paused"
            }
            Player.STATE_ENDED -> "ended"
            else -> if (p.playerError != null) "failed" else return
        }
        setState(state)
    }

    private fun setState(state: String) {
        if (state == lastState) return
        lastState = state
        emit(buildJsonObject {
            put("type", "stateChanged")
            put("state", state)
        })
    }

    private fun reportPosition(p: ExoPlayer) {
        val dur = p.duration.takeIf { it != C.TIME_UNSET && it > 0 } ?: 0L
        emit(buildJsonObject {
            put("type", "position")
            put("positionMs", p.currentPosition.coerceAtLeast(0))
            put("durationMs", dur)
        })
    }

    /** Download speed and read-ahead, from Media3's bandwidth estimate, so the core can rank sources by them. */
    private fun reportNetStats(p: ExoPlayer) {
        // A guess made before anything was measured would be learned as this connection's speed.
        val bitsPerSec = if (bandwidthSamples > 0) bandwidth.bitrateEstimate else 0L
        emit(buildJsonObject {
            put("type", "netStats")
            put("bytesPerSec", (bitsPerSec / 8).coerceAtLeast(0))
            put("bufferedMs", (p.bufferedPosition - p.currentPosition).coerceAtLeast(0))
        })
    }

    /** The picture's decoder, codec, size and dropped frames, pushed to the core's cache for its compatibility check. */
    private fun reportPlaybackStats(p: ExoPlayer) {
        val sink = statsSink ?: return
        val video = p.videoFormat
        val audio = p.audioFormat
        fun known(v: Int?) = v?.takeIf { it != Format.NO_VALUE }
        val counters = p.videoDecoderCounters?.also { it.ensureUpdated() }
        val stats = playbackStatsJson(
            engine = engineName,
            hwdec = if (video != null) hwdecFromDecoderName(videoDecoderName) else null,
            videoCodec = videoCodecFromMime(video?.sampleMimeType),
            width = known(video?.width),
            height = known(video?.height),
            fps = video?.frameRate?.takeIf { it != Format.NO_VALUE.toFloat() }?.toDouble(),
            videoBitrate = known(video?.bitrate)?.toLong(),
            audioCodec = audio?.sampleMimeType?.substringAfter('/', "")?.takeIf { it.isNotEmpty() },
            audioBitrate = known(audio?.bitrate)?.toLong(),
            audioChannels = known(audio?.channelCount)?.let(::channelLayout),
            gamma = when (video?.colorInfo?.colorTransfer) {
                C.COLOR_TRANSFER_ST2084 -> "pq"
                C.COLOR_TRANSFER_HLG -> "hlg"
                null, Format.NO_VALUE -> null
                else -> "bt.1886"
            },
            container = video?.containerMimeType?.substringAfter('/', "")?.takeIf { it.isNotEmpty() },
            droppedFrames = counters?.droppedBufferCount?.toLong(),
        )
        sink((source?.tag(stats) ?: stats).toString())
    }

    private fun channelLayout(count: Int) = when (count) {
        1 -> "mono"
        2 -> "stereo"
        6 -> "5.1"
        8 -> "7.1"
        else -> "${count}ch"
    }

    private fun reportTracks(tracks: Tracks) {
        val index = HashMap<Long, Pair<Tracks.Group, Int>>()
        var next = 1L
        val list: JsonArray = buildJsonArray {
            for (group in tracks.groups) {
                val kind = when (group.type) {
                    C.TRACK_TYPE_AUDIO -> "audio"
                    C.TRACK_TYPE_TEXT -> "subtitle"
                    C.TRACK_TYPE_VIDEO -> "video"
                    else -> continue
                }
                for (i in 0 until group.length) {
                    if (!group.isTrackSupported(i)) continue
                    val f = group.getTrackFormat(i)
                    val id = next++
                    index[id] = group to i
                    add(buildJsonObject {
                        put("id", id)
                        put("kind", kind)
                        put("title", f.label?.let(::JsonPrimitive) ?: kotlinx.serialization.json.JsonNull)
                        put("lang", f.language?.let(::JsonPrimitive) ?: kotlinx.serialization.json.JsonNull)
                        put("codec", (f.codecs ?: f.sampleMimeType)?.let(::JsonPrimitive) ?: kotlinx.serialization.json.JsonNull)
                        put("selected", group.isTrackSelected(i))
                        // Side-loaded subtitles get ids like "0:..." from Media3.
                        put("external", kind == "subtitle" && (f.id?.contains(':') == true))
                    })
                }
            }
        }
        trackIndex = index
        emit(buildJsonObject {
            put("type", "tracksChanged")
            put("tracks", list)
        })
        _player.value?.let {
            maybeMatchFrameRate(it)
            reportPlaybackStats(it)
            reportTimelineChapters(it)
        } // the picture's format is known by now
    }

    /** Expose multi-window timeline titles as chapters when Media3 surfaces them. */
    private fun reportTimelineChapters(p: ExoPlayer) {
        val timeline = p.currentTimeline
        if (timeline.isEmpty || timeline.windowCount <= 1) return
        val window = androidx.media3.common.Timeline.Window()
        var offsetMs = 0L
        val raw = mutableListOf<Chapter>()
        for (i in 0 until timeline.windowCount) {
            timeline.getWindow(i, window)
            val dur = window.durationMs.takeIf { it != C.TIME_UNSET && it > 0 } ?: 0L
            val title = window.mediaItem.mediaMetadata.title?.toString()
            raw += Chapter(title = title, startMs = offsetMs, endMs = offsetMs + dur)
            offsetMs += dur
        }
        emitChapters(normalizeChapters(raw, offsetMs))
    }

    private fun emitChapters(chapters: List<Chapter>) {
        emit(buildJsonObject {
            put("type", "chaptersChanged")
            put("chapters", chaptersToJsonArray(chapters))
        })
    }

    private fun emit(o: JsonObject) {
        eventSink?.invoke((source?.tag(o) ?: o).toString())
    }

    private inline fun onMain(crossinline f: (ExoPlayer) -> Unit) {
        main.post { _player.value?.let { f(it) } }
    }

    companion object {
        private val urlPattern = Regex("""\b(?:[a-z][a-z0-9+.-]*://|magnet:)\S+""", RegexOption.IGNORE_CASE)

        /** Only loopback StreamProxy capability URLs may be handed to Media3 for external subtitles. */
        internal fun isLoopbackProxyUrl(raw: String): Boolean {
            val uri = runCatching { Uri.parse(raw) }.getOrNull() ?: return false
            val host = uri.host?.lowercase() ?: return false
            return uri.scheme.equals("http", ignoreCase = true) && (host == "127.0.0.1" || host == "localhost")
        }

        /** A message safe to show and store: error codes, never URLs (they can carry tokens). */
        fun describe(e: PlaybackException): String {
            val reason = when (e.errorCode) {
                PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS -> "The server refused the stream"
                PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
                PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "Couldn't reach the stream"
                PlaybackException.ERROR_CODE_IO_FILE_NOT_FOUND -> "The stream wasn't found"
                PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
                PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED,
                PlaybackException.ERROR_CODE_PARSING_MANIFEST_MALFORMED -> "This file format isn't supported"
                PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
                PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
                PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES -> "This TV can't decode this video"
                PlaybackException.ERROR_CODE_AUDIO_TRACK_INIT_FAILED -> "The audio format isn't supported"
                else -> "Playback failed"
            }
            val detail = (e.cause?.message ?: "").replace(urlPattern, "…").take(120)
            return if (detail.isBlank()) "$reason (${e.errorCodeName})" else "$reason (${e.errorCodeName}: $detail)"
        }
    }
}

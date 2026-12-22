package dev.nimbus.media.tv.player

import dev.nimbus.ffi.AddonSubtitleFile
import dev.nimbus.ffi.PlayerProperty
import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import dev.jdtech.mpv.MPVLib
import dev.nimbus.media.tv.core.AudioTuning
import dev.nimbus.media.tv.core.CoreJson
import dev.nimbus.media.tv.core.MediaSourceJson
import dev.nimbus.media.tv.core.SubtitleStyle
import kotlinx.coroutines.android.asCoroutineDispatcher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

/**
 * The Android side of the playback contract, backed by libmpv (the same engine
 * and the same event semantics as the desktop app). Needs Android 8.0+; see
 * [Players] for when Media3 is used instead.
 *
 * The Rust core calls these methods from its own threads. Each one hands its
 * work to the player's own thread and returns, and libmpv's callbacks (which
 * arrive on mpv's own thread) are bounced to it too, so all state here belongs
 * to that one thread. Like the desktop adapter, every `prepare` creates a
 * fresh mpv instance and `stop` destroys it.
 */
class MpvNativePlayer(context: Context) : TvPlayer {
    private val app = context.applicationContext
    /** Every call into mpv happens here: some wait for the network or the decoder, which would freeze the app's screen. */
    private val worker = Handler(HandlerThread("nimbus-mpv").apply { start() }.looper)
    private val emitLock = Any()

    @Volatile override var eventSink: ((String) -> Unit)? = null

    private val _subDelayMs = MutableStateFlow(0L)
    /** Current subtitle delay, for the UI's subtitle-timing buttons. */
    val subDelayMs: StateFlow<Long> = _subDelayMs

    private val _audioDelayMs = MutableStateFlow(0L)
    /** Current audio/video sync offset; positive plays the sound later than the picture. */
    val audioDelayMs: StateFlow<Long> = _audioDelayMs

    // ── worker-thread state ──
    private var mpv: MPVLib? = null
    /** Null below Android 8, where this player isn't used. */
    private val audioGuard = if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
        AudioGuard(app, worker, pause = { setFlag("pause", true) }, resume = { setFlag("pause", false) })
    } else {
        null
    }
    private var observer: MPVLib.EventObserver? = null
    private var logObserver: MPVLib.LogObserver? = null
    @Volatile private var session = 0
    /** Bumped by every prepare() and stop(), so a queued start that was overtaken does nothing. */
    private val prepareGen = AtomicInteger(0)
    @Volatile private var source: MediaSourceJson? = null
    /** The surface the screen has right now; the one field the main thread sets. */
    @Volatile private var surface: Surface? = null
    private var surfaceSize: String? = null
    private var voDetached = false

    private var loaded = false
    private var paused = false
    private var buffering = false
    private var eof = false
    private var failed = false
    /** Written straight from mpv's thread: it changes many times a second, and is only read when reporting. */
    @Volatile private var positionMs = 0L
    private var durationMs = 0L
    private var volume = 100.0
    private var muted = false
    private var lastState: String? = null
    private var lastError: String? = null
    /** Track ids we reported -> (kind, mpv's own id for that kind). */
    private var trackMap: Map<Long, Pair<String, Long>> = emptyMap()
    /** Subtitles that arrived before the video was open. */
    private val waitingSubtitles = mutableListOf<AddonSubtitleFile>()

    private val ticker = object : Runnable {
        override fun run() {
            reportPosition()
            worker.postDelayed(this, 1000)
        }
    }

    // ── NativePlayer ──

    override fun prepare(sourceJson: String) {
        val gen = prepareGen.incrementAndGet()
        val src = try {
            CoreJson.decodeFromString<MediaSourceJson>(sourceJson)
        } catch (_: Exception) {
            worker.post {
                if (gen != prepareGen.get()) return@post
                source = null // the failure isn't about the previous one
                fail("Invalid playback source")
            }
            return
        }
        worker.post { if (gen == prepareGen.get()) start(src) }
    }

    override fun play() { worker.post { audioGuard?.userChose(); setFlag("pause", false) } }
    override fun pause() { worker.post { audioGuard?.userChose(); setFlag("pause", true) } }

    override fun seek(positionMs: Long) {
        worker.post {
            val secs = "%.3f".format(java.util.Locale.ROOT, positionMs.coerceAtLeast(0) / 1000.0)
            runCatching { mpv?.command(arrayOf("seek", secs, "absolute")) }
        }
    }

    override fun selectAudioTrack(trackId: Long) {
        worker.post {
            val t = trackMap[trackId]?.takeIf { it.first == "audio" } ?: return@post
            runCatching { mpv?.setPropertyString("aid", t.second.toString()) }
        }
    }

    override fun selectSubtitleTrack(trackId: Long?) {
        worker.post {
            val value = if (trackId == null) "no" else trackMap[trackId]?.takeIf { it.first == "subtitle" }?.second?.toString() ?: return@post
            runCatching { mpv?.setPropertyString("sid", value) }
        }
    }

    override fun setSubtitleDelay(delayMs: Long) {
        worker.post { runCatching { mpv?.setPropertyDouble("sub-delay", delayMs / 1000.0) } }
    }

    override fun setVolume(volume: Double) {
        worker.post { runCatching { mpv?.setPropertyDouble("volume", volume.coerceIn(0.0, 130.0)) } }
    }

    override fun setMuted(muted: Boolean) {
        worker.post { setFlag("mute", muted) }
    }

    override fun setAudioDelay(delayMs: Long) {
        worker.post { runCatching { mpv?.setPropertyDouble("audio-delay", delayMs / 1000.0) } }
    }

    /** Subtitle style, audio and video tuning: the core works out the mpv values, each is applied on its own. */
    override fun setProperties(properties: List<PlayerProperty>) {
        worker.post {
            val m = mpv ?: return@post
            for (p in properties) {
                runCatching { m.setPropertyString(p.name, p.value) }.onFailure { Log.d(TAG, "mpv rejected property ${p.name}") }
            }
        }
    }

    override fun addSubtitleFile(path: String) {
        worker.post {
            // Local files only: sub-add would also accept a URL.
            val file = java.io.File(path)
            if (!file.isFile) return@post
            runCatching { mpv?.command(arrayOf("sub-add", file.absolutePath, "select", file.name)) }
        }
    }

    override fun addsSubtitlesWhilePlaying() = true

    override fun addSubtitle(subtitle: AddonSubtitleFile) {
        worker.post {
            if (subtitle.session != source?.session) return@post
            waitingSubtitles += subtitle
            if (loaded) addWaitingSubtitles()
        }
    }

    override fun stop() {
        prepareGen.incrementAndGet()
        worker.post {
            teardown()
            resetPlaybackState()
            lastState = null
        }
    }

    // ── surface (called by the UI's SurfaceView, on the main thread) ──

    fun attachSurface(s: Surface) {
        surface = s
        worker.post {
            // Already gone again: detachSurface skips the queue.
            if (surface === s) mpv?.let { applySurface(it, s) }
        }
    }

    fun surfaceSize(width: Int, height: Int) {
        worker.post {
            val size = "${width}x$height"
            surfaceSize = size
            mpv?.let { m -> runCatching { m.setPropertyString("android-surface-size", size) } }
        }
    }

    /**
     * Must release the surface before returning: Android frees it right after this callback. The wait has a limit, because
     * the system closes an app whose main thread doesn't answer for 5 seconds.
     */
    fun detachSurface() {
        surface = null
        val released = CountDownLatch(1)
        // Ahead of whatever else is queued (a start or a stop can take a while, and neither needs this surface).
        worker.postAtFrontOfQueue {
            mpv?.let { m ->
                runCatching {
                    m.setPropertyString("vo", "null")
                    m.setOptionString("force-window", "no")
                    m.detachSurface()
                }
                voDetached = true
            }
            released.countDown()
        }
        if (!released.await(SURFACE_WAIT_MS, TimeUnit.MILLISECONDS)) Log.w(TAG, "mpv was slow to release the surface")
    }

    private fun applySurface(m: MPVLib, s: Surface) {
        runCatching {
            m.attachSurface(s)
            m.setOptionString("force-window", "yes")
            if (voDetached) {
                m.setPropertyString("vo", "gpu")
                voDetached = false
            }
            surfaceSize?.let { m.setPropertyString("android-surface-size", it) }
        }
    }

    // ── session ──

    private fun start(src: MediaSourceJson) {
        teardown()
        resetPlaybackState()
        lastState = null
        source = src
        val id = ++session

        val m = try {
            MPVLib.create(app) ?: error("libmpv returned no player")
        } catch (t: Throwable) {
            Log.e(TAG, "mpv create failed", t)
            fail("The video player couldn't start")
            return
        }
        mpv = m
        // With no surface yet (the player screen isn't up, or the app is in the background) mpv must not open its video
        // output: it fails, and the picture stays black once there is a surface.
        val showing = surface != null
        try {
            val visibility = listOfNotNull(
                if (showing) null else "vo" to "null",
                if (AppVisibility.visible) null else "pause" to "yes",
            )
            for ((k, v) in options(src) + visibility) {
                if (m.setOptionString(k, v) < 0) Log.d(TAG, "mpv rejected option $k")
            }
            m.init()
        } catch (t: Throwable) {
            Log.e(TAG, "mpv init failed", t)
            teardown()
            fail("The video player couldn't start")
            return
        }
        val obs = Observer(id)
        val log = LogObserver(id)
        observer = obs
        logObserver = log
        m.addObserver(obs)
        m.addLogObserver(log)
        val F = MPVLib.MpvFormat
        for ((name, fmt) in listOf(
            "time-pos" to F.MPV_FORMAT_DOUBLE,
            "duration" to F.MPV_FORMAT_DOUBLE,
            "pause" to F.MPV_FORMAT_FLAG,
            "paused-for-cache" to F.MPV_FORMAT_FLAG,
            "eof-reached" to F.MPV_FORMAT_FLAG,
            "track-list" to F.MPV_FORMAT_NONE,
            "aid" to F.MPV_FORMAT_NONE,
            "sid" to F.MPV_FORMAT_NONE,
            "volume" to F.MPV_FORMAT_DOUBLE,
            "mute" to F.MPV_FORMAT_FLAG,
            "sub-delay" to F.MPV_FORMAT_DOUBLE,
            "audio-delay" to F.MPV_FORMAT_DOUBLE,
        )) m.observeProperty(name, fmt)

        voDetached = !showing
        surface?.let { applySurface(m, it) }
        recompute() // "buffering"
        try {
            m.command(arrayOf("loadfile", src.url, "replace"))
        } catch (t: Throwable) {
            Log.e(TAG, "loadfile failed", t)
            fail("Couldn't start this stream")
        }
    }

    /** Invalidates mpv's callbacks, then destroys the instance (frees the hardware decoder). */
    private fun teardown() {
        session++
        worker.removeCallbacks(ticker)
        audioGuard?.release()
        val m = mpv ?: return
        mpv = null
        runCatching { observer?.let(m::removeObserver) }
        runCatching { logObserver?.let(m::removeLogObserver) }
        runCatching { m.detachSurface() }
        runCatching { m.destroy() }
        observer = null
        logObserver = null
        voDetached = false
    }

    private fun resetPlaybackState() {
        loaded = false; paused = false; buffering = false; eof = false; failed = false
        positionMs = 0; durationMs = 0
        lastError = null
        trackMap = emptyMap()
        waitingSubtitles.clear()
        _subDelayMs.value = 0
        _audioDelayMs.value = 0
    }

    /** The settings screen's subtitle look, as mpv options. Later options win, so these override the defaults above. */
    private fun subtitleOptions(s: SubtitleStyle): List<Pair<String, String>> {
        val color = if (Regex("#[0-9A-Fa-f]{6}").matches(s.color)) s.color.uppercase() else "#FFFFFF"
        val font = s.font.trim().takeIf { it.isNotEmpty() && it.length <= 64 && it.all { c -> c.isLetterOrDigit() || c in " -_.()" } }
        return listOfNotNull(
            "sub-scale" to "%.2f".format(java.util.Locale.ROOT, s.sizePercent.coerceIn(50, 200) / 100.0),
            "sub-pos" to s.position.coerceIn(0, 100).toString(),
            "sub-outline-size" to s.outline.coerceIn(0, 10).toString(),
            "sub-shadow-offset" to s.shadow.coerceIn(0, 10).toString(),
            "sub-border-style" to if (s.background) "background-box" else "outline-and-shadow",
            "sub-back-color" to if (s.background) "#A0000000" else "#00000000",
            "sub-color" to color,
            font?.let { "sub-font" to it },
        )
    }

    /** Stereo downmix and the two sound-processing filters. A libmpv without a filter rejects it and the option is just skipped. */
    private fun audioOptions(a: AudioTuning): List<Pair<String, String>> = listOfNotNull(
        "audio-channels" to if (a.downmix) "stereo" else "auto-safe",
        when (a.processing) {
            "normalize" -> "af" to "lavfi=[dynaudnorm=f=250:g=15:m=8]"
            "night" -> "af" to "lavfi=[acompressor=threshold=0.05:ratio=6:attack=20:release=300:makeup=2,alimiter=limit=0.95]"
            else -> null
        },
    )

    private fun options(src: MediaSourceJson): List<Pair<String, String>> {
        val o = mutableListOf(
            // Only what a media player needs: no scripts, no youtube-dl, no auto-loading files.
            "ytdl" to "no", "sub-auto" to "no", "audio-file-auto" to "no", "cover-art-auto" to "no",
            "load-unsafe-playlists" to "no",
            // Streams may only use network protocols: a hostile HLS playlist must not read local files.
            "stream-lavf-o" to NETWORK_PROTOCOLS, "demuxer-lavf-o" to NETWORK_PROTOCOLS,
            // Pause at the end instead of closing, so the end of a file is told apart from a failure.
            "keep-open" to "yes",
            "cache" to "yes", "demuxer-max-bytes" to "48MiB", "demuxer-max-back-bytes" to "24MiB",
            // After running dry, wait for a few seconds of video before resuming (fewer, longer pauses).
            // Both come from the settings below; the cache size is deliberately not: a TV keeps this smaller one.
            "cache-pause-wait" to src.tuning.buffer.resumeAfterSecs.coerceIn(0, 30).toString(),
            "network-timeout" to src.tuning.buffer.networkTimeoutSecs.coerceIn(5, 120).toString(),
            "sid" to "no",
            // Video out: the Surface from the UI, hardware decoding where the TV supports it.
            "vo" to "gpu", "gpu-context" to "android", "opengl-es" to "yes",
            "hwdec" to "mediacodec,mediacodec-copy",
            "hwdec-codecs" to "h264,hevc,mpeg4,mpeg2video,vp8,vp9,av1",
            "ao" to "audiotrack,opensles",
            // The app draws every control; mpv shows only video.
            "osc" to "no", "osd-level" to "0", "input-default-bindings" to "no", "background-color" to "#000000",
            // Subtitle fonts come from the system.
            "sub-fonts-dir" to "/system/fonts", "sub-font" to "Roboto",
            "tls-verify" to "yes",
        )
        CaBundle.file(app)?.let { o += "tls-ca-file" to it.absolutePath }
        o += subtitleOptions(src.tuning.subtitles)
        o += audioOptions(src.tuning.audio)
        if (src.audioLanguages.isNotEmpty()) o += "alang" to src.audioLanguages.joinToString(",")
        if (src.subtitleLanguages.isNotEmpty()) {
            o += "slang" to src.subtitleLanguages.joinToString(",")
            o += "sid" to "auto"
        }
        src.startMs?.takeIf { it > 0 }?.let { o += "start" to "%.3f".format(java.util.Locale.ROOT, it / 1000.0) }
        val extra = mutableListOf<String>()
        for (h in src.headers) {
            val value = h.value.replace('\r', ' ').replace('\n', ' ') // a header value stays on one line
            when (h.name.lowercase()) {
                "user-agent" -> o += "user-agent" to value
                "referer" -> o += "referrer" to value
                else -> extra += "${canonicalHeader(h.name)}: $value"
            }
        }
        // One list option, each entry prefixed with its byte length (`%len%`) so commas in a value stay literal.
        if (extra.isNotEmpty()) o += "http-header-fields" to extra.joinToString(",") { "%${it.toByteArray().size}%$it" }
        return o
    }

    private fun canonicalHeader(name: String) =
        name.lowercase().split('-').joinToString("-") { p -> p.replaceFirstChar { it.uppercase() } }

    private fun setFlag(name: String, value: Boolean) {
        runCatching { mpv?.setPropertyBoolean(name, value) }
    }

    // ── events from mpv (already on the worker thread, for the current session) ──

    private inner class Observer(private val id: Int) : MPVLib.EventObserver {
        private fun post(f: () -> Unit) { worker.post { if (id == session) f() } }
        override fun eventProperty(property: String) = post { onProperty(property, null) }
        override fun eventProperty(property: String, value: Long) = post { onProperty(property, value) }
        override fun eventProperty(property: String, value: Double) {
            if (property != "time-pos") post { onProperty(property, value) } else if (id == session) positionMs = (value * 1000).toLong().coerceAtLeast(0)
        }
        override fun eventProperty(property: String, value: Boolean) = post { onProperty(property, value) }
        override fun eventProperty(property: String, value: String) = post { onProperty(property, value) }
        override fun event(eventId: Int) = post { onEvent(eventId) }
    }

    private inner class LogObserver(private val id: Int) : MPVLib.LogObserver {
        override fun logMessage(prefix: String, level: Int, text: String) {
            if (level > MPVLib.MpvLogLevel.MPV_LOG_LEVEL_ERROR) return
            val msg = sanitize(text.trim())
            worker.post { if (id == session && msg.isNotBlank()) lastError = msg }
        }
    }

    private fun onProperty(name: String, value: Any?) {
        when (name) {
            "duration" -> (value as? Double)?.let { durationMs = (it * 1000).toLong().coerceAtLeast(0) }
            "pause" -> (value as? Boolean)?.let {
                paused = it
                recompute()
                if (loaded) reportPosition()
            }
            "paused-for-cache" -> (value as? Boolean)?.let { buffering = it; recompute() }
            "eof-reached" -> (value as? Boolean)?.let {
                eof = it
                if (it) reportPosition()
                recompute()
            }
            "track-list", "aid", "sid" -> reportTracks()
            "volume" -> (value as? Double)?.let { volume = it; reportVolume() }
            "mute" -> (value as? Boolean)?.let { muted = it; reportVolume() }
            "sub-delay" -> (value as? Double)?.let {
                val ms = Math.round(it * 1000)
                _subDelayMs.value = ms
                emit(buildJsonObject {
                    put("type", "subtitleDelayChanged")
                    put("delayMs", ms)
                })
            }
            "audio-delay" -> (value as? Double)?.let {
                val ms = Math.round(it * 1000)
                _audioDelayMs.value = ms
                emit(buildJsonObject {
                    put("type", "audioDelayChanged")
                    put("delayMs", ms)
                })
            }
        }
    }

    private fun onEvent(id: Int) {
        val E = MPVLib.MpvEvent
        when (id) {
            E.MPV_EVENT_START_FILE -> recompute()
            E.MPV_EVENT_FILE_LOADED -> {
                loaded = true
                addWaitingSubtitles()
                recompute()
            }
            E.MPV_EVENT_PLAYBACK_RESTART, E.MPV_EVENT_SEEK -> if (loaded) reportPosition()
            // With keep-open the end of a file never closes it, so a close we
            // didn't ask for is a failure (can't open, or the stream broke).
            E.MPV_EVENT_END_FILE -> if (!eof && !failed) fail(lastError ?: "Couldn't play this stream")
        }
    }

    /** Files on disk by now, so this is quick. mpv takes them once the video is open. */
    private fun addWaitingSubtitles() {
        val m = mpv ?: return
        for (s in waitingSubtitles) {
            // Adding a track doesn't re-run mpv's slang selection, so the preferred one is selected here, unless a track
            // (an embedded one in a preferred language, say) is already showing.
            val sid = runCatching { m.getPropertyString("sid") }.getOrNull()
            val nothingShowing = sid == null || sid == "no" || sid == "auto"
            val flag = if (s.select && nothingShowing) "select" else "auto"
            runCatching { m.command(arrayOf("sub-add", s.path, flag, s.title, s.lang)) }.onFailure { Log.w(TAG, "subtitle not added") }
        }
        waitingSubtitles.clear()
    }

    // ── stats ──

    /**
     * What mpv is doing right now, for the stats overlay. Read on demand (about once a second while the overlay is
     * open), so nothing runs when it isn't. Anything mpv doesn't report is null.
     */
    suspend fun readStats(): TvStats? = withContext(worker.asCoroutineDispatcher()) {
        val m = mpv ?: return@withContext null
        fun str(name: String) = runCatching { m.getPropertyString(name) }.getOrNull()?.takeIf { it.isNotBlank() && it != "no" }
        fun num(name: String) = str(name)?.toDoubleOrNull()
        val w = num("video-params/w")?.toInt()
        val h = num("video-params/h")?.toInt()
        val gamma = str("video-params/gamma")
        TvStats(
            decoder = str("hwdec-current"),
            codec = str("video-format"),
            size = if (w != null && h != null && w > 0 && h > 0) "${w}×$h" else null,
            fps = num("estimated-vf-fps") ?: num("container-fps"),
            videoKbps = num("video-bitrate")?.let { (it / 1000).toLong() },
            audioKbps = num("audio-bitrate")?.let { (it / 1000).toLong() },
            hdr = when (gamma) { "pq" -> "HDR10 / PQ"; "hlg" -> "HLG"; null -> null; else -> "SDR" },
            dropped = num("frame-drop-count")?.toLong(),
            decoderDropped = num("decoder-frame-drop-count")?.toLong(),
            bufferedSecs = num("demuxer-cache-duration"),
            speedKbps = num("cache-speed")?.let { (it / 1000).toLong() },
        )
    }

    // ── reporting ──

    private fun recompute() {
        val st = when {
            failed -> "failed"
            eof -> "ended"
            !loaded || buffering -> "buffering"
            paused -> "paused"
            else -> "playing"
        }
        if (st == lastState) return
        lastState = st
        emit(buildJsonObject {
            put("type", "stateChanged")
            put("state", st)
        })
        worker.removeCallbacks(ticker)
        if (st == "playing") {
            worker.postDelayed(ticker, 1000)
            audioGuard?.playing()
        }
    }

    private fun fail(message: String) {
        failed = true
        emit(buildJsonObject {
            put("type", "error")
            put("message", message)
        })
        recompute()
    }

    private fun reportPosition() {
        emit(buildJsonObject {
            put("type", "position")
            put("positionMs", positionMs)
            put("durationMs", durationMs)
        })
    }

    private fun reportVolume() {
        emit(buildJsonObject {
            put("type", "volumeChanged")
            put("volume", volume)
            put("muted", muted)
        })
    }

    private fun reportTracks() {
        val m = mpv ?: return
        val raw = runCatching { m.getPropertyString("track-list") }.getOrNull() ?: return
        val items = (runCatching { CoreJson.parseToJsonElement(raw) }.getOrNull() as? JsonArray) ?: return
        val map = HashMap<Long, Pair<String, Long>>()
        var next = 1L
        val list = buildJsonArray {
            for (el in items) {
                val t = el as? JsonObject ?: continue
                val kind = when (t.str("type")) {
                    "video" -> "video"
                    "audio" -> "audio"
                    "sub" -> "subtitle"
                    else -> continue
                }
                val mpvId = (t["id"] as? JsonPrimitive)?.longOrNull ?: continue
                val id = next++
                map[id] = kind to mpvId
                add(buildJsonObject {
                    put("id", id)
                    put("kind", kind)
                    putNullable("title", t.str("title"))
                    putNullable("lang", t.str("lang"))
                    putNullable("codec", t.str("codec"))
                    put("selected", (t["selected"] as? JsonPrimitive)?.booleanOrNull ?: false)
                    put("external", (t["external"] as? JsonPrimitive)?.booleanOrNull ?: false)
                })
            }
        }
        trackMap = map
        emit(buildJsonObject {
            put("type", "tracksChanged")
            put("tracks", list)
        })
    }

    private fun JsonObject.str(key: String): String? = (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
    private fun JsonObjectBuilder.putNullable(key: String, v: String?) {
        put(key, if (v == null) JsonNull else JsonPrimitive(v))
    }

    private fun emit(o: JsonObject) {
        val json = (source?.tag(o) ?: o).toString()
        synchronized(emitLock) { eventSink?.invoke(json) }
    }

    companion object {
        private const val TAG = "NimbusMpv"
        private const val SURFACE_WAIT_MS = 3_000L
        private const val NETWORK_PROTOCOLS = "protocol_whitelist=[http,https,tcp,tls,crypto,hls,data,httpproxy]"
        private val urlPattern = Regex("""\b[a-z][a-z0-9+.-]*://\S+""", RegexOption.IGNORE_CASE)

        /** A message safe to show and store: never a URL (they can carry tokens). */
        fun sanitize(s: String): String = s.replace(urlPattern, "…").take(160)
    }
}

/** A snapshot of playback numbers from mpv. Every field is optional: mpv only reports what it knows. */
data class TvStats(
    val decoder: String?,
    val codec: String?,
    val size: String?,
    val fps: Double?,
    val videoKbps: Long?,
    val audioKbps: Long?,
    val hdr: String?,
    val dropped: Long?,
    val decoderDropped: Long?,
    val bufferedSecs: Double?,
    val speedKbps: Long?,
)

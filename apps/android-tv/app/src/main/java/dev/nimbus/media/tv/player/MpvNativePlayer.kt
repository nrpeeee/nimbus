package dev.nimbus.media.tv.player

import dev.nimbus.ffi.AddonSubtitleFile
import dev.nimbus.ffi.PlayerProperty
import android.content.Context
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.view.Surface
import android.view.Window
import java.lang.ref.WeakReference
import dev.jdtech.mpv.MPVLib
import dev.nimbus.media.tv.core.Chapter
import dev.nimbus.media.tv.core.CoreJson
import dev.nimbus.media.tv.core.MediaSourceJson
import dev.nimbus.media.tv.core.chaptersToJsonArray
import dev.nimbus.media.tv.core.normalizeChapters
import dev.nimbus.media.tv.core.parseMpvChapters
import kotlinx.coroutines.android.asCoroutineDispatcher
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonObjectBuilder
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put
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
    /** Dedicated thread for blocking native `MPVLib.destroy()` so it never blocks `detachSurface()` or `worker`. */
    private val destroyer = Handler(HandlerThread("nimbus-mpv-destroy").apply { start() }.looper)
    /** Guards `mpv` handle publication, `surface`, and surface attach/detach (never held across `m.destroy()`). */
    private val surfaceLock = Any()
    private val emitLock = Any()

    @Volatile override var eventSink: ((String) -> Unit)? = null
    @Volatile override var statsSink: ((String) -> Unit)? = null
    override val engineName: String = "libmpv"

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
    @Volatile private var hostWindow: WeakReference<Window>? = null
    private val frameRateMatcher = FrameRateMatcher()
    private var surfaceSize: String? = null
    private var voDetached = false
    /** The video track to go back to after playing the sound alone; null while the picture is on. */
    private var parkedVideo: String? = null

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
    private var chapters: List<Chapter> = emptyList()
    /** Subtitles that arrived before the video was open. */
    private val waitingSubtitles = mutableListOf<AddonSubtitleFile>()

    private val ticker = object : Runnable {
        override fun run() {
            reportPosition()
            worker.postDelayed(this, 1000)
        }
    }

    /**
     * Download speed and read-ahead, once a second while a video is open, so the core can rank sources by them. The
     * decoder, codec and dropped frames go along, for the core's compatibility check.
     */
    private val netTicker = object : Runnable {
        override fun run() {
            reportNetStats()
            reportPlaybackStats()
            worker.postDelayed(this, 1000)
        }
    }

    /** The resume jump lands on a keyframe (see the core's options); exact seeking comes back after it. */
    private var resumeJumpPending = false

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
            // A VobSub .idx needs its sibling .sub picture file next to it.
            if (file.extension.equals("idx", ignoreCase = true) && !java.io.File(file.parentFile, "${file.nameWithoutExtension}.sub").isFile) {
                Log.w(TAG, "VobSub .sub missing for ${file.name}")
                return@post
            }
            val title = displaySubtitleTitle(file.name)
            runCatching { mpv?.command(arrayOf("sub-add", file.absolutePath, "select", title)) }
                .onFailure { Log.w(TAG, "subtitle file not added: ${file.name}") }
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

    override fun attachWindow(window: Window?) {
        hostWindow = window?.let(::WeakReference)
    }

    // ── surface (called by the UI's SurfaceView, on the main thread) ──

    fun attachSurface(s: Surface) {
        synchronized(surfaceLock) { surface = s }
        worker.post {
            var attached = false
            synchronized(surfaceLock) {
                if (surface === s) {
                    mpv?.let {
                        applySurfaceLocked(it, s)
                        attached = true
                    }
                }
            }
            if (attached && loaded && source?.tuning?.matchFrameRate == true) {
                val fps = runCatching { mpv?.getPropertyString("container-fps")?.toFloatOrNull() }.getOrNull()
                if (fps != null && fps.isFinite() && fps > 0f) {
                    frameRateMatcher.apply(fps, s, hostWindow?.get())
                } else {
                    frameRateMatcher.reapplyOnSurface(s, hostWindow?.get())
                }
            }
        }
    }

    fun surfaceSize(width: Int, height: Int) {
        worker.post {
            val size = "${width}x$height"
            synchronized(surfaceLock) {
                surfaceSize = size
                mpv?.let { m -> runCatching { m.setPropertyString("android-surface-size", size) } }
            }
        }
    }

    /**
     * Releases the surface synchronously before returning to `SurfaceHolder.Callback.surfaceDestroyed`,
     * because Android frees the `ANativeWindow` immediately afterward. Blocking `m.destroy()` runs on
     * [destroyer] only after `mpv` is cleared and detached under [surfaceLock], so this never queues
     * behind teardown or times out while libmpv is still rendering to the freed surface.
     */
    fun detachSurface() {
        synchronized(surfaceLock) {
            surface = null
            mpv?.let { m ->
                runCatching {
                    m.setPropertyString("vo", "null")
                    m.setOptionString("force-window", "no")
                    m.detachSurface()
                }
                voDetached = true
            }
        }
    }

    /** With the screen off there is nothing to draw, so the video isn't decoded either. */
    fun showPicture(on: Boolean) {
        worker.post {
            val m = mpv ?: return@post
            if (on) {
                parkedVideo?.let { runCatching { m.setPropertyString("vid", it) } }
                parkedVideo = null
            } else if (parkedVideo == null) {
                val vid = runCatching { m.getPropertyString("vid") }.getOrNull()?.takeIf { it.toIntOrNull() != null } ?: return@post
                parkedVideo = vid
                runCatching { m.setPropertyString("vid", "no") }
            }
        }
    }

    private fun applySurfaceLocked(m: MPVLib, s: Surface) {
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
        resumeJumpPending = (src.startMs ?: 0) > 0
        val id = ++session

        val m = try {
            MPVLib.create(app) ?: error("libmpv returned no player")
        } catch (t: Throwable) {
            Log.e(TAG, "mpv create failed", t)
            fail("The video player couldn't start")
            return
        }
        // With no surface yet (the player screen isn't up, or the app is in the background) mpv must not open its video
        // output: it fails, and the picture stays black once there is a surface.
        val showing = synchronized(surfaceLock) { surface != null }
        try {
            val visibility = listOfNotNull(
                if (showing) null else "vo" to "null",
                if (AppVisibility.mayPlay) null else "pause" to "yes",
                if (AppVisibility.listening) "vid" to "no" else null,
            )
            // The next episode, started while only the sound is on.
            if (AppVisibility.listening) parkedVideo = "1"
            for ((k, v) in options(src) + visibility) {
                if (m.setOptionString(k, v) < 0) Log.d(TAG, "mpv rejected option $k")
            }
            m.init()
        } catch (t: Throwable) {
            Log.e(TAG, "mpv init failed", t)
            destroyer.post { runCatching { m.destroy() } }
            fail("The video player couldn't start")
            return
        }
        val obs = Observer(id)
        val log = LogObserver(id)
        synchronized(surfaceLock) {
            mpv = m
            observer = obs
            logObserver = log
            m.addObserver(obs)
            m.addLogObserver(log)
            voDetached = !showing
            val currentSurface = surface
            if (currentSurface != null) {
                applySurfaceLocked(m, currentSurface)
            } else if (showing) {
                // Surface was destroyed while m.init() was running; keep VO detached.
                runCatching {
                    m.setPropertyString("vo", "null")
                    m.setOptionString("force-window", "no")
                }
                voDetached = true
            }
        }
        val F = MPVLib.MpvFormat
        for ((name, fmt) in listOf(
            "time-pos" to F.MPV_FORMAT_DOUBLE,
            "duration" to F.MPV_FORMAT_DOUBLE,
            "pause" to F.MPV_FORMAT_FLAG,
            "paused-for-cache" to F.MPV_FORMAT_FLAG,
            "eof-reached" to F.MPV_FORMAT_FLAG,
            "track-list" to F.MPV_FORMAT_NONE,
            "chapter-list" to F.MPV_FORMAT_NONE,
            "aid" to F.MPV_FORMAT_NONE,
            "sid" to F.MPV_FORMAT_NONE,
            "volume" to F.MPV_FORMAT_DOUBLE,
            "mute" to F.MPV_FORMAT_FLAG,
            "sub-delay" to F.MPV_FORMAT_DOUBLE,
            "audio-delay" to F.MPV_FORMAT_DOUBLE,
        )) m.observeProperty(name, fmt)

        recompute() // "buffering"
        try {
            m.command(arrayOf("loadfile", src.url, "replace"))
        } catch (t: Throwable) {
            Log.e(TAG, "loadfile failed", t)
            fail("Couldn't start this stream")
        }
    }

    /** Detaches surface and invalidates callbacks immediately, then offloads blocking `destroy()` to [destroyer]. */
    private fun teardown() {
        session++
        worker.removeCallbacks(ticker)
        worker.removeCallbacks(netTicker)
        audioGuard?.release()
        val currentSurface = synchronized(surfaceLock) { surface }
        frameRateMatcher.restore(currentSurface, hostWindow?.get())
        val m = synchronized(surfaceLock) {
            val cur = mpv ?: return
            mpv = null
            runCatching { observer?.let(cur::removeObserver) }
            runCatching { logObserver?.let(cur::removeLogObserver) }
            runCatching {
                cur.setPropertyString("vo", "null")
                cur.setOptionString("force-window", "no")
                cur.detachSurface()
            }
            observer = null
            logObserver = null
            voDetached = false
            cur
        }
        destroyer.post { runCatching { m.destroy() } }
    }

    private fun resetPlaybackState() {
        loaded = false; paused = false; buffering = false; eof = false; failed = false
        positionMs = 0; durationMs = 0
        lastError = null
        parkedVideo = null
        trackMap = emptyMap()
        chapters = emptyList()
        waitingSubtitles.clear()
        _subDelayMs.value = 0
        _audioDelayMs.value = 0
    }

    /** The core works these out, the same way as on the desktop. Only the certificate file is this app's to add. */
    private fun options(src: MediaSourceJson): List<Pair<String, String>> {
        val o = src.mpvOptions.map { it.name to it.value }
        val ca = CaBundle.file(app) ?: return o
        return o + ("tls-ca-file" to ca.absolutePath)
    }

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
            "duration" -> (value as? Double)?.let {
                val dur = (it * 1000).toLong().coerceAtLeast(0)
                durationMs = dur
                if (chapters.isNotEmpty()) {
                    val reclassified = normalizeChapters(chapters, dur)
                    if (reclassified != chapters) {
                        chapters = reclassified
                        emitChapters()
                    }
                }
            }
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
            "chapter-list" -> reportChapters()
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
                if (source?.tuning?.matchFrameRate == true) {
                    val fps = runCatching { mpv?.getPropertyString("container-fps")?.toFloatOrNull() }.getOrNull()
                    if (fps != null && fps.isFinite() && fps > 0f) {
                        val currentSurface = synchronized(surfaceLock) { surface }
                        frameRateMatcher.apply(fps, currentSurface, hostWindow?.get())
                    }
                }
                addWaitingSubtitles()
                recompute()
                worker.removeCallbacks(netTicker)
                worker.post(netTicker)
            }
            E.MPV_EVENT_PLAYBACK_RESTART -> {
                if (resumeJumpPending) {
                    resumeJumpPending = false
                    runCatching { mpv?.setPropertyString("hr-seek", "absolute") }
                }
                if (loaded) reportPosition()
            }
            E.MPV_EVENT_SEEK -> if (loaded) reportPosition()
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

    private fun reportNetStats() {
        val m = mpv ?: return
        fun str(name: String) = runCatching { m.getPropertyString(name) }.getOrNull()
        // Both read as 0 when mpv doesn't report them (a local file, for example).
        val cache = str("demuxer-cache-state")?.let { runCatching { CoreJson.parseToJsonElement(it) as? JsonObject }.getOrNull() }
        val rate = (cache?.get("raw-input-rate") as? JsonPrimitive)?.doubleOrNull ?: str("cache-speed")?.toDoubleOrNull() ?: 0.0
        val secs = str("demuxer-cache-duration")?.toDoubleOrNull() ?: 0.0
        emit(buildJsonObject {
            put("type", "netStats")
            put("bytesPerSec", Math.round(rate.coerceAtLeast(0.0)))
            put("bufferedMs", Math.round(secs.coerceAtLeast(0.0) * 1000))
        })
    }

    /**
     * Push what mpv says about the video to the core (a cached snapshot, read there without asking this player), the
     * same numbers the desktop player gives. Runs on the worker thread, where mpv is read anyway.
     */
    private fun reportPlaybackStats() {
        val sink = statsSink ?: return
        val m = mpv ?: return
        // Unlike `readStats`, a literal "no" is kept: for `hwdec-current` it means software decoding.
        fun raw(name: String) = runCatching { m.getPropertyString(name) }.getOrNull()?.takeIf { it.isNotBlank() }
        fun str(name: String) = raw(name)?.takeIf { it != "no" }
        fun num(name: String) = str(name)?.toDoubleOrNull()
        val stats = playbackStatsJson(
            engine = engineName,
            videoOutput = str("current-vo"),
            hwdec = raw("hwdec-current"),
            videoCodec = str("video-format"),
            width = num("video-params/w")?.toInt(),
            height = num("video-params/h")?.toInt(),
            fps = num("container-fps"),
            displayFps = num("estimated-vf-fps"),
            videoBitrate = num("video-bitrate")?.toLong(),
            audioCodec = str("audio-codec-name"),
            audioBitrate = num("audio-bitrate")?.toLong(),
            audioChannels = str("audio-params/hr-channels"),
            audioOutChannels = str("audio-out-params/hr-channels"),
            gamma = str("video-params/gamma"),
            container = str("file-format"),
            droppedFrames = num("frame-drop-count")?.toLong(),
            decoderDroppedFrames = num("decoder-frame-drop-count")?.toLong(),
        )
        val json = (source?.tag(stats) ?: stats).toString()
        synchronized(emitLock) { sink(json) }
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

    private fun reportChapters() {
        val m = mpv ?: return
        val raw = runCatching { m.getPropertyString("chapter-list") }.getOrNull()
        val parsed = parseMpvChapters(raw, durationMs)
        if (parsed != chapters) {
            chapters = parsed
            emitChapters()
        }
    }

    private fun emitChapters() {
        emit(buildJsonObject {
            put("type", "chaptersChanged")
            put("chapters", chaptersToJsonArray(chapters))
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

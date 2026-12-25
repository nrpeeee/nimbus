package dev.nimbus.media.tv.ui.phone

import dev.nimbus.media.tv.core.attempt
import android.app.Activity
import android.content.Context
import android.content.ContextWrapper
import android.content.pm.ActivityInfo
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.OptIn
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.PlayerView
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.Track
import dev.nimbus.media.tv.player.ExoNativePlayer
import dev.nimbus.media.tv.player.MpvNativePlayer
import dev.nimbus.media.tv.player.TvPlayer
import dev.nimbus.media.tv.player.importPickedSubtitles
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.PlayStart
import dev.nimbus.media.tv.ui.PlaybackEvents
import dev.nimbus.media.tv.ui.components.ProgressLine
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.episodeLabel
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.screens.MpvSurface
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private const val COUNTDOWN_S = 10
private const val SEEK_STEP_MS = 10_000L

private fun Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

private fun trackLabel(t: Track): String =
    (listOfNotNull(t.title?.takeIf { it.isNotBlank() }, t.lang?.takeIf { it.isNotBlank() }, t.codec?.takeIf { it.isNotBlank() })
        .joinToString(" · ").ifBlank { "Track ${t.id}" }) + if (t.selected) "  ✓" else ""

@OptIn(UnstableApi::class)
@Composable
fun PhonePlayer(core: Core, native: TvPlayer, appScope: CoroutineScope, onPlaybackActive: (Boolean) -> Unit) {
    val nav = LocalNav.current
    val c = Neon.c
    val context = LocalContext.current
    val view = LocalView.current
    val mpv = native as? MpvNativePlayer
    val exoFlow = remember(native) { (native as? ExoNativePlayer)?.player ?: MutableStateFlow<ExoPlayer?>(null) }
    val exo by exoFlow.collectAsStateWithLifecycle()

    var nowPlaying by remember { mutableStateOf<NowPlayingInfo?>(null) }
    var state by remember { mutableStateOf("buffering") }
    var error by remember { mutableStateOf<String?>(null) }
    var position by remember { mutableLongStateOf(0L) }
    var duration by remember { mutableLongStateOf(0L) }
    var autoplayNext by remember { mutableStateOf(true) }
    var controls by remember { mutableStateOf(true) }
    var touch by remember { mutableLongStateOf(0L) }
    var panel by remember { mutableStateOf(false) }
    var sources by remember { mutableStateOf(false) }
    var watchOnTv by remember { mutableStateOf(false) }
    var remoteStatus by remember { mutableStateOf<dev.nimbus.media.tv.core.RemotePlaybackStatus?>(null) }
    var tracks by remember { mutableStateOf<List<Track>>(emptyList()) }
    var dragging by remember { mutableStateOf<Float?>(null) }
    val subtitlePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        appScope.launch {
            importPickedSubtitles(context, core, uris)
                .onSuccess { msg ->
                    nav.toast(msg)
                    delay(300)
                    attempt { core.playerState().snapshot.tracks }.onSuccess { tracks = it }
                }
                .onFailure { nav.toast(it.userMessage(), true) }
        }
    }
    val nextStart = remember { PlayStart(appScope) { core.stop() } }
    val startingNext = nextStart.pending != null
    DisposableEffect(Unit) { onDispose { nextStart.leave() } }
    var refresh by remember { mutableStateOf(0) }
    var inPip by remember { mutableStateOf(context.findActivity()?.isInPictureInPictureMode == true) }

    LaunchedEffect(nowPlaying, state, error) {
        onPlaybackActive(nowPlaying != null && error == null && state != "failed" && state != "ended")
    }
    DisposableEffect(Unit) { onDispose { onPlaybackActive(false) } }

    // Landscape and full screen while watching; back to normal afterwards.
    DisposableEffect(Unit) {
        val activity = context.findActivity()
        val prev = activity?.requestedOrientation ?: ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
        activity?.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        val controller = activity?.window?.let { WindowCompat.getInsetsController(it, view) }
        controller?.systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        controller?.hide(WindowInsetsCompat.Type.systemBars())
        onDispose {
            controller?.show(WindowInsetsCompat.Type.systemBars())
            activity?.requestedOrientation = if (prev == ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE) ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED else prev
        }
    }

    LaunchedEffect(Unit) {
        val activity = context.findActivity() ?: return@LaunchedEffect
        while (true) {
            val pip = activity.isInPictureInPictureMode
            if (pip != inPip) {
                inPip = pip
                if (pip) {
                    controls = false
                    panel = false
                    sources = false
                }
            }
            delay(250)
        }
    }

    // "Ended" and the Back button can both leave; the second one must not pop the stack again.
    var leaving by remember { mutableStateOf(false) }
    fun leave() {
        if (leaving) return
        leaving = true
        nextStart.leave(always = true) // also an episode still loading, which would start with no player on screen
        nav.leavePlayer()
    }
    fun send(command: String, key: String? = null, value: Long? = null) {
        appScope.launch { attempt { core.raw(command, buildJsonObject { if (key != null && value != null) put(key, value) }) } }
    }
    fun seekBy(delta: Long) {
        position = (position + delta).coerceIn(0L, if (duration > 0) duration else Long.MAX_VALUE)
        send("player_seek_by", "deltaMs", delta) // the core adds up quick presses
        touch++
    }

    fun seekTo(ms: Long) {
        val target = ms.coerceIn(0L, if (duration > 0) duration else Long.MAX_VALUE)
        position = target
        send("player_seek", "positionMs", target)
        touch++
    }

    LaunchedEffect(Unit) { attempt { autoplayNext = core.settings().autoplayNext } }
    LaunchedEffect(refresh) {
        attempt { core.playerState() }.onSuccess { v ->
            nowPlaying = v.nowPlaying
            state = v.snapshot.state
            error = v.snapshot.error
            position = v.snapshot.positionMs
            duration = v.snapshot.durationMs
            tracks = v.snapshot.tracks
        }
    }
    // Controls fade after a few seconds of playing.
    LaunchedEffect(controls, touch, state, panel, sources) {
        if (controls && state == "playing" && !panel && !sources && dragging == null) {
            delay(4000)
            controls = false
        }
    }

    val np = nowPlaying
    val next = np?.nextVideo
    // "Up next" belongs to one episode, so a finished countdown can't carry over and skip the following one too.
    var dismissedFor by remember { mutableStateOf<String?>(null) }
    var countdown by remember { mutableStateOf<Pair<String?, Int>>(null to COUNTDOWN_S) }
    val currentVideo = np?.videoId
    val remainingS = if (duration > 0) (duration - position) / 1000 else Long.MAX_VALUE
    val upNextVisible = autoplayNext && next != null && currentVideo != null && dismissedFor != currentVideo &&
        state != "failed" && error == null && remainingS <= np.upNextAtS(duration)
    val left = if (countdown.first == currentVideo) countdown.second else COUNTDOWN_S
    val prefetchNow = autoplayNext && next != null && currentVideo != null && remainingS <= np.upNextAtS(duration) + 30
    LaunchedEffect(prefetchNow, currentVideo) { if (prefetchNow) attempt { core.prefetchNextEpisode() } }

    fun playNext() {
        val info = np ?: return
        val nv = info.nextVideo ?: return
        nextStart.start(
            nv.id,
            play = {
                val outcome = core.playNextEpisode().outcome
                if (outcome == "noSource") {
                    nav.toast("No playable source for the next episode", true)
                    dismissedFor = info.videoId
                }
                outcome == "started"
            },
            onStarted = {
                position = 0
                duration = 0
                refresh++
            },
            onError = {
                nav.toast(it.userMessage(), true)
                dismissedFor = info.videoId
            },
        )
    }
    // Held while paused, or while the card can't be seen.
    val counting = upNextVisible && !startingNext && state != "paused" && !panel && !inPip
    LaunchedEffect(counting, currentVideo) {
        if (!counting) return@LaunchedEffect
        while (true) {
            delay(1000)
            val now = if (countdown.first == currentVideo) countdown.second - 1 else COUNTDOWN_S - 1
            countdown = currentVideo to now
            if (now <= 0) {
                playNext()
                break
            }
        }
    }

    // Finished: go to the next episode if Up next would have, otherwise back to the title.
    PlaybackEvents(core.events, onEnded = { if (autoplayNext && next != null && dismissedFor != currentVideo) playNext() else leave() }) { e ->
        when (e) {
            is CoreEvent.State -> {
                state = e.state
                if (e.state == "buffering" || e.state == "playing") error = null
            }
            is CoreEvent.Position -> {
                if (dragging == null) position = e.positionMs
                if (e.durationMs > 0) duration = e.durationMs
            }
            is CoreEvent.Error -> error = e.message
            CoreEvent.TracksChanged -> attempt { core.playerState().snapshot.tracks }.onSuccess { tracks = it }
            else -> {}
        }
    }

    BackHandler {
        when {
            sources -> sources = false
            panel -> panel = false
            upNextVisible -> dismissedFor = currentVideo
            else -> leave()
        }
    }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        if (mpv == null) {
            AndroidView(
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        useController = true
                        controllerShowTimeoutMs = 3500
                        setShowSubtitleButton(true)
                        setShowNextButton(false)
                        setShowPreviousButton(false)
                        keepScreenOn = true
                        setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { vis -> controls = vis == View.VISIBLE })
                    }
                },
                update = { v ->
                    if (v.player !== exo) v.player = exo
                    (native as? ExoNativePlayer)?.attachVideoSurface((v.videoSurfaceView as? android.view.SurfaceView)?.holder?.surface)
                },
                onRelease = { v ->
                    (native as? ExoNativePlayer)?.attachVideoSurface(null)
                    v.player = null
                },
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            MpvSurface(mpv, Modifier.fillMaxSize())
            // Tap shows or hides the controls; a double tap on either half skips 10 s.
            Box(
                Modifier.fillMaxSize().pointerInput(duration) {
                    detectTapGestures(
                        onTap = { controls = !controls; touch++ },
                        onDoubleTap = { o ->
                            controls = true
                            seekBy(if (o.x < size.width / 2) -SEEK_STEP_MS else SEEK_STEP_MS)
                        },
                    )
                },
            )
            if (controls && !inPip) {
                Column(Modifier.fillMaxSize()) {
                    Row(
                        Modifier.fillMaxWidth().background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = .75f), Color.Transparent)))
                            .padding(horizontal = 16.dp, vertical = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        PButton("‹", { leave() }, description = "Back")
                        Column(Modifier.weight(1f)) {
                            Text(np?.summary?.name ?: "", style = MaterialTheme.typography.titleLarge, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            val sub = listOfNotNull(np?.videoTitle, np?.streamLabel?.replace('\n', ' ')).joinToString("  ·  ")
                            if (sub.isNotBlank()) Text(sub, style = MaterialTheme.typography.bodySmall, color = Color.White.copy(alpha = .75f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        PButton("Source", { sources = true; touch++ })
                        if (np != null) PButton("Watch on TV", { watchOnTv = true; touch++ })
                        PButton("Audio & subtitles", { panel = true; touch++ })
                    }
                    Row(
                        Modifier.weight(1f).fillMaxWidth(),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(28.dp, Alignment.CenterHorizontally),
                    ) {
                        PButton("⏪ 10", { seekBy(-SEEK_STEP_MS) }, description = "Back 10 seconds")
                        PButton(if (state == "paused") "▶" else "❚❚", { send(if (state == "paused") "player_resume" else "player_pause"); touch++ }, primary = true, description = if (state == "paused") "Play" else "Pause")
                        PButton("10 ⏩", { seekBy(SEEK_STEP_MS) }, description = "Forward 10 seconds")
                        if (next != null) PButton("Next ⏭", { playNext() }, description = "Next episode")
                    }
                    Column(
                        Modifier.fillMaxWidth().background(Brush.verticalGradient(0f to Color.Transparent, .45f to Color.Black.copy(alpha = .5f), 1f to Color.Black.copy(alpha = .92f)))
                            .padding(horizontal = 20.dp, vertical = 12.dp),
                    ) {
                        SeekBar(position, duration, dragging, { dragging = it }, { f -> dragging = null; seekTo((f * duration).toLong()) })
                        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                            val shown = dragging?.let { (it * duration).toLong() } ?: position
                            Text(formatTime(shown), style = MaterialTheme.typography.bodySmall, color = Color.White)
                            Text(if (duration > 0) formatTime(duration) else "", style = MaterialTheme.typography.bodySmall, color = Color.White)
                        }
                    }
                }
            }
            if (upNextVisible && !panel && !inPip) {
                Column(
                    Modifier.align(Alignment.BottomEnd).padding(end = 20.dp, bottom = 84.dp).width(300.dp)
                        .clip(RoundedCornerShape(14.dp)).background(c.surface.copy(alpha = .96f)).padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text("Up next", style = MaterialTheme.typography.labelMedium, color = c.text2)
                    Text(
                        listOfNotNull(next?.let { episodeLabel(it.season, it.episode) }, next?.title).joinToString(" · "),
                        style = MaterialTheme.typography.titleMedium, color = c.text, maxLines = 2,
                    )
                    ProgressLine(1f - left.coerceIn(0, COUNTDOWN_S) / COUNTDOWN_S.toFloat())
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PButton(if (startingNext) "Starting…" else "Play now · ${left}s", { playNext() }, primary = true)
                        PButton("Cancel", { dismissedFor = currentVideo })
                    }
                }
            }
            if (watchOnTv && np != null) {
                val activeNp = np!!
                val subDelay = mpv?.subDelayMs?.value ?: 0L
                WatchOnTvDialog(
                    core = core,
                    np = activeNp,
                    positionMs = position,
                    tracks = tracks,
                    subDelayMs = subDelay,
                    onDismiss = { watchOnTv = false },
                    onHandedOff = { status ->
                        watchOnTv = false
                        remoteStatus = status
                    },
                    onError = { nav.toast(it, true) },
                )
            }
            remoteStatus?.let { rs ->
                CompanionRemoteSheet(
                    core = core,
                    initialStatus = rs,
                    onDismiss = { remoteStatus = null },
                    onError = { nav.toast(it, true) },
                )
            }
            if (panel && !inPip) {
                Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .4f)).clickable { panel = false })
                Column(
                    Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(340.dp).background(c.surface.copy(alpha = .97f))
                        .verticalScroll(rememberScrollState()).padding(20.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    fun pick(command: String, trackId: Long?) {
                        appScope.launch {
                            attempt { core.raw(command, buildJsonObject { put("trackId", trackId) }) }
                            delay(300)
                            attempt { core.playerState().snapshot.tracks }.onSuccess { tracks = it }
                        }
                    }
                    Text("Audio", style = MaterialTheme.typography.titleMedium, color = c.accent)
                    val audio = tracks.filter { it.kind == "audio" }
                    if (audio.isEmpty()) Text("No audio tracks", color = c.text2, style = MaterialTheme.typography.bodyMedium)
                    audio.forEach { t -> PButton(trackLabel(t), { pick("player_audio", t.id) }, Modifier.fillMaxWidth(), primary = t.selected) }
                    Text("Subtitles", style = MaterialTheme.typography.titleMedium, color = c.accent, modifier = Modifier.padding(top = 10.dp))
                    val subs = tracks.filter { it.kind == "subtitle" }
                    PButton(if (subs.none { it.selected }) "Off  ✓" else "Off", { pick("player_subtitle", null) }, Modifier.fillMaxWidth(), primary = subs.none { it.selected })
                    subs.forEach { t -> PButton(trackLabel(t), { pick("player_subtitle", t.id) }, Modifier.fillMaxWidth(), primary = t.selected) }
                    PButton(
                        "Add subtitle file…",
                        {
                            runCatching { subtitlePicker.launch(arrayOf("*/*")) }
                                .onFailure { nav.toast("No file picker is available on this device", true) }
                        },
                        Modifier.fillMaxWidth(),
                    )
                    Text("SRT, ASS, SSA, VTT, or a VobSub .idx + .sub pair", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    Text("Subtitle timing", style = MaterialTheme.typography.titleMedium, color = c.accent, modifier = Modifier.padding(top = 10.dp))
                    val subDelay by mpv.subDelayMs.collectAsStateWithLifecycle()
                    Text("%+.1f s".format(java.util.Locale.ROOT, subDelay / 1000.0), color = c.text2, style = MaterialTheme.typography.bodyMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PButton("Earlier", { send("player_sub_delay", "delayMs", subDelay - 100) })
                        PButton("Later", { send("player_sub_delay", "delayMs", subDelay + 100) })
                    }
                    Text("Audio timing", style = MaterialTheme.typography.titleMedium, color = c.accent, modifier = Modifier.padding(top = 10.dp))
                    val audioDelay by mpv.audioDelayMs.collectAsStateWithLifecycle()
                    Text("%+.1f s".format(java.util.Locale.ROOT, audioDelay / 1000.0), color = c.text2, style = MaterialTheme.typography.bodyMedium)
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        PButton("Sound earlier", { send("player_audio_delay", "delayMs", audioDelay - 100) })
                        PButton("Sound later", { send("player_audio_delay", "delayMs", audioDelay + 100) })
                    }
                }
            }
        }

        // Media3 draws its own controls, so its way to another source is a button of ours beside them.
        if (mpv == null && controls && !inPip && !sources && np != null) {
            PButton("Source", { sources = true; touch++ }, Modifier.align(Alignment.TopEnd).padding(12.dp))
        }
        if (sources && !inPip) {
            PhoneSourcePanel(core, np, position, appScope, onSwitched = { sources = false; refresh++ }, onClose = { sources = false })
        }

        // Media3 reports buffering too, and PlayerView draws no spinner of its own.
        val loading = state == "buffering" || startingNext || (mpv == null && exo == null)
        if (loading && error == null && state != "ended" && state != "failed") {
            Box(Modifier.align(Alignment.Center)) { Spinner(56.dp) }
        }
        if (error != null || state == "failed") {
            Column(
                Modifier.align(Alignment.Center).width(420.dp).clip(RoundedCornerShape(18.dp)).background(c.surface).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Playback stopped", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(error ?: "This source couldn't be played.", style = MaterialTheme.typography.bodyMedium, color = c.text2)
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PButton("Try another source", {
                        nextStart.leave(always = true)
                        nav.back()
                    }, primary = true)
                    PButton("Back to title", { leave() })
                }
            }
        }
    }
}

/** A touch seek bar: tap or drag; [onSeek] gets the final fraction. */
@Composable
private fun SeekBar(position: Long, duration: Long, dragging: Float?, onDrag: (Float?) -> Unit, onSeek: (Float) -> Unit) {
    val c = Neon.c
    // The gestures read the newest values instead of restarting when `duration` changes: a restart in the middle of a
    // drag (a growing stream updates its length) would cancel it and leave the thumb stuck.
    val currentDuration by rememberUpdatedState(duration)
    val currentOnDrag by rememberUpdatedState(onDrag)
    val currentOnSeek by rememberUpdatedState(onSeek)
    val frac = dragging ?: if (duration > 0) (position.toFloat() / duration).coerceIn(0f, 1f) else 0f
    Box(
        Modifier.fillMaxWidth().height(36.dp)
            .semantics {
                contentDescription = "Position"
                stateDescription = if (duration > 0) "${formatTime(position)} of ${formatTime(duration)}" else formatTime(position)
                progressBarRangeInfo = ProgressBarRangeInfo(frac, 0f..1f)
                if (duration > 0) setProgress { f ->
                    currentOnSeek(f.coerceIn(0f, 1f))
                    true
                }
            }
            .pointerInput(Unit) {
                detectTapGestures { o -> if (currentDuration > 0L && size.width > 0) currentOnSeek((o.x / size.width).coerceIn(0f, 1f)) }
            }
            .pointerInput(Unit) {
                var last = 0f
                var active = false
                detectHorizontalDragGestures(
                    onDragStart = { o ->
                        // Nothing to seek in a stream without a length.
                        if (currentDuration <= 0L || size.width <= 0) return@detectHorizontalDragGestures
                        active = true
                        last = (o.x / size.width).coerceIn(0f, 1f)
                        currentOnDrag(last)
                    },
                    onDragEnd = {
                        if (active) {
                            active = false
                            currentOnSeek(last)
                        }
                    },
                    onDragCancel = {
                        if (active) {
                            active = false
                            currentOnDrag(null)
                        }
                    },
                ) { change, _ ->
                    if (!active || size.width <= 0) return@detectHorizontalDragGestures
                    last = (change.position.x / size.width).coerceIn(0f, 1f)
                    currentOnDrag(last)
                }
            },
        contentAlignment = Alignment.CenterStart,
    ) {
        Box(Modifier.fillMaxWidth().height(4.dp).clip(RoundedCornerShape(2.dp)).background(Color.White.copy(alpha = .3f)))
        Box(Modifier.fillMaxWidth(frac).height(4.dp).clip(RoundedCornerShape(2.dp)).background(c.accent))
    }
}

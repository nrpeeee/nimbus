package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import android.view.View
import androidx.activity.compose.BackHandler
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.ui.DefaultTimeBar
import androidx.media3.ui.PlayerView
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.player.ExoNativePlayer
import dev.nimbus.media.tv.player.MpvNativePlayer
import dev.nimbus.media.tv.player.TvPlayer
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.PlayStart
import dev.nimbus.media.tv.ui.PlaybackEvents
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.ProgressLine
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.episodeLabel
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch

private const val COUNTDOWN_S = 10

@OptIn(UnstableApi::class)
@Composable
fun PlayerScreen(core: Core, native: TvPlayer, appScope: CoroutineScope) {
    val nav = LocalNav.current
    val c = Neon.c
    // One of two players: libmpv (Android 8+) or Media3. Each has its own video view and controls.
    val mpvPlayer = native as? MpvNativePlayer
    val exoFlow = remember(native) { (native as? ExoNativePlayer)?.player ?: MutableStateFlow<ExoPlayer?>(null) }
    val exo by exoFlow.collectAsStateWithLifecycle()
    var panelOpen by remember { mutableStateOf(false) }
    val videoFocus = remember { FocusRequester() }
    var nowPlaying by remember { mutableStateOf<NowPlayingInfo?>(null) }
    var state by remember { mutableStateOf("buffering") }
    var error by remember { mutableStateOf<String?>(null) }
    var position by remember { mutableLongStateOf(0L) }
    var duration by remember { mutableLongStateOf(0L) }
    var autoplayNext by remember { mutableStateOf(true) }
    var controlsVisible by remember { mutableStateOf(false) }
    var playerView by remember { mutableStateOf<PlayerView?>(null) }
    var refreshInfo by remember { mutableStateOf(0) }
    // Media3's own controls have no room for a source list, so "Switch source" is a button and a panel of ours.
    var exoSources by remember { mutableStateOf(false) }
    var exoOverlayFocused by remember { mutableStateOf(false) }
    // A button or panel that is gone can't hold the focus, whatever it last reported.
    LaunchedEffect(controlsVisible, exoSources) { if (!controlsVisible && !exoSources) exoOverlayFocused = false }

    // Up next state belongs to one episode, so a finished countdown can't
    // carry over and skip the following episode too.
    var dismissedFor by remember { mutableStateOf<String?>(null) }
    var countdown by remember { mutableStateOf<Pair<String?, Int>>(null to COUNTDOWN_S) }
    val nextStart = remember { PlayStart(appScope) { core.stop() } }
    val startingNext = nextStart.pending != null
    DisposableEffect(Unit) { onDispose { nextStart.leave() } }
    val upNextFocus = remember { FocusRequester() }

    fun focusVideo() {
        if (mpvPlayer != null) runCatching { videoFocus.requestFocus() } else playerView?.requestFocus()
    }

    var leaving by remember { mutableStateOf(false) }
    fun leave() {
        if (leaving) return
        leaving = true
        nextStart.leave(always = true) // also an episode still loading, which would start with no player on screen
        nav.leavePlayer()
    }

    LaunchedEffect(Unit) { attempt { autoplayNext = core.settings().autoplayNext } }
    LaunchedEffect(refreshInfo) {
        attempt { core.playerState() }.onSuccess { v ->
            nowPlaying = v.nowPlaying
            state = v.snapshot.state
            error = v.snapshot.error
            position = v.snapshot.positionMs
            duration = v.snapshot.durationMs
        }
    }

    val np = nowPlaying
    val next = np?.nextVideo
    val currentVideo = np?.videoId
    val remainingS = if (duration > 0) (duration - position) / 1000 else Long.MAX_VALUE
    val upNextVisible = autoplayNext && next != null && currentVideo != null && dismissedFor != currentVideo &&
        state != "failed" && error == null && remainingS <= np.upNextAtS(duration)
    // The next episode's sources are fetched a little before the card appears.
    val prefetchNow = autoplayNext && next != null && currentVideo != null && remainingS <= np.upNextAtS(duration) + 30
    LaunchedEffect(prefetchNow, currentVideo) { if (prefetchNow) attempt { core.prefetchNextEpisode() } }
    val left = if (countdown.first == currentVideo) countdown.second else COUNTDOWN_S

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
                refreshInfo++
            },
            onError = {
                nav.toast(it.userMessage(), true)
                dismissedFor = info.videoId
            },
        )
    }

    // Countdown: ticks once a second while visible and playing.
    LaunchedEffect(upNextVisible, startingNext, state == "paused", currentVideo) {
        if (!upNextVisible || startingNext || state == "paused") return@LaunchedEffect
        runCatching { upNextFocus.requestFocus() }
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
                position = e.positionMs
                if (e.durationMs > 0) duration = e.durationMs
            }
            is CoreEvent.Error -> error = e.message
            else -> {}
        }
    }

    BackHandler {
        val v = playerView
        when {
            error != null || state == "failed" -> leave()
            exoSources -> {
                exoSources = false
                focusVideo()
            }
            upNextVisible -> {
                dismissedFor = currentVideo
                focusVideo()
            }
            mpvPlayer != null && panelOpen -> panelOpen = false
            mpvPlayer != null && controlsVisible -> controlsVisible = false
            v != null && controlsVisible -> v.hideController()
            else -> leave()
        }
    }

    // libmpv: show the controls on open, and keep the remote's keys on the video unless something else needs focus.
    LaunchedEffect(mpvPlayer) { if (mpvPlayer != null) controlsVisible = true }
    LaunchedEffect(mpvPlayer, upNextVisible, error, state == "failed", panelOpen) {
        if (mpvPlayer != null && !upNextVisible && error == null && state != "failed" && !panelOpen) runCatching { videoFocus.requestFocus() }
    }

    fun zapToChannel(ch: MediaSummary) {
        nextStart.start(
            ch.id,
            play = {
                val streams = core.streams(PlayableRef(ch.mediaType, ch.id)).streams
                val best = streams.firstOrNull { it.playable } ?: return@start false
                core.play(best.id, fromStart = true)
                true
            },
            onStarted = {
                position = 0
                duration = 0
                refreshInfo++
            },
            onError = { nav.toast(it.userMessage(), true) },
        )
    }

    Box(
        Modifier.fillMaxSize().background(Color.Black).onPreviewKeyEvent { e ->
            if (e.type != KeyEventType.KeyDown || mpvPlayer != null) return@onPreviewKeyEvent false
            val curId = np?.takeIf { isLiveMediaType(it.summary.mediaType) }?.summary?.id ?: return@onPreviewKeyEvent false
            when (e.key) {
                Key.ChannelUp -> {
                    LiveChannelList.adjacent(curId, 1)?.let { zapToChannel(it); true } ?: false
                }
                Key.ChannelDown -> {
                    LiveChannelList.adjacent(curId, -1)?.let { zapToChannel(it); true } ?: false
                }
                else -> false
            }
        },
    ) {
        if (mpvPlayer == null) {
            val progressColor = c.accent.toArgb()
            AndroidView(
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        useController = true
                        controllerShowTimeoutMs = 4000
                        controllerAutoShow = true
                        setShowSubtitleButton(true)
                        setShowNextButton(false)
                        setShowPreviousButton(false)
                        setShowBuffering(PlayerView.SHOW_BUFFERING_WHEN_PLAYING)
                        keepScreenOn = true
                        isFocusable = true
                        isFocusableInTouchMode = true
                        descendantFocusability = android.view.ViewGroup.FOCUS_AFTER_DESCENDANTS
                        setControllerVisibilityListener(PlayerView.ControllerVisibilityListener { vis -> controlsVisible = vis == View.VISIBLE })
                        findViewById<DefaultTimeBar>(androidx.media3.ui.R.id.exo_progress)?.run {
                            setPlayedColor(progressColor)
                            setScrubberColor(progressColor)
                        }
                        playerView = this
                    }
                },
                update = { v ->
                    if (v.player !== exo) v.player = exo
                    (native as? ExoNativePlayer)?.attachVideoSurface((v.videoSurfaceView as? android.view.SurfaceView)?.holder?.surface)
                    if (!v.hasFocus() && !upNextVisible && error == null && state != "failed" && !exoSources && !exoOverlayFocused) v.requestFocus()
                },
                onRelease = { v ->
                    (native as? ExoNativePlayer)?.attachVideoSurface(null)
                    v.player = null
                    playerView = null
                },
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            MpvSurface(mpvPlayer, Modifier.fillMaxSize())
            MpvOverlay(
                core, mpvPlayer, appScope, state, position, duration,
                controlsVisible, { controlsVisible = it }, panelOpen, { panelOpen = it }, videoFocus,
                nowPlaying = np, onSourceSwitched = { refreshInfo++ }, onZapChannel = ::zapToChannel,
            )
        }

        if (mpvPlayer == null) {
            AnimatedVisibility(
                controlsVisible && !exoSources && np != null, enter = fadeIn(), exit = fadeOut(),
                modifier = Modifier.align(Alignment.TopEnd).padding(top = 28.dp, end = 48.dp),
            ) {
                NeonButton("Switch source", { exoSources = true }, Modifier.onFocusChanged { exoOverlayFocused = it.hasFocus })
            }
            AnimatedVisibility(
                exoSources,
                enter = slideInHorizontally { it } + fadeIn(),
                exit = slideOutHorizontally { it } + fadeOut(),
                modifier = Modifier.align(Alignment.CenterEnd),
            ) {
                Column(
                    Modifier.fillMaxHeight().width(440.dp).background(c.surface.copy(alpha = .96f))
                        .verticalScroll(rememberScrollState()).padding(24.dp).onFocusChanged { exoOverlayFocused = it.hasFocus },
                ) {
                    SourceSwitchPanel(
                        core, np, position, appScope,
                        onSwitched = {
                            exoSources = false
                            refreshInfo++
                            focusVideo()
                        },
                        onBack = {
                            exoSources = false
                            focusVideo()
                        },
                        backLabel = "‹ Back to video",
                    )
                }
            }
        }

        // Title bar, shown with the controls.
        AnimatedVisibility(controlsVisible && np != null, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.align(Alignment.TopStart)) {
            Column(
                Modifier.fillMaxWidth()
                    .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = .75f), Color.Transparent)))
                    .padding(start = 48.dp, end = 48.dp, top = 28.dp, bottom = 40.dp),
            ) {
                Text(np?.summary?.name ?: "", style = MaterialTheme.typography.headlineMedium, color = Color.White, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val sub = listOfNotNull(np?.videoTitle, np?.streamLabel?.replace('\n', ' '), np?.providerName).joinToString("  ·  ")
                if (sub.isNotBlank()) Text(sub, style = MaterialTheme.typography.bodyMedium, color = Color.White.copy(alpha = .75f), maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }

        val loading = startingNext || if (mpvPlayer != null) state == "buffering" else exo == null
        if (loading && error == null && state != "ended" && state != "failed") {
            Box(Modifier.align(Alignment.Center)) { Spinner(56.dp) }
        }

        // Failure panel.
        if (error != null || state == "failed") {
            Column(
                Modifier.align(Alignment.Center).width(560.dp).clip(RoundedCornerShape(18.dp)).background(c.surface).padding(28.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Text("Playback stopped", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(error ?: "This source couldn't be played.", style = MaterialTheme.typography.bodyMedium, color = c.text2)
                val f = remember { FocusRequester() }
                LaunchedEffect(Unit) { runCatching { f.requestFocus() } }
                ButtonRow {
                    NeonButton("Try another source", {
                        nextStart.leave(always = true)
                        nav.back() // the sources list is right under the player
                    }, Modifier.focusRequester(f), primary = true)
                    NeonButton("Back to title", { leave() })
                }
            }
        }

        // Up next card.
        AnimatedVisibility(
            upNextVisible,
            enter = slideInHorizontally { it } + fadeIn(),
            exit = slideOutHorizontally { it } + fadeOut(),
            modifier = Modifier.align(Alignment.BottomEnd).padding(end = 40.dp, bottom = 120.dp),
        ) {
            Column(
                Modifier.width(400.dp).clip(RoundedCornerShape(16.dp)).background(c.surface.copy(alpha = .94f)).padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Text("Up next", style = MaterialTheme.typography.labelMedium, color = c.text2)
                Text(
                    listOfNotNull(next?.let { episodeLabel(it.season, it.episode) }, next?.title).joinToString(" · "),
                    style = MaterialTheme.typography.titleMedium, color = c.text, maxLines = 2,
                )
                ProgressLine(1f - left.coerceIn(0, COUNTDOWN_S) / COUNTDOWN_S.toFloat())
                ButtonRow {
                    NeonButton(
                        if (startingNext) "Starting…" else "Play now · ${left}s",
                        { playNext() }, Modifier.focusRequester(upNextFocus), Icons.Filled.PlayArrow, primary = true,
                    )
                    NeonButton("Cancel", {
                        dismissedFor = currentVideo
                        focusVideo()
                    })
                }
            }
        }
    }

    DisposableEffect(Unit) { onDispose { playerView?.player = null } }
}

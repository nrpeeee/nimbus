package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import android.view.SurfaceHolder
import android.view.SurfaceView
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.foundation.background
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.focusable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onKeyEvent
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Chapter
import dev.nimbus.media.tv.core.ChapterKind
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.Track
import dev.nimbus.media.tv.core.chapterAt
import dev.nimbus.media.tv.core.nextChapterMs
import dev.nimbus.media.tv.core.prevChapterMs
import dev.nimbus.media.tv.player.MpvNativePlayer
import dev.nimbus.media.tv.player.TvStats
import dev.nimbus.media.tv.player.importPickedSubtitles
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.ProgressLine
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

private const val SEEK_STEP_MS = 10_000L

/** The surface libmpv draws into. Compose content is drawn on top of it. */
@Composable
fun MpvSurface(player: MpvNativePlayer, modifier: Modifier = Modifier) {
    AndroidView(
        factory = { ctx ->
            SurfaceView(ctx).apply {
                keepScreenOn = true
                holder.addCallback(object : SurfaceHolder.Callback {
                    override fun surfaceCreated(holder: SurfaceHolder) = player.attachSurface(holder.surface)
                    override fun surfaceChanged(holder: SurfaceHolder, format: Int, width: Int, height: Int) = player.surfaceSize(width, height)
                    override fun surfaceDestroyed(holder: SurfaceHolder) = player.detachSurface()
                })
            }
        },
        modifier = modifier,
    )
}

/**
 * The controls for the libmpv player: the D-pad/remote keys, a progress bar,
 * and a side panel for audio, subtitles and subtitle timing (Media3's
 * PlayerView gives the other player all of this ready-made).
 */
@Composable
fun MpvOverlay(
    core: Core,
    player: MpvNativePlayer,
    appScope: CoroutineScope,
    state: String,
    position: Long,
    duration: Long,
    controlsVisible: Boolean,
    onControlsVisible: (Boolean) -> Unit,
    panelOpen: Boolean,
    onPanelOpen: (Boolean) -> Unit,
    videoFocus: FocusRequester,
    modifier: Modifier = Modifier,
    /** What is playing, so "Switch source" can look up its other sources. */
    nowPlaying: NowPlayingInfo? = null,
    /** A different source was started; the screen refreshes what it shows about what is playing. */
    onSourceSwitched: () -> Unit = {},
    /** Instant channel zapping callback for live TV playback. */
    onZapChannel: (MediaSummary) -> Unit = {},
) {
    val c = Neon.c
    val nav = LocalNav.current
    val context = LocalContext.current
    var touch by remember { mutableIntStateOf(0) }
    var pendingSeek by remember { mutableLongStateOf(-1L) }
    var tracks by remember { mutableStateOf<List<Track>>(emptyList()) }
    var chapters by remember { mutableStateOf<List<Chapter>>(emptyList()) }
    var dismissedChapterKey by remember { mutableStateOf<String?>(null) }
    var skipPillExpiredFor by remember { mutableStateOf<String?>(null) }
    var channelDrawerOpen by remember { mutableStateOf(false) }
    var drawerWasOpen by remember { mutableStateOf(false) }
    val skipFocus = remember { FocusRequester() }
    val subDelay by player.subDelayMs.collectAsStateWithLifecycle()
    val audioDelay by player.audioDelayMs.collectAsStateWithLifecycle()
    var showStats by remember { mutableStateOf(false) }
    var sourcesOpen by remember { mutableStateOf(false) }
    var stats by remember { mutableStateOf<TvStats?>(null) }
    var swarm by remember { mutableStateOf<dev.nimbus.media.tv.core.CoreEvent.SwarmStats?>(null) }
    val isLive = nowPlaying != null && isLiveMediaType(nowPlaying.summary.mediaType)
    val liveChannels = if (isLive) LiveChannelList.channels else emptyList()
    LaunchedEffect(core) {
        attempt { core.playerState().chapters }.onSuccess { if (it.isNotEmpty()) chapters = it }
        core.events.collect { e ->
            when (e) {
                is dev.nimbus.media.tv.core.CoreEvent.ChaptersChanged -> chapters = e.chapters
                is dev.nimbus.media.tv.core.CoreEvent.SwarmStats -> swarm = e
                is dev.nimbus.media.tv.core.CoreEvent.State -> if (e.state == "idle" || e.state == "ended") {
                    swarm = null
                    chapters = emptyList()
                    dismissedChapterKey = null
                    skipPillExpiredFor = null
                }
                else -> {}
            }
        }
    }
    // Poll mpv once a second, but only while the overlay is open.
    LaunchedEffect(showStats) {
        while (showStats) {
            stats = player.readStats()
            delay(1000)
        }
    }

    fun poke() { onControlsVisible(true); touch++ }
    fun send(command: String, key: String? = null, value: Long? = null) {
        appScope.launch {
            attempt {
                core.raw(command, buildJsonObject { if (key != null && value != null) put(key, value) })
            }
        }
    }
    suspend fun refreshTracks() {
        attempt { core.playerState().snapshot.tracks }.onSuccess { tracks = it }
    }
    val subtitlePicker = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        appScope.launch {
            importPickedSubtitles(context, core, uris)
                .onSuccess { msg ->
                    nav.toast(msg)
                    delay(300)
                    refreshTracks()
                }
                .onFailure { nav.toast(it.userMessage(), true) }
        }
    }
    fun seekBy(delta: Long) {
        val base = if (pendingSeek >= 0) pendingSeek else position
        val target = (base + delta).coerceIn(0L, if (duration > 0) duration else Long.MAX_VALUE)
        pendingSeek = target
        send("player_seek_by", "deltaMs", delta) // the core adds up quick presses
        poke()
    }

    // Hide the bar a few seconds after the last key while playing.
    LaunchedEffect(touch, controlsVisible, panelOpen, state) {
        if (controlsVisible && !panelOpen && state == "playing") {
            delay(4000)
            onControlsVisible(false)
        }
    }
    LaunchedEffect(pendingSeek) {
        if (pendingSeek >= 0) {
            delay(1500)
            pendingSeek = -1
        }
    }
    LaunchedEffect(panelOpen) {
        if (panelOpen) refreshTracks() else sourcesOpen = false
    }
    fun seekToMs(targetMs: Long) {
        val clamped = targetMs.coerceIn(0L, if (duration > 0) duration else Long.MAX_VALUE)
        pendingSeek = clamped
        send("player_seek", "positionMs", clamped)
        poke()
    }
    fun jumpChapter(forward: Boolean) {
        val base = if (pendingSeek >= 0) pendingSeek else position
        val dest = if (forward) nextChapterMs(chapters, base) else prevChapterMs(chapters, base)
        if (dest != null) seekToMs(dest)
    }

    val shownPosition = if (pendingSeek >= 0) pendingSeek else position
    val activeChapter = chapterAt(chapters, shownPosition)
    val skipChapter = activeChapter?.takeIf {
        (it.kind == ChapterKind.Intro || it.kind == ChapterKind.Recap || it.kind == ChapterKind.Credits) &&
            !panelOpen && !channelDrawerOpen
    }
    val skipKey = skipChapter?.let { "${it.kind.wire}:${it.startMs}" }
    val skipTargetMs = skipChapter?.let { if (it.endMs > it.startMs) it.endMs else duration } ?: 0L
    val showSkipPill = skipChapter != null &&
        skipKey != null &&
        dismissedChapterKey != skipKey &&
        skipPillExpiredFor != skipKey &&
        (skipChapter.kind == ChapterKind.Credits || skipTargetMs > shownPosition + 1_000L)

    // Auto-focus the Skip pill and hide it after 8 seconds upon entering the chapter.
    LaunchedEffect(skipKey, showSkipPill) {
        if (!showSkipPill) return@LaunchedEffect
        val key = skipKey ?: return@LaunchedEffect
        runCatching { skipFocus.requestFocus() }
        delay(8_000)
        skipPillExpiredFor = key
        runCatching { videoFocus.requestFocus() }
    }

    // Restore focus cleanly to the video surface once the channel drawer closes and videoFocus is focusable again.
    LaunchedEffect(channelDrawerOpen) {
        if (channelDrawerOpen) {
            drawerWasOpen = true
        } else if (drawerWasOpen) {
            drawerWasOpen = false
            if (!panelOpen) runCatching { videoFocus.requestFocus() }
        }
    }

    // Back from the source list goes to the audio and subtitle choices; the screen's own handler closes the panel.
    BackHandler(enabled = panelOpen && sourcesOpen) { sourcesOpen = false }
    BackHandler(enabled = channelDrawerOpen) {
        channelDrawerOpen = false
    }

    Box(modifier.fillMaxSize()) {
        // Remote keys while the video has focus. A sibling of the panel, not its parent,
        // so it never swallows the D-pad presses that move focus inside the panel or channel drawer.
        Box(
            Modifier.fillMaxSize().focusRequester(videoFocus).focusable(enabled = !panelOpen && !channelDrawerOpen).onKeyEvent { e ->
                if (e.type != KeyEventType.KeyDown) return@onKeyEvent false
                when (e.key) {
                    Key.DirectionCenter, Key.Enter, Key.NumPadEnter, Key.MediaPlayPause -> {
                        send(if (state == "paused") "player_resume" else "player_pause")
                        poke()
                        true
                    }
                    Key.MediaPlay -> { send("player_resume"); poke(); true }
                    Key.MediaPause -> { send("player_pause"); poke(); true }
                    Key.DirectionLeft, Key.MediaRewind -> { seekBy(-SEEK_STEP_MS); true }
                    Key.DirectionRight, Key.MediaFastForward -> { seekBy(SEEK_STEP_MS); true }
                    Key.LeftBracket, Key.MediaPrevious -> { if (chapters.isNotEmpty()) { jumpChapter(false); true } else false }
                    Key.RightBracket, Key.MediaNext -> { if (chapters.isNotEmpty()) { jumpChapter(true); true } else false }
                    Key.ChannelUp -> {
                        val cur = nowPlaying?.summary?.id
                        val nextCh = cur?.let { LiveChannelList.adjacent(it, 1) }
                        if (nextCh != null) { onZapChannel(nextCh); true } else false
                    }
                    Key.ChannelDown -> {
                        val cur = nowPlaying?.summary?.id
                        val prevCh = cur?.let { LiveChannelList.adjacent(it, -1) }
                        if (prevCh != null) { onZapChannel(prevCh); true } else false
                    }
                    Key.Info -> { showStats = !showStats; true }
                    Key.DirectionUp -> {
                        if (isLive && liveChannels.size > 1) { channelDrawerOpen = true; true }
                        else { poke(); true }
                    }
                    Key.DirectionDown, Key.Menu -> { onPanelOpen(true); true }
                    else -> false
                }
            },
        )

        if (showStats) {
            Column(
                Modifier.align(Alignment.TopStart).padding(horizontal = 48.dp, vertical = 28.dp).background(Color.Black.copy(alpha = .65f)).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(2.dp),
            ) {
                Text("Playback stats", style = MaterialTheme.typography.titleSmall, color = Color.White)
                statLines(stats, swarm).forEach { (k, v) ->
                    Text("$k  $v", style = MaterialTheme.typography.bodySmall, fontFamily = FontFamily.Monospace, color = Color.White)
                }
            }
        }

        AnimatedVisibility(
            showSkipPill,
            enter = fadeIn(), exit = fadeOut(),
            modifier = Modifier.align(Alignment.BottomStart).padding(start = 48.dp, bottom = 108.dp),
        ) {
            val ch = skipChapter ?: return@AnimatedVisibility
            val label = when (ch.kind) {
                ChapterKind.Intro -> "Skip Intro"
                ChapterKind.Recap -> "Skip Recap"
                ChapterKind.Credits -> "Skip Credits"
                else -> "Skip"
            }
            NeonButton(
                text = label,
                onClick = {
                    dismissedChapterKey = skipKey
                    seekToMs(skipTargetMs)
                    runCatching { videoFocus.requestFocus() }
                },
                modifier = Modifier.focusRequester(skipFocus),
                icon = Icons.Filled.PlayArrow,
                primary = true,
            )
        }

        AnimatedVisibility(
            channelDrawerOpen && liveChannels.isNotEmpty(),
            enter = slideInHorizontally { -it } + fadeIn(),
            exit = slideOutHorizontally { -it } + fadeOut(),
            modifier = Modifier.align(Alignment.CenterStart),
        ) {
            val listState = rememberLazyListState()
            val initialChannelFocus = remember { FocusRequester() }
            val targetIndex = remember(liveChannels, nowPlaying?.summary?.id) {
                liveChannels.indexOfFirst { it.id == nowPlaying?.summary?.id }.let { if (it >= 0) it else 0 }
            }
            LaunchedEffect(targetIndex, liveChannels.size) {
                if (liveChannels.isNotEmpty()) {
                    listState.scrollToItem(targetIndex)
                    runCatching { initialChannelFocus.requestFocus() }
                }
            }
            Column(
                Modifier.fillMaxHeight().width(320.dp).background(c.surface.copy(alpha = .96f))
                    .focusGroup()
                    .onPreviewKeyEvent { e ->
                        if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                        when (e.key) {
                            Key.DirectionRight -> {
                                channelDrawerOpen = false
                                true
                            }
                            Key.DirectionLeft -> true
                            else -> false
                        }
                    }
                    .padding(20.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text("Live channels", style = MaterialTheme.typography.titleMedium, color = c.text)
                LazyColumn(
                    state = listState,
                    modifier = Modifier.fillMaxWidth().weight(1f),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    itemsIndexed(liveChannels, key = { idx, ch -> "${ch.providerId}|${ch.id}|$idx" }) { idx, ch ->
                        val current = ch.id == nowPlaying?.summary?.id
                        NeonButton(
                            text = ch.name,
                            onClick = {
                                channelDrawerOpen = false
                                if (!current) onZapChannel(ch)
                            },
                            modifier = Modifier.fillMaxWidth().then(if (idx == targetIndex) Modifier.focusRequester(initialChannelFocus) else Modifier),
                            selected = current,
                        )
                    }
                }
            }
        }

        AnimatedVisibility(
            controlsVisible && !panelOpen,
            enter = fadeIn(), exit = fadeOut(),
            modifier = Modifier.align(Alignment.BottomStart),
        ) {
            val shown = if (pendingSeek >= 0) pendingSeek else position
            Column(
                Modifier.fillMaxWidth()
                    .background(Brush.verticalGradient(0f to Color.Transparent, .45f to Color.Black.copy(alpha = .5f), 1f to Color.Black.copy(alpha = .92f)))
                    .padding(start = 48.dp, end = 48.dp, top = 48.dp, bottom = 32.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                ProgressLine(
                    if (duration > 0) shown.toFloat() / duration else 0f,
                    thickness = 6.dp,
                    chapters = chapters,
                    durationMs = duration,
                )
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                    Text(formatTime(shown), style = MaterialTheme.typography.bodyMedium, color = Color.White)
                    Text(
                        when {
                            isLive && liveChannels.size > 1 -> "CH+/CH- or ▲ channels    ▼ audio, subtitles & source"
                            chapters.isNotEmpty() -> "◀ ▶ seek    [ ] chapter    ▼ audio, subtitles & source"
                            else -> "◀ ▶ seek    OK play / pause    ▼ audio, subtitles & source"
                        },
                        style = MaterialTheme.typography.bodySmall, color = Color.White.copy(alpha = .7f),
                    )
                    Text(if (duration > 0) formatTime(duration) else "", style = MaterialTheme.typography.bodyMedium, color = Color.White)
                }
            }
        }

        AnimatedVisibility(
            panelOpen,
            enter = slideInHorizontally { it } + fadeIn(),
            exit = slideOutHorizontally { it } + fadeOut(),
            modifier = Modifier.align(Alignment.CenterEnd),
        ) {
            val first = remember { FocusRequester() }
            LaunchedEffect(sourcesOpen) { if (!sourcesOpen) runCatching { first.requestFocus() } }
            Column(
                Modifier.fillMaxHeight().width(440.dp).background(c.surface.copy(alpha = .96f))
                    .verticalScroll(rememberScrollState()).padding(24.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                if (sourcesOpen) {
                    SourceSwitchPanel(
                        core, nowPlaying, position, appScope,
                        onSwitched = {
                            sourcesOpen = false
                            onPanelOpen(false)
                            onSourceSwitched()
                        },
                        onBack = { sourcesOpen = false },
                        backLabel = "‹ Audio & subtitles",
                    )
                    return@Column
                }
                fun pick(command: String, trackId: Long?) {
                    appScope.launch {
                        attempt {
                            core.raw(command, buildJsonObject { put("trackId", trackId) })
                        }
                        delay(300) // mpv reports the new selection a moment later
                        refreshTracks()
                    }
                }

                Text("Audio", style = MaterialTheme.typography.titleMedium, color = c.text)
                val audio = tracks.filter { it.kind == "audio" }
                if (audio.isEmpty()) Text("No audio tracks", style = MaterialTheme.typography.bodyMedium, color = c.text2)
                audio.forEachIndexed { i, t ->
                    NeonButton(label(t), { pick("player_audio", t.id) }, if (i == 0) Modifier.focusRequester(first) else Modifier, selected = t.selected)
                }

                Text("Subtitles", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 12.dp))
                val subs = tracks.filter { it.kind == "subtitle" }
                NeonButton(
                    "Off",
                    { pick("player_subtitle", null) },
                    if (audio.isEmpty()) Modifier.focusRequester(first) else Modifier,
                    selected = subs.none { it.selected },
                )
                subs.forEach { t -> NeonButton(label(t), { pick("player_subtitle", t.id) }, selected = t.selected) }
                NeonButton("Add subtitle file…", {
                    runCatching { subtitlePicker.launch(arrayOf("*/*")) }
                        .onFailure { nav.toast("No file picker is available on this device", true) }
                })
                Text("SRT, ASS, SSA, VTT, or a VobSub .idx + .sub pair", style = MaterialTheme.typography.bodySmall, color = c.muted)

                Text("Subtitle timing", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 12.dp))
                Text("%+.1f s".format(java.util.Locale.ROOT, subDelay / 1000.0), style = MaterialTheme.typography.bodyMedium, color = c.text2)
                ButtonRow {
                    NeonButton("Earlier", { send("player_sub_delay", "delayMs", subDelay - 100) })
                    NeonButton("Later", { send("player_sub_delay", "delayMs", subDelay + 100) })
                }
                Text("Audio timing", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 12.dp))
                Text("%+.1f s".format(java.util.Locale.ROOT, audioDelay / 1000.0), style = MaterialTheme.typography.bodyMedium, color = c.text2)
                ButtonRow {
                    NeonButton("Sound earlier", { send("player_audio_delay", "delayMs", audioDelay - 100) })
                    NeonButton("Sound later", { send("player_audio_delay", "delayMs", audioDelay + 100) })
                }

                Text("Playback stats", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 12.dp))
                NeonButton(if (showStats) "Hide stats  (Info key)" else "Show stats  (Info key)", { showStats = !showStats })

                Text("Source", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 12.dp))
                NeonButton("Switch source…", { sourcesOpen = true }, enabled = nowPlaying != null)
                Text("Pick another ranked source and carry on from here.", style = MaterialTheme.typography.bodySmall, color = c.muted)
            }
        }
    }
}

/** The labeled rows of the stats overlay; what mpv hasn't reported yet shows as a dash. */
private fun statLines(s: TvStats?, swarm: dev.nimbus.media.tv.core.CoreEvent.SwarmStats? = null): List<Pair<String, String>> {
    fun v(x: Any?) = x?.toString() ?: "–"
    if (s == null) return listOf("" to "Waiting for the player…")
    val lines = mutableListOf(
        "Decoder    " to (s.decoder?.let { if (it == "mediacodec" || it == "mediacodec-copy") "$it (hardware)" else it } ?: "software"),
        "Video      " to listOfNotNull(s.codec, s.size, s.fps?.let { "%.1f fps".format(java.util.Locale.ROOT, it) }).joinToString(" · ").ifEmpty { "–" },
        "Color      " to v(s.hdr),
        "Bitrate    " to "video ${v(s.videoKbps?.let { "$it kbit/s" })} · audio ${v(s.audioKbps?.let { "$it kbit/s" })}",
        "Dropped    " to "output ${v(s.dropped)} · decoder ${v(s.decoderDropped)}",
        "Buffered   " to v(s.bufferedSecs?.let { "%.0f s".format(java.util.Locale.ROOT, it) }),
        "Network    " to v((swarm?.let { it.bytesPerSec / 1000L } ?: s.speedKbps)?.let { "$it kB/s" }),
    )
    if (swarm != null) {
        lines += "Swarm      " to "${swarm.connectedPeers} peers (${swarm.seenPeers} seen)"
    }
    return lines
}

private fun label(t: Track): String {
    val name = listOfNotNull(t.title?.takeIf { it.isNotBlank() }, t.lang?.uppercase(), t.codec).joinToString(" · ")
    return name.ifBlank { "Track ${t.id}" }
}

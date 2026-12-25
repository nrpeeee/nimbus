package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.ListItem
import androidx.tv.material3.ListItemDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.RankedStream
import dev.nimbus.media.tv.core.StreamsView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.PlayStart
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.rememberedFocus
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.Pill
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.focusBorder
import dev.nimbus.media.tv.ui.components.formatSize
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope

@Composable
fun SourcesScreen(core: Core, screen: Screen.Sources, appScope: CoroutineScope) {
    val nav = LocalNav.current
    val data = rememberLoad(core, screen) { core.streams(screen.target) to core.settings().quickPlay }
    val starter = remember(screen) { PlayStart(appScope) { core.stop() } }
    val starting = starter.pending
    // Back while a source is still loading: it must not start playing behind another screen.
    DisposableEffect(starter) { onDispose { starter.leave() } }
    var autoPlayed by remember(screen) { mutableStateOf(false) }

    fun start(s: RankedStream) {
        starter.start(
            s.id,
            play = {
                core.play(s.id, screen.fromStart)
                true
            },
            onStarted = { nav.replaceWithPlayer() },
            onError = { nav.toast(it.userMessage(), true) },
        )
    }

    Column(Modifier.fillMaxSize().padding(top = 40.dp)) {
        Column(Modifier.padding(horizontal = 56.dp, vertical = 8.dp)) {
            Text("Choose a source", style = MaterialTheme.typography.headlineMedium, color = Neon.c.text)
            Text(screen.title, style = MaterialTheme.typography.bodyLarge, color = Neon.c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
        }
        when (val s = data.state) {
            Load.Loading -> LoadingBox(Modifier.fillMaxSize())
            is Load.Err -> MessageBox("Couldn't get sources", s.message) { NeonButton("Try again", data.reload, primary = true) }
            is Load.Ok -> {
                val (view, quickPlay) = s.value
                val firstPlayable = view.streams.firstOrNull { it.playable }
                LaunchedEffect(view) {
                    if (quickPlay && screen.allowQuickPlay && !autoPlayed && firstPlayable != null) {
                        autoPlayed = true
                        start(firstPlayable)
                    }
                }
                SourceList(view, starting, ::start)
            }
        }
    }
}

@Composable
private fun SourceList(view: StreamsView, starting: String?, onPick: (RankedStream) -> Unit) {
    val c = Neon.c
    if (view.streams.isEmpty()) {
        MessageBox(
            "No sources found",
            view.failures.joinToString("\n") { "${it.providerName}: ${it.message}" }.ifBlank { "None of your extensions had a stream for this." },
        )
        return
    }
    val firstPlayable = view.streams.firstOrNull { it.playable }?.id
    LazyColumn(contentPadding = PaddingValues(start = 48.dp, end = 48.dp, top = 12.dp, bottom = 48.dp)) {
        itemsIndexed(view.streams, key = { index, r -> "${r.id}|$index" }) { _, r ->
            val q = r.quality
            val lines = (r.stream.name ?: r.stream.providerName).split('\n').map { it.trim() }.filter { it.isNotEmpty() }
            val desc = (r.stream.description ?: r.stream.filename ?: "").replace('\n', ' ').trim()
            ListItem(
                selected = false,
                enabled = r.playable,
                onClick = { onPick(r) },
                modifier = Modifier.padding(vertical = 3.dp).rememberedFocus(r.id, initial = r.id == firstPlayable),
                shape = ListItemDefaults.shape(RoundedCornerShape(12.dp)),
                colors = ListItemDefaults.colors(
                    containerColor = Color.Transparent,
                    focusedContainerColor = c.surface2,
                    contentColor = c.text2,
                    focusedContentColor = c.text,
                    disabledContainerColor = Color.Transparent,
                    disabledContentColor = c.muted,
                ),
                border = ListItemDefaults.border(focusedBorder = focusBorder(12.dp, gap = 0.dp)),
                leadingContent = {
                    Box(Modifier.width(72.dp), contentAlignment = Alignment.Center) {
                        if (starting == r.id) Spinner(28.dp) else {
                            // A dash when the source doesn't say; it may be any resolution.
                            Text(q.resolution ?: "–", style = MaterialTheme.typography.titleMedium, color = if (r.playable) c.text else c.muted)
                        }
                    }
                },
                overlineContent = { Text(r.stream.providerName, color = c.muted) },
                headlineContent = {
                    Text(lines.joinToString(" · ").ifBlank { r.stream.providerName }, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium)
                },
                supportingContent = {
                    Column {
                        if (desc.isNotEmpty()) Text(desc, maxLines = 2, overflow = TextOverflow.Ellipsis, color = c.muted)
                        if (r.stream.source.kind == "torrent" && r.playable) {
                            Text("Downloaded peer to peer; other peers can see your IP address", color = c.warn)
                        }
                        if (!r.playable) Text(r.unsupportedReason ?: "Can't be played on this device", color = c.warn)
                    }
                },
                trailingContent = {
                    Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        if (q.cacheStatus == "cached") Pill("Instant", c.ok)
                        else if (q.cacheStatus == "uncached") Pill("Uncached", c.warn)
                        if (r.stream.source.kind == "torrent") Pill("Torrent", c.warn)
                        if (q.seeders != null && (r.stream.source.kind == "torrent" || q.cacheStatus != "cached")) {
                            Pill("${q.seeders} seeders", if (r.stream.source.kind == "torrent" && q.seeders < 3) c.warn else c.muted)
                        }
                        if (r.stream.expires) Pill("Expiring link", c.muted)
                        if (q.dolbyVision) Pill("DV") else if (q.hdr) Pill("HDR")
                        formatSize(q.sizeBytes)?.let { Pill(it, c.muted) }
                    }
                },
            )
        }
        if (view.failures.isNotEmpty()) {
            item("failures") {
                Text(
                    view.failures.joinToString("\n") { "${it.providerName}: ${it.message}" },
                    Modifier.padding(16.dp), color = c.danger, style = MaterialTheme.typography.bodySmall,
                )
            }
        }
    }
}


package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.ListItem
import androidx.tv.material3.ListItemDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.DetailsView
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.Video
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.rememberedFocus
import dev.nimbus.media.tv.ui.components.Art
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.NimbusIcons
import dev.nimbus.media.tv.ui.components.Pill
import dev.nimbus.media.tv.ui.components.ProgressLine
import dev.nimbus.media.tv.ui.components.episodeLabel
import dev.nimbus.media.tv.ui.components.focusBorder
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

@Composable
fun DetailsScreen(core: Core, screen: Screen.Details) {
    val d = rememberLoad(core, screen, setOf(CoreEvent.LibraryChanged)) {
        core.details(screen.mediaType, screen.id, screen.providerHint)
    }
    when (val s = d.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load this title", s.message) { NeonButton("Try again", d.reload, primary = true) }
        is Load.Ok -> DetailsContent(core, s.value)
    }
}

@Composable
private fun DetailsContent(core: Core, view: DetailsView) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val m = view.details
    val episodic = m.videos.isNotEmpty() && m.mediaType != "movie"
    val seasons = remember(m.videos) { m.videos.mapNotNull { it.season }.distinct().sorted() }
    val resume = view.resume
    var season by rememberSaveable(m.id) {
        val fromResume = resume?.videoId?.let { id -> m.videos.firstOrNull { it.id == id }?.season }
        mutableStateOf(fromResume ?: seasons.firstOrNull { it > 0 } ?: seasons.firstOrNull())
    }
    var favorite by remember(view) { mutableStateOf(view.favorite) }
    val progressByVideo = remember(view.progress) { view.progress.associateBy { it.key.videoId } }

    fun target(videoId: String?) = PlayableRef(m.mediaType, m.id, videoId)
    fun open(video: Video?, fromStart: Boolean = false) {
        val title = if (video != null) listOfNotNull(m.name, episodeLabel(video.season, video.episode)).joinToString(" · ") else m.name
        nav.open(Screen.Sources(target(video?.id), title, fromStart))
    }
    val firstEpisode = remember(m.videos, seasons) {
        val s0 = seasons.firstOrNull { it > 0 } ?: seasons.firstOrNull()
        m.videos.filter { it.season == s0 }.minByOrNull { it.episode ?: Int.MAX_VALUE } ?: m.videos.firstOrNull()
    }

    Box(Modifier.fillMaxSize()) {
        // Backdrop on the right, faded into the page like the desktop hero.
        Box(Modifier.fillMaxWidth().height(520.dp)) {
            Art(m.background ?: m.poster, "", Modifier.fillMaxSize(), ContentScale.Crop)
            Box(Modifier.fillMaxSize().background(Brush.horizontalGradient(0f to c.bg, 0.45f to c.bg.copy(alpha = .86f), 1f to c.bg.copy(alpha = .25f))))
            Box(Modifier.fillMaxSize().background(Brush.verticalGradient(0.5f to Color.Transparent, 1f to c.bg)))
        }
        LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(top = 56.dp, bottom = 56.dp)) {
            item("hero") {
                Column(Modifier.padding(horizontal = 56.dp).widthIn(max = 720.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    if (!m.logo.isNullOrBlank()) {
                        Art(m.logo, m.name, Modifier.height(96.dp).widthIn(max = 420.dp), ContentScale.Fit)
                    } else {
                        Text(m.name, style = MaterialTheme.typography.displaySmall, color = c.text, maxLines = 2, overflow = TextOverflow.Ellipsis)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        val meta = listOfNotNull(typeLabel(m.mediaType), m.releaseInfo, m.runtime, m.rating?.let { "★ %.1f".format(it) }, m.genres.take(3).joinToString(", ").ifBlank { null })
                        Text(meta.joinToString("  ·  "), style = MaterialTheme.typography.bodyMedium, color = c.text2)
                        if (view.offline) Pill("Offline copy", c.warn)
                    }
                    m.description?.let {
                        Text(it, style = MaterialTheme.typography.bodyLarge, color = c.text2, maxLines = 4, overflow = TextOverflow.Ellipsis)
                    }
                    if (m.cast.isNotEmpty()) {
                        Text("Cast: " + m.cast.take(5).joinToString(", "), style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1)
                    }
                    ButtonRow(Modifier.padding(top = 8.dp)) {
                        if (resume != null && resume.positionMs > 0) {
                            val video = resume.videoId?.let { id -> m.videos.firstOrNull { it.id == id } }
                            NeonButton("Resume · ${resume.label}", { open(video) }, Modifier.rememberedFocus("play", initial = true), Icons.Filled.PlayArrow, primary = true)
                            NeonButton("Start over", { open(video, fromStart = true) }, icon = Icons.Filled.Refresh)
                        } else if (episodic) {
                            val label = firstEpisode?.let { "Play " + (episodeLabel(it.season, it.episode) ?: "") }?.trim() ?: "Play"
                            NeonButton(label, { open(firstEpisode) }, Modifier.rememberedFocus("play", initial = true), Icons.Filled.PlayArrow, primary = true)
                        } else {
                            NeonButton("Play", { open(null) }, Modifier.rememberedFocus("play", initial = true), Icons.Filled.PlayArrow, primary = true)
                        }
                        NeonButton(
                            if (favorite) "In Library" else "Add to Library",
                            {
                                val next = !favorite
                                favorite = next
                                scope.launch {
                                    attempt { core.setFavorite(m.mediaType, m.id, next) }
                                        .onFailure { favorite = !next; nav.toast(it.userMessage(), true) }
                                }
                            },
                            icon = if (favorite) NimbusIcons.Bookmark else NimbusIcons.BookmarkOutline,
                        )
                    }
                }
            }
            if (episodic) {
                if (seasons.size > 1) {
                    item("seasons") {
                        LazyRow(
                            contentPadding = PaddingValues(horizontal = 56.dp),
                            horizontalArrangement = Arrangement.spacedBy(10.dp),
                            modifier = Modifier.padding(top = 36.dp, bottom = 8.dp),
                        ) {
                            items(seasons) { s ->
                                NeonButton(if (s == 0) "Specials" else "Season $s", { season = s }, Modifier.rememberedFocus("season|$s"), selected = s == season)
                            }
                        }
                    }
                } else {
                    item("sp") { Box(Modifier.height(28.dp)) }
                }
                val eps = m.videos.filter { seasons.isEmpty() || it.season == season }.distinctBy { it.id }.sortedBy { it.episode ?: 0 }
                items(eps, key = { it.id }) { v ->
                    val p = progressByVideo[v.id]
                    ListItem(
                        selected = false,
                        onClick = { open(v) },
                        modifier = Modifier.padding(horizontal = 48.dp, vertical = 3.dp).rememberedFocus("ep|" + v.id),
                        shape = ListItemDefaults.shape(RoundedCornerShape(12.dp)),
                        colors = ListItemDefaults.colors(
                            containerColor = Color.Transparent,
                            focusedContainerColor = c.surface2,
                            contentColor = c.text2,
                            focusedContentColor = c.text,
                        ),
                        border = ListItemDefaults.border(focusedBorder = focusBorder(12.dp, gap = 0.dp)),
                        leadingContent = {
                            Box(Modifier.width(176.dp).height(99.dp).clip(RoundedCornerShape(8.dp))) {
                                Art(v.thumbnail, episodeLabel(v.season, v.episode) ?: v.title, Modifier.fillMaxSize())
                                if (p != null) Box(Modifier.align(Alignment.BottomCenter).padding(6.dp)) { ProgressLine(if (p.completed) 1f else p.fraction) }
                            }
                        },
                        overlineContent = {
                            Text(
                                listOfNotNull(episodeLabel(v.season, v.episode), v.released?.take(10), if (p?.completed == true) "Watched" else p?.let { "${formatTime(it.positionMs)} watched" })
                                    .joinToString("  ·  "),
                                color = c.muted,
                            )
                        },
                        headlineContent = { Text(v.title, maxLines = 1, overflow = TextOverflow.Ellipsis, style = MaterialTheme.typography.titleMedium) },
                        supportingContent = v.overview?.let { o -> { Text(o, maxLines = 2, overflow = TextOverflow.Ellipsis, color = c.muted) } },
                    )
                }
            }
        }
    }
}

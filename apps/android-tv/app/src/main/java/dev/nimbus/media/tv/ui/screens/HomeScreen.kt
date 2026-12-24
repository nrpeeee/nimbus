package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.WatchEntry
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.Nav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MediaRow
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.NimbusIcons
import dev.nimbus.media.tv.ui.components.PosterCard
import dev.nimbus.media.tv.ui.components.SectionTitle
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.theme.Neon

/** The core arranges the rows by the settings, so a change there reloads them too. */
private val homeRefresh = setOf(CoreEvent.LibraryChanged, CoreEvent.HomeChanged, CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)

fun detailsOf(m: MediaSummary) = Screen.Details(m.mediaType, m.id, m.providerId.ifBlank { null })

@Composable
fun HomeScreen(core: Core) {
    val nav = LocalNav.current
    val home = rememberLoad(core, "home", homeRefresh) { core.home() }
    when (val s = home.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load Home", s.message) { NeonButton("Try again", home.reload, primary = true) }
        is Load.Ok -> {
            val v = s.value
            val rows = v.rows.filter { !it.hidden }
            val showContinue = v.continueWatching.isNotEmpty()
            if (rows.isEmpty() && !showContinue) {
                MessageBox("Nothing on Home", "Install an extension, or choose which rows Home should show.") {
                    NeonButton("Customize Home", { nav.open(Screen.HomeEditor) })
                    NeonButton("Open Extensions", { nav.top(Screen.Top.Addons) }, icon = NimbusIcons.Puzzle, primary = true)
                }
                return
            }
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp),
                verticalArrangement = Arrangement.spacedBy(30.dp),
            ) {
                item("header") { HomeHeader(nav) }
                if (showContinue) {
                    item("continue") { ContinueRow(v.continueWatching, initialFocus = true) { nav.open(detailsOf(it.summary)) } }
                }
                val firstRow = rows.indexOfFirst { it.items.isNotEmpty() }.takeIf { !showContinue }
                itemsIndexed(rows, key = { _, r -> r.key }) { i, row ->
                    when {
                        row.error != null && row.items.isEmpty() -> Column(Modifier.padding(horizontal = 48.dp)) {
                            SectionTitle(row.title, trailing = row.providerName)
                            Text(row.error, color = Neon.c.danger, style = MaterialTheme.typography.bodyMedium)
                        }
                        row.items.isEmpty() -> {}
                        else -> MediaRow(
                            row.title,
                            row.items,
                            onOpen = { nav.open(detailsOf(it)) },
                            trailing = listOfNotNull(typeLabel(row.mediaType), row.providerName, "offline".takeIf { row.stale }).joinToString(" · "),
                            initialFocus = i == firstRow,
                            onSeeAll = { nav.open(Screen.Catalog(row.providerId, row.catalogId, row.mediaType)) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun HomeHeader(nav: Nav) {
    Row(Modifier.fillMaxWidth().padding(horizontal = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Text("Home", style = MaterialTheme.typography.headlineMedium, color = Neon.c.text)
        Spacer(Modifier.weight(1f))
        NeonButton("Customize Home", { nav.open(Screen.HomeEditor) })
    }
}

@Composable
fun Header(title: String, subtitle: String? = null) {
    Row(Modifier.padding(horizontal = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Column {
            Text(title, style = MaterialTheme.typography.headlineMedium, color = Neon.c.text)
            if (subtitle != null) Text(subtitle, style = MaterialTheme.typography.bodyMedium, color = Neon.c.muted)
        }
    }
}

@Composable
fun ContinueRow(
    entries: List<WatchEntry>,
    title: String = "Continue watching",
    initialFocus: Boolean = false,
    onOpen: (WatchEntry) -> Unit,
) {
    val unique = entries.distinctBy { it.summary.id + "|" + it.progress.key.videoId }
    Column {
        SectionTitle(title, Modifier.padding(start = 48.dp))
        LazyRow(
            contentPadding = PaddingValues(horizontal = 48.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(18.dp),
        ) {
            itemsIndexed(unique, key = { _, e -> e.summary.id + "|" + e.progress.key.videoId }) { i, e ->
                val left = (e.progress.durationMs - e.progress.positionMs).coerceAtLeast(0)
                val sub = listOfNotNull(
                    e.videoTitle,
                    if (e.progress.completed) "Watched" else "${formatTime(left)} left",
                ).joinToString(" · ")
                PosterCard(
                    e.summary, { onOpen(e) }, wide = true, progress = e.progress.fraction, subtitle = sub,
                    focusId = "$title|${e.summary.id}|${e.progress.key.videoId}", initialFocus = initialFocus && i == 0,
                )
            }
        }
    }
}

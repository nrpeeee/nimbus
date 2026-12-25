package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.Card
import androidx.tv.material3.CardDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.DiscoverCatalog
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.epgProgress
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.Art
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.ProgressLine
import dev.nimbus.media.tv.ui.components.focusBorder
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.phone.PButton
import dev.nimbus.media.tv.ui.phone.PChip
import dev.nimbus.media.tv.ui.phone.PTitle
import dev.nimbus.media.tv.ui.rememberedFocus
import dev.nimbus.media.tv.ui.theme.Neon

/** True for live TV and channel media types. */
fun isLiveMediaType(mediaType: String): Boolean = mediaType == "tv" || mediaType == "channel"

/** In-memory list of loaded live channels for instant ChannelUp/ChannelDown zapping. */
object LiveChannelList {
    @Volatile var channels: List<MediaSummary> = emptyList()
        private set

    fun update(items: List<MediaSummary>) {
        channels = items.distinctBy { it.mediaType + "|" + it.providerId + "|" + it.id }
    }

    /** Returns the adjacent channel in [channels] wrapping around, or null if unavailable. */
    fun adjacent(currentId: String, step: Int): MediaSummary? {
        val list = channels
        if (list.size < 2) return null
        val idx = list.indexOfFirst { it.id == currentId }
        if (idx < 0) return null
        val next = (idx + step + list.size) % list.size
        return list[next]
    }
}

@Composable
fun LiveScreen(core: Core) {
    val nav = LocalNav.current
    val catalogs = rememberLoad(core, "live-catalogs", setOf(CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)) {
        core.discoverCatalogs()
    }
    when (val s = catalogs.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load live channels", s.message) { NeonButton("Try again", catalogs.reload, primary = true) }
        is Load.Ok -> {
            val available = s.value.filter { isLiveMediaType(it.catalog.mediaType) }
            if (available.isEmpty()) {
                MessageBox("No live channel catalogs", "Install or enable an extension that provides TV or channel catalogs.") {
                    NeonButton("Open Extensions", { nav.top(Screen.Top.Addons) }, primary = true)
                }
            } else {
                LiveContent(core, available)
            }
        }
    }
}

@Composable
private fun LiveContent(core: Core, catalogs: List<DiscoverCatalog>) {
    val nav = LocalNav.current
    val c = Neon.c
    var selectedKey by rememberSaveable { mutableStateOf<String?>(null) }
    var genre by rememberSaveable { mutableStateOf<String?>(null) }

    val selected = catalogs.firstOrNull { catalogKey(it) == selectedKey } ?: catalogs.first()
    val activeKey = catalogKey(selected)
    val activeGenre = effectiveGenre(selected.catalog, genre)
    val pager = rememberCatalogPager(core, selected, activeGenre)
    val items = pager.items
    LaunchedEffect(items) {
        if (items.isNotEmpty()) LiveChannelList.update(items)
    }

    Column(Modifier.fillMaxSize().padding(top = 32.dp)) {
        Text(
            "Live",
            style = MaterialTheme.typography.headlineMedium,
            color = c.text,
            modifier = Modifier.padding(horizontal = 48.dp),
        )
        Text(
            "Channels and live TV from your extensions.",
            style = MaterialTheme.typography.bodyMedium,
            color = c.muted,
            modifier = Modifier.padding(horizontal = 48.dp, vertical = 2.dp),
        )
        if (catalogs.size > 1) {
            LazyRow(
                state = rememberLazyListState(catalogs.indexOf(selected)),
                contentPadding = PaddingValues(horizontal = 48.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                items(catalogs.size, key = { catalogKey(catalogs[it]) }) { index ->
                    val catalog = catalogs[index]
                    NeonButton(
                        "${catalog.catalog.name} · ${catalog.providerName}",
                        {
                            selectedKey = catalogKey(catalog)
                            genre = effectiveGenre(catalog.catalog, null)
                        },
                        selected = catalogKey(catalog) == activeKey,
                    )
                }
            }
        }
        val genres = selected.catalog.genres.distinct()
        if (genres.isNotEmpty()) {
            LazyRow(
                contentPadding = PaddingValues(horizontal = 48.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (!selected.catalog.genreRequired) {
                    item("all") { NeonButton("All", { genre = null }, selected = activeGenre == null) }
                }
                items(genres.size, key = { genres[it] }) { index ->
                    val g = genres[index]
                    NeonButton(g, { genre = g }, selected = activeGenre == g)
                }
            }
        }

        val err = pager.error
        when {
            pager.loading && items.isEmpty() -> LoadingBox(Modifier.fillMaxSize())
            err != null && items.isEmpty() -> MessageBox("Couldn't load channels", err) {
                NeonButton("Try again", pager::reload, primary = true)
            }
            items.isEmpty() -> MessageBox("No channels here", "Try another genre or catalog.")
            else -> LazyVerticalGrid(
                columns = GridCells.Adaptive(minSize = 260.dp),
                contentPadding = PaddingValues(horizontal = 48.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(18.dp),
                horizontalArrangement = Arrangement.spacedBy(18.dp),
                modifier = Modifier.fillMaxSize(),
            ) {
                itemsIndexed(items, key = { _, m -> m.mediaType + "|" + m.providerId + "|" + m.id }) { i, ch ->
                    LiveChannelCard(
                        item = ch,
                        initialFocus = i == 0,
                        onTune = {
                            nav.open(Screen.Sources(PlayableRef(ch.mediaType, ch.id), ch.name, fromStart = true, allowQuickPlay = true))
                        },
                    )
                }
                if (pager.hasMore) {
                    item(span = { GridItemSpan(maxLineSpan) }) {
                        LaunchedEffect(items.size) { pager.loadMore() }
                        LoadingBox(Modifier.fillMaxWidth().padding(12.dp))
                    }
                }
            }
        }
    }
}

@Composable
private fun LiveChannelCard(item: MediaSummary, initialFocus: Boolean, onTune: () -> Unit) {
    val c = Neon.c
    val progress = epgProgress(item.epgNow)
    Card(
        onClick = onTune,
        modifier = Modifier
            .fillMaxWidth()
            .rememberedFocus("live|${item.providerId}|${item.id}", initialFocus),
        shape = CardDefaults.shape(RoundedCornerShape(12.dp)),
        colors = CardDefaults.colors(containerColor = c.surface),
        scale = CardDefaults.scale(focusedScale = 1.03f),
        border = CardDefaults.border(focusedBorder = focusBorder(12.dp)),
    ) {
        Column(Modifier.fillMaxWidth()) {
            Box(Modifier.fillMaxWidth().height(136.dp)) {
                Art(item.poster, item.name, Modifier.fillMaxSize())
                Box(
                    Modifier.fillMaxSize()
                        .background(Brush.verticalGradient(0.45f to Color.Transparent, 1f to c.surface.copy(alpha = 0.92f))),
                )
                Text(
                    typeLabel(item.mediaType),
                    style = MaterialTheme.typography.labelSmall,
                    color = c.accent,
                    modifier = Modifier.align(Alignment.BottomStart).padding(horizontal = 12.dp, vertical = 8.dp),
                )
            }
            Column(Modifier.padding(12.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text(item.name, style = MaterialTheme.typography.titleSmall, color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                if (item.epgNow != null) {
                    Text(
                        "Now · ${item.epgNow.title}",
                        style = MaterialTheme.typography.bodySmall,
                        color = c.text2,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                    if (progress != null) {
                        ProgressLine(progress, thickness = 3.dp)
                    }
                    item.epgNext?.let { nxt ->
                        Text(
                            "Next · ${nxt.title}",
                            style = MaterialTheme.typography.labelSmall,
                            color = c.muted,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                    }
                } else {
                    val sub = item.genres.joinToString(" · ").ifBlank { item.description ?: "" }
                    if (sub.isNotBlank()) {
                        Text(sub, style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

@Composable
fun PhoneLive(core: Core) {
    val nav = LocalNav.current
    val catalogs = rememberLoad(core, "phone-live-catalogs", setOf(CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)) {
        core.discoverCatalogs()
    }
    when (val s = catalogs.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load live channels", s.message) { PButton("Try again", catalogs.reload, primary = true) }
        is Load.Ok -> {
            val available = s.value.filter { isLiveMediaType(it.catalog.mediaType) }
            if (available.isEmpty()) {
                MessageBox("No live channel catalogs", "Install or enable an extension that provides TV or channel catalogs.") {
                    PButton("Open Extensions", { nav.top(Screen.Top.Addons) }, primary = true)
                }
            } else {
                PhoneLiveContent(core, available)
            }
        }
    }
}

@Composable
private fun PhoneLiveContent(core: Core, catalogs: List<DiscoverCatalog>) {
    val nav = LocalNav.current
    val c = Neon.c
    var selectedKey by rememberSaveable { mutableStateOf<String?>(null) }
    var genre by rememberSaveable { mutableStateOf<String?>(null) }

    val selected = catalogs.firstOrNull { catalogKey(it) == selectedKey } ?: catalogs.first()
    val activeGenre = effectiveGenre(selected.catalog, genre)
    val pager = rememberCatalogPager(core, selected, activeGenre)
    val items = pager.items
    LaunchedEffect(items) {
        if (items.isNotEmpty()) LiveChannelList.update(items)
    }

    Column(Modifier.fillMaxSize()) {
        PTitle("Live", Modifier.padding(top = 12.dp))
        if (catalogs.size > 1) {
            LazyRow(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                items(catalogs.size, key = { catalogKey(catalogs[it]) }) { i ->
                    val cat = catalogs[i]
                    PChip(cat.catalog.name, catalogKey(cat) == catalogKey(selected)) {
                        selectedKey = catalogKey(cat)
                        genre = effectiveGenre(cat.catalog, null)
                    }
                }
            }
        }
        when {
            pager.loading && items.isEmpty() -> LoadingBox(Modifier.fillMaxSize())
            pager.error != null && items.isEmpty() -> MessageBox("Couldn't load channels", pager.error) {
                PButton("Try again", pager::reload, primary = true)
            }
            items.isEmpty() -> MessageBox("No channels here", "Try another catalog.")
            else -> LazyColumn(contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                items(items.distinctBy { it.mediaType + "|" + it.providerId + "|" + it.id }, key = { it.mediaType + "|" + it.providerId + "|" + it.id }) { ch ->
                    val progress = epgProgress(ch.epgNow)
                    Row(
                        Modifier.fillMaxWidth()
                            .clip(RoundedCornerShape(12.dp))
                            .background(c.surface)
                            .clickable {
                                nav.open(Screen.Sources(PlayableRef(ch.mediaType, ch.id), ch.name, fromStart = true, allowQuickPlay = true))
                            }
                            .padding(12.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Box(Modifier.height(54.dp).fillMaxWidth(0.28f).clip(RoundedCornerShape(8.dp))) {
                            Art(ch.poster, ch.name, Modifier.fillMaxSize())
                        }
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(3.dp)) {
                            Text(ch.name, style = MaterialTheme.typography.titleSmall, color = c.text, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            if (ch.epgNow != null) {
                                Text("Now · ${ch.epgNow.title}", style = MaterialTheme.typography.bodySmall, color = c.text2, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                if (progress != null) ProgressLine(progress, thickness = 3.dp)
                                ch.epgNext?.let { nxt ->
                                    Text("Next · ${nxt.title}", style = MaterialTheme.typography.labelSmall, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis)
                                }
                            } else {
                                Text(typeLabel(ch.mediaType), style = MaterialTheme.typography.labelSmall, color = c.accent)
                            }
                        }
                    }
                }
            }
        }
    }
}

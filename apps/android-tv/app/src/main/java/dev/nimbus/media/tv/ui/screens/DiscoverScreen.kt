package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.DiscoverCatalog
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.PosterCard
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.theme.Neon

@Composable
fun DiscoverScreen(core: Core, start: Screen.Catalog? = null) {
    val nav = LocalNav.current
    val catalogs = rememberLoad(core, "discover-catalogs", setOf(CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)) {
        core.discoverCatalogs()
    }
    when (val s = catalogs.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load catalogs", s.message) { NeonButton("Try again", catalogs.reload, primary = true) }
        is Load.Ok -> {
            val available = browsableCatalogs(s.value)
            if (available.isEmpty()) {
                MessageBox("No catalogs yet", "Install an extension that provides catalogs to browse here.") {
                    NeonButton("Open Extensions", { nav.top(Screen.Top.Addons) }, primary = true)
                }
            } else {
                DiscoverContent(core, available, start?.let(::catalogKey))
            }
        }
    }
}

@Composable
private fun DiscoverContent(core: Core, catalogs: List<DiscoverCatalog>, startKey: String?) {
    val nav = LocalNav.current
    val c = Neon.c
    var selectedKey by rememberSaveable { mutableStateOf(startKey) }
    var genre by rememberSaveable { mutableStateOf<String?>(null) }

    val selected = catalogs.firstOrNull { catalogKey(it) == selectedKey } ?: catalogs.first()
    val activeKey = catalogKey(selected)
    // Required genres have no "All"; use the first one until the viewer picks another.
    val activeGenre = effectiveGenre(selected.catalog, genre)
    val pager = rememberCatalogPager(core, selected, activeGenre)
    val items = pager.items
    val loading = pager.loading
    val error = pager.error

    Column(Modifier.fillMaxSize().padding(top = 32.dp)) {
        Text(
            "Discover",
            style = MaterialTheme.typography.headlineMedium,
            color = c.text,
            modifier = Modifier.padding(horizontal = 48.dp),
        )
        Text(
            "Browse every catalog your extensions provide.",
            style = MaterialTheme.typography.bodyMedium,
            color = c.muted,
            modifier = Modifier.padding(horizontal = 48.dp, vertical = 2.dp),
        )
        LazyRow(
            // The chosen catalog can be far along the row.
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
        val genres = selected.catalog.genres.distinct()
        if (genres.isNotEmpty()) {
            LazyRow(
                contentPadding = PaddingValues(horizontal = 48.dp, vertical = 5.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                if (!selected.catalog.genreRequired) {
                    item("all") {
                        NeonButton("All", { genre = null }, selected = activeGenre == null)
                    }
                }
                items(genres.size, key = { genres[it] }) { index ->
                    val g = genres[index]
                    NeonButton(g, { genre = g }, selected = activeGenre == g)
                }
            }
        }
        Text(
            listOf(selected.catalog.name, selected.providerName, typeLabel(selected.catalog.mediaType), activeGenre).filterNotNull().joinToString("  ·  "),
            style = MaterialTheme.typography.bodySmall,
            color = c.muted,
            modifier = Modifier.padding(horizontal = 48.dp, vertical = 4.dp),
        )
        Box(Modifier.weight(1f).fillMaxSize()) {
            when {
                loading && items.isEmpty() -> LoadingBox(Modifier.fillMaxSize())
                error != null && items.isEmpty() -> MessageBox("Couldn't load this catalog", error) {
                    NeonButton("Try again", pager::reload, primary = true)
                }
                items.isEmpty() -> MessageBox("Nothing in this catalog", "Try another genre or catalog.")
                else -> LazyVerticalGrid(
                    columns = GridCells.Adaptive(minSize = 150.dp),
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(horizontal = 48.dp, vertical = 16.dp),
                    horizontalArrangement = Arrangement.spacedBy(18.dp),
                    verticalArrangement = Arrangement.spacedBy(20.dp),
                ) {
                    itemsIndexed(items, key = { _, m -> "${m.providerId}|${m.id}" }) { index, item ->
                        PosterCard(item, { nav.open(detailsOf(item)) }, initialFocus = index == 0)
                    }
                    if (pager.hasMore) {
                        item(span = { GridItemSpan(maxLineSpan) }) {
                            Box(Modifier.fillMaxSize().padding(vertical = 12.dp)) {
                                // One button throughout, so focus stays on it while the next page loads.
                                NeonButton(if (loading) "Loading…" else "Load more", pager::loadMore)
                            }
                        }
                    }
                }
            }
        }
    }
}

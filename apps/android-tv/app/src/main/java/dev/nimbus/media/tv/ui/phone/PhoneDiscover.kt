package dev.nimbus.media.tv.ui.phone

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.GridItemSpan
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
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
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.screens.Load
import dev.nimbus.media.tv.ui.screens.browsableCatalogs
import dev.nimbus.media.tv.ui.screens.catalogKey
import dev.nimbus.media.tv.ui.screens.catalogTypes
import dev.nimbus.media.tv.ui.screens.catalogsOfType
import dev.nimbus.media.tv.ui.screens.effectiveGenre
import dev.nimbus.media.tv.ui.screens.rememberCatalogPager
import dev.nimbus.media.tv.ui.screens.rememberLoad
import dev.nimbus.media.tv.ui.screens.typeFilterLabel
import dev.nimbus.media.tv.ui.theme.Neon

/** Every catalog the extensions provide, filtered by type and genre: the phone's version of the TV and desktop Discover. */
@Composable
fun PhoneDiscover(core: Core, start: Screen.Catalog? = null) {
    val nav = LocalNav.current
    val catalogs = rememberLoad(core, "discover-catalogs", setOf(CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged)) {
        core.discoverCatalogs()
    }
    when (val s = catalogs.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load catalogs", s.message) { PButton("Try again", catalogs.reload, primary = true) }
        is Load.Ok -> {
            val available = browsableCatalogs(s.value)
            if (available.isEmpty()) {
                MessageBox("No catalogs yet", "Install an extension that provides catalogs to browse here.") {
                    PButton("Open Extensions", { nav.top(Screen.Top.Addons) }, primary = true)
                }
            } else {
                PhoneDiscoverContent(core, available, start?.let(::catalogKey), start != null)
            }
        }
    }
}

@Composable
private fun PhoneDiscoverContent(core: Core, catalogs: List<DiscoverCatalog>, startKey: String?, opened: Boolean) {
    val nav = LocalNav.current
    val c = Neon.c
    var type by rememberSaveable { mutableStateOf<String?>(null) }
    var selectedKey by rememberSaveable { mutableStateOf(startKey) }
    var genre by rememberSaveable { mutableStateOf<String?>(null) }

    val types = catalogTypes(catalogs)
    val activeType = type?.takeIf { it in types }
    val shown = catalogsOfType(catalogs, activeType)
    val selected = shown.firstOrNull { catalogKey(it) == selectedKey } ?: shown.first()
    val activeKey = catalogKey(selected)
    val activeGenre = effectiveGenre(selected.catalog, genre)
    val pager = rememberCatalogPager(core, selected, activeGenre)

    LazyVerticalGrid(
        columns = GridCells.Adaptive(minSize = 104.dp),
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 16.dp, end = 16.dp, bottom = 16.dp),
        horizontalArrangement = Arrangement.spacedBy(10.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // The filters scroll away with the grid so the posters get the whole screen.
        item("header", span = { GridItemSpan(maxLineSpan) }) {
            Column(Modifier.fillMaxWidth().padding(top = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (opened) {
                    PButton("‹", { nav.back() }, description = "Back")
                }
                Text("Discover", style = MaterialTheme.typography.headlineMedium, color = c.text, modifier = Modifier.semantics { heading() })
                if (types.size > 1) {
                    FilterRow("Type") {
                        item("all") { PChip("All", activeType == null) { type = null } }
                        items(types.size, key = { types[it] }) { i ->
                            val t = types[i]
                            PChip(typeFilterLabel(t), activeType == t) { type = t }
                        }
                    }
                }
                FilterRow("Catalog", initial = shown.indexOf(selected)) {
                    items(shown.size, key = { catalogKey(shown[it]) }) { i ->
                        val cat = shown[i]
                        PChip("${cat.catalog.name} · ${cat.providerName}", catalogKey(cat) == activeKey) {
                            selectedKey = catalogKey(cat)
                            genre = null
                        }
                    }
                }
                val genres = selected.catalog.genres.distinct()
                if (genres.isNotEmpty()) {
                    FilterRow("Genre") {
                        if (!selected.catalog.genreRequired) item("all") { PChip("All", activeGenre == null) { genre = null } }
                        items(genres.size, key = { genres[it] }) { i ->
                            val g = genres[i]
                            PChip(g, activeGenre == g) { genre = g }
                        }
                    }
                }
                Text(
                    listOfNotNull(typeLabel(selected.catalog.mediaType), selected.providerName, activeGenre).joinToString("  ·  "),
                    style = MaterialTheme.typography.bodySmall,
                    color = c.muted,
                )
            }
        }
        val items = pager.items
        val error = pager.error
        when {
            pager.loading && items.isEmpty() -> item("loading", span = { GridItemSpan(maxLineSpan) }) {
                LoadingBox(Modifier.fillMaxWidth().padding(vertical = 48.dp))
            }
            error != null && items.isEmpty() -> item("error", span = { GridItemSpan(maxLineSpan) }) {
                MessageBox("Couldn't load this catalog", error) { PButton("Try again", pager::reload, primary = true) }
            }
            items.isEmpty() -> item("empty", span = { GridItemSpan(maxLineSpan) }) {
                MessageBox("Nothing in this catalog", "Try another genre or catalog.")
            }
            else -> {
                items(items, key = { "${it.providerId}|${it.id}" }) { m -> PPoster(m, { nav.openItem(m) }, width = null) }
                if (pager.hasMore) {
                    item("more", span = { GridItemSpan(maxLineSpan) }) {
                        Column(Modifier.fillMaxWidth().padding(vertical = 8.dp), horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            if (error != null) Text(error, color = c.warn, style = MaterialTheme.typography.bodySmall)
                            PButton(
                                if (pager.loading) "Loading…" else if (error != null) "Try again" else "Load more",
                                pager::loadMore,
                                enabled = !pager.loading,
                            )
                        }
                    }
                }
            }
        }
    }
}

/** One horizontally scrolling row of filter chips; [label] names the group for a screen reader. */
@Composable
private fun FilterRow(label: String, initial: Int = 0, content: androidx.compose.foundation.lazy.LazyListScope.() -> Unit) {
    LazyRow(
        state = rememberLazyListState(initial.coerceAtLeast(0)),
        modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
        horizontalArrangement = Arrangement.spacedBy(8.dp),
        content = content,
    )
}

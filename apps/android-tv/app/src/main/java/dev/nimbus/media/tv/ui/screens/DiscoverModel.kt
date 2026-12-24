package dev.nimbus.media.tv.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.Stable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import dev.nimbus.media.tv.core.CatalogDef
import dev.nimbus.media.tv.core.CatalogPage
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.DiscoverCatalog
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.ui.Screen
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

// What the TV and phone Discover screens share: which catalogs can be browsed, the type and genre filters, and paging.

fun catalogKey(c: DiscoverCatalog) = "${c.providerId}|${c.catalog.mediaType}|${c.catalog.id}"

fun catalogKey(s: Screen.Catalog) = "${s.providerId}|${s.mediaType}|${s.catalogId}"

/** Catalogs that can be browsed without a search query, each once. */
fun browsableCatalogs(all: List<DiscoverCatalog>): List<DiscoverCatalog> =
    all.filter { !it.catalog.searchOnly }.distinctBy(::catalogKey)

/** The media types the catalogs cover: movies and series first, then the rest in the order the extensions list them. */
fun catalogTypes(catalogs: List<DiscoverCatalog>): List<String> {
    val types = catalogs.map { it.catalog.mediaType }.distinct()
    val first = listOf("movie", "series").filter { it in types }
    return first + (types - first.toSet())
}

/** The catalogs of one type, or all of them when [type] is null. */
fun catalogsOfType(catalogs: List<DiscoverCatalog>, type: String?): List<DiscoverCatalog> =
    if (type == null) catalogs else catalogs.filter { it.catalog.mediaType == type }

/** The genre to load: the one picked if this catalog has it, else the first one when the catalog needs a genre. */
fun effectiveGenre(catalog: CatalogDef, picked: String?): String? =
    picked?.takeIf { it in catalog.genres } ?: catalog.genres.firstOrNull().takeIf { catalog.genreRequired }

/** A type as a filter label, in the plural. */
fun typeFilterLabel(t: String): String = when (t) {
    "movie" -> "Movies"
    "series" -> "Series"
    "tv" -> "Live TV"
    "channel" -> "Channels"
    else -> t.replaceFirstChar { it.uppercase() }
}

/** Merge the next page into what is shown; a catalog can repeat a title across pages. */
fun mergePage(current: List<MediaSummary>, page: List<MediaSummary>): List<MediaSummary> =
    (current + page).distinctBy { "${it.providerId}|${it.id}" }

/** The pages of one catalog and genre loaded so far. */
@Stable
class CatalogPager internal constructor(private val core: Core, private val scope: CoroutineScope) {
    var items by mutableStateOf<List<MediaSummary>>(emptyList())
        private set
    var hasMore by mutableStateOf(false)
        private set
    var loading by mutableStateOf(false)
        private set
    var error by mutableStateOf<String?>(null)
        private set
    internal var reloads by mutableIntStateOf(0)
        private set

    // Bumped whenever the catalog or genre changes, so a late "Load more" can't write into the new list.
    private var generation = 0
    private var catalog: DiscoverCatalog? = null
    private var genre: String? = null

    fun reload() {
        reloads++
    }

    private suspend fun page(c: DiscoverCatalog, g: String?, skip: Int): CatalogPage =
        core.catalogPage(c.providerId, c.catalog.id, c.catalog.mediaType, g, skip)

    internal suspend fun loadFirst(c: DiscoverCatalog, g: String?) {
        generation++
        catalog = c
        genre = g
        loading = true
        error = null
        items = emptyList()
        hasMore = false
        try {
            val p = page(c, g, 0)
            items = mergePage(emptyList(), p.items)
            hasMore = p.hasMore
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            error = e.userMessage()
        } finally {
            loading = false
        }
    }

    fun loadMore() {
        val c = catalog ?: return
        if (loading || !hasMore) return
        loading = true
        error = null
        val gen = generation
        val g = genre
        scope.launch {
            try {
                val p = page(c, g, items.size)
                if (gen != generation) return@launch
                items = mergePage(items, p.items)
                hasMore = p.hasMore
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                if (gen == generation) error = e.userMessage()
            } finally {
                if (gen == generation) loading = false
            }
        }
    }
}

/** Loads the first page of [catalog] whenever it or [genre] changes. */
@Composable
fun rememberCatalogPager(core: Core, catalog: DiscoverCatalog, genre: String?): CatalogPager {
    val scope = rememberCoroutineScope()
    val pager = remember(core) { CatalogPager(core, scope) }
    LaunchedEffect(catalogKey(catalog), genre, pager.reloads) { pager.loadFirst(catalog, genre) }
    return pager
}

package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.CatalogDef
import dev.nimbus.media.tv.core.DiscoverCatalog
import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.ui.screens.browsableCatalogs
import dev.nimbus.media.tv.ui.screens.catalogKey
import dev.nimbus.media.tv.ui.screens.catalogTypes
import dev.nimbus.media.tv.ui.screens.catalogsOfType
import dev.nimbus.media.tv.ui.screens.effectiveGenre
import dev.nimbus.media.tv.ui.screens.mergePage
import dev.nimbus.media.tv.ui.screens.typeFilterLabel
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class DiscoverModelTest {
    private fun cat(type: String, id: String, provider: String = "p", genres: List<String> = emptyList(), required: Boolean = false, searchOnly: Boolean = false) =
        DiscoverCatalog(provider, "Provider $provider", CatalogDef(id, type, "$id $type", genres = genres, genreRequired = required, searchOnly = searchOnly))

    @Test
    fun browsableDropsSearchOnlyAndDuplicates() {
        val list = listOf(cat("movie", "top"), cat("movie", "top"), cat("movie", "search", searchOnly = true), cat("series", "top"))
        assertEquals(listOf("p|movie|top", "p|series|top"), browsableCatalogs(list).map(::catalogKey))
    }

    @Test
    fun typesPutMoviesAndSeriesFirst() {
        val list = listOf(cat("tv", "live"), cat("series", "top"), cat("anime", "new"), cat("movie", "top"), cat("tv", "news"))
        assertEquals(listOf("movie", "series", "tv", "anime"), catalogTypes(list))
        assertEquals(listOf("live", "news"), catalogsOfType(list, "tv").map { it.catalog.id })
        assertEquals(list, catalogsOfType(list, null))
    }

    @Test
    fun genreFallsBackToFirstOnlyWhenRequired() {
        val optional = cat("movie", "a", genres = listOf("Drama", "Comedy")).catalog
        val required = cat("movie", "b", genres = listOf("Drama", "Comedy"), required = true).catalog
        assertNull(effectiveGenre(optional, null))
        assertEquals("Comedy", effectiveGenre(optional, "Comedy"))
        assertNull(effectiveGenre(optional, "Western")) // picked in another catalog
        assertEquals("Drama", effectiveGenre(required, null))
        assertEquals("Drama", effectiveGenre(required, "Western"))
        assertEquals("Comedy", effectiveGenre(required, "Comedy"))
    }

    @Test
    fun labelsAndPagesMerge() {
        assertEquals("Movies", typeFilterLabel("movie"))
        assertEquals("Live TV", typeFilterLabel("tv"))
        assertEquals("Anime", typeFilterLabel("anime"))
        val a = MediaSummary(id = "1", mediaType = "movie", name = "A", providerId = "p")
        val b = MediaSummary(id = "2", mediaType = "movie", name = "B", providerId = "p")
        assertEquals(listOf(a, b), mergePage(listOf(a), listOf(a, b)))
    }
}

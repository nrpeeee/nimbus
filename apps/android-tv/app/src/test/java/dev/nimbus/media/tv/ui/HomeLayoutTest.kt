package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.CatalogRow
import dev.nimbus.media.tv.ui.screens.arrangeHomeRows
import dev.nimbus.media.tv.ui.screens.homeRowKey
import dev.nimbus.media.tv.ui.screens.moveHomeRow
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeLayoutTest {
    private fun row(id: String) = CatalogRow(
        providerId = "p",
        providerName = "Provider",
        catalogId = id,
        mediaType = "movie",
        title = id,
    )

    private fun ids(rows: List<CatalogRow>) = rows.map { it.catalogId }

    @Test
    fun followsSavedOrderAndAppendsNewRows() {
        val rows = listOf(row("a"), row("b"), row("c"))
        val layout = arrangeHomeRows(rows, listOf(homeRowKey(row("c"))), emptyList())
        assertEquals(listOf("c", "a", "b"), ids(layout.shown))
    }

    @Test
    fun splitsHiddenRowsAndIgnoresOldKeys() {
        val rows = listOf(row("a"), row("b"), row("c"))
        val layout = arrangeHomeRows(
            rows,
            listOf("gone/movie/x", homeRowKey(row("a")), homeRowKey(row("b"))),
            listOf(homeRowKey(row("a"))),
        )
        assertEquals(listOf("b", "c"), ids(layout.shown))
        assertEquals(listOf("a"), ids(layout.hidden))
    }

    @Test
    fun dropsDuplicateRowsSoListKeysStayUnique() {
        val rows = listOf(row("a"), row("b"), row("a"))
        val layout = arrangeHomeRows(rows, emptyList(), emptyList())
        assertEquals(listOf("a", "b"), ids(layout.all))
        assertEquals(listOf("a", "b"), ids(layout.shown))
    }

    @Test
    fun movesRowsWithoutMutatingTheInput() {
        val keys = listOf("a", "b", "c")
        assertEquals(listOf("b", "a", "c"), moveHomeRow(keys, "b", -1))
        assertEquals(listOf("a", "c", "b"), moveHomeRow(keys, "b", 1))
        assertEquals(keys, moveHomeRow(keys, "a", -1))
        assertEquals(listOf("a", "b", "c"), keys)
    }
}
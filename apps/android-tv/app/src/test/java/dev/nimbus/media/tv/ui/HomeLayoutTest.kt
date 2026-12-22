package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.ui.screens.moveHomeRow
import org.junit.Assert.assertEquals
import org.junit.Test

class HomeLayoutTest {
    @Test
    fun movesRowsWithoutMutatingTheInput() {
        val keys = listOf("a", "b", "c")
        assertEquals(listOf("b", "a", "c"), moveHomeRow(keys, "b", -1))
        assertEquals(listOf("a", "c", "b"), moveHomeRow(keys, "b", 1))
        assertEquals(keys, moveHomeRow(keys, "a", -1))
        assertEquals(listOf("a", "b", "c"), keys)
    }
}
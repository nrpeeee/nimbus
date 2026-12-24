package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.PlayableRef
import org.junit.Assert.assertEquals
import org.junit.Test

class ScreenStackTest {
    private val stack = listOf(
        Screen.Top.Library,
        Screen.Catalog("mock", "top", "movie"),
        Screen.Details("series", "imdb:tt1", null),
        Screen.Sources(PlayableRef("series", "imdb:tt1", "imdb:tt1:1:2"), "Show \"two\"", fromStart = true),
        Screen.Player,
    )

    @Test
    fun a_rebuilt_activity_gets_every_screen_back() {
        assertEquals(stack, restoreScreens(saveScreens(stack)))
    }

    @Test
    fun a_restarted_app_neither_plays_by_itself_nor_shows_an_empty_player() {
        val restored = restoreScreens(saveScreens(stack, process = "before"), process = "after")
        assertEquals(stack.size - 1, restored.size)
        assertEquals(false, (restored.last() as Screen.Sources).allowQuickPlay)
    }
}

package dev.nimbus.media.tv.ui

import android.app.Application
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.test.junit4.createComposeRule
import androidx.test.ext.junit.runners.AndroidJUnit4
import dev.nimbus.media.tv.core.CoreEvent
import kotlinx.coroutines.flow.MutableSharedFlow
import org.junit.Assert.assertEquals
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config

@RunWith(AndroidJUnit4::class)
@Config(application = Application::class, sdk = [35])
class PlaybackEventsTest {
    @get:Rule val compose = createComposeRule()

    @Test
    fun theEndIsNoticedEvenWhenIdleFollowsAtOnce() {
        val events = MutableSharedFlow<CoreEvent>(extraBufferCapacity = 8)
        var episode by mutableStateOf("one")
        var state = ""
        val ended = mutableListOf<String>()
        compose.setContent {
            val current = episode
            PlaybackEvents(events, onEnded = { ended += current }) { if (it is CoreEvent.State) state = it.state }
        }
        compose.waitForIdle()
        episode = "two"
        compose.waitForIdle()
        events.tryEmit(CoreEvent.State("playing"))
        events.tryEmit(CoreEvent.State("ended"))
        events.tryEmit(CoreEvent.State("idle"))
        compose.waitForIdle()
        assertEquals("idle", state)
        assertEquals("once, for the episode on screen by then", listOf("two"), ended)
    }
}

package dev.nimbus.media.tv.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.rememberUpdatedState
import dev.nimbus.media.tv.core.CoreEvent
import kotlinx.coroutines.flow.Flow

/**
 * Hands a player screen the core's events, and calls [onEnded] when the video finishes. That comes from the event
 * itself: the core reports "idle" right after "ended", so an effect watching the state on screen may never see it end.
 */
@Composable
fun PlaybackEvents(events: Flow<CoreEvent>, onEnded: () -> Unit, onEvent: suspend (CoreEvent) -> Unit) {
    val ended by rememberUpdatedState(onEnded) // it depends on what is playing by then, not when the screen opened
    LaunchedEffect(events) {
        events.collect { e ->
            onEvent(e)
            if (e is CoreEvent.State && e.state == "ended") ended()
        }
    }
}

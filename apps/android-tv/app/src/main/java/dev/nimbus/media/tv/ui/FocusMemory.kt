package dev.nimbus.media.tv.ui

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.remember
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import kotlinx.coroutines.delay

/** Identifies the screen a composable belongs to, for [rememberedFocus]. */
val LocalScreenKey = staticCompositionLocalOf { "" }

/**
 * Remembers which item had focus on each screen, so coming back from a title
 * puts focus (and, with the saved scroll state, the row) where you left it.
 * With nothing remembered yet, the item marked [initial] takes focus.
 */
@Composable
fun Modifier.rememberedFocus(id: String, initial: Boolean = false): Modifier {
    val nav = LocalNav.current
    val screen = LocalScreenKey.current
    val requester = remember { FocusRequester() }
    LaunchedEffect(screen, id, initial) {
        val last = nav.focusMemory[screen]
        if (last == id || (last == null && initial)) {
            runCatching { requester.requestFocus() }
        } else if (last != null && initial) {
            // The remembered item may be gone (a finished title leaving Continue watching).
            // If nothing on this screen has taken focus after a short grace period, fall back to the initial item.
            delay(350)
            if (nav.focusMemory[screen] == last && nav.claimedFocusScreen != screen) {
                nav.focusMemory.remove(screen)
                runCatching { requester.requestFocus() }
            }
        }
    }
    return this
        .focusRequester(requester)
        .onFocusChanged {
            if (it.isFocused) {
                nav.focusMemory[screen] = id
                nav.claimedFocusScreen = screen
            }
        }
}

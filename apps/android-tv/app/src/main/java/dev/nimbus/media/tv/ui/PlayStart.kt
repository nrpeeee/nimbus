package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.attempt
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch

/**
 * Starts playback for one screen, one source at a time, and takes it back if the screen closes first. Cancelling the
 * coroutine isn't enough for that: a call into the core runs to its end, and the sound would start with no player on
 * screen. [scope] must outlive the screen. Main thread only.
 */
class PlayStart(private val scope: CoroutineScope, private val stop: suspend () -> Unit) {
    /** What is being started, for the screen to show; null when nothing is. */
    var pending by mutableStateOf<String?>(null)
        private set
    private var job: Job? = null
    private var left = false

    /** [play] returns whether something started; [onStarted] then runs, unless the screen has closed. */
    fun start(id: String, play: suspend () -> Boolean, onStarted: () -> Unit, onError: (Exception) -> Unit) {
        if (pending != null || left) return
        pending = id
        job = scope.launch {
            val started = try {
                play()
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                pending = null
                onError(e)
                return@launch
            }
            // Before [onStarted], which may close the screen: by then nothing is pending any more.
            pending = null
            if (started) onStarted()
        }
    }

    /** The screen is closing. Stops the core if something was still starting, or in any case with [always]. */
    fun leave(always: Boolean = false) {
        if (left) return
        left = true
        val wasStarting = pending != null
        job?.cancel()
        pending = null
        if (wasStarting || always) scope.launch { attempt { stop() } }
    }
}

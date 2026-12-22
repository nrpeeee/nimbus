package dev.nimbus.media.tv.ui

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withContext
import kotlinx.coroutines.yield
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class PlayStartTest {
    private val log = mutableListOf<String>()

    /** Like a call into the core: it finishes even when the coroutine that made it is cancelled. */
    private suspend fun coreCall(loaded: CompletableDeferred<Unit>) = withContext(Dispatchers.Default + NonCancellable) { loaded.await() }

    @Test
    fun leavingWhileASourceIsLoadingStopsItAndOpensNoPlayer() = runBlocking {
        val loaded = CompletableDeferred<Unit>()
        val start = PlayStart(this) { log += "stop" }
        start.start("a", play = { coreCall(loaded); true }, onStarted = { log += "player" }, onError = { log += "error" })
        yield()
        assertEquals("a", start.pending)
        start.leave()
        start.leave() // the screen being disposed afterwards adds nothing
        yield()
        assertEquals(listOf("stop"), log)
        loaded.complete(Unit)
        repeat(20) { yield() }
        assertEquals(listOf("stop"), log)
    }

    @Test
    fun openingThePlayerClosesTheScreenWithoutStopping() = runBlocking {
        val start = PlayStart(this) { log += "stop" }
        start.start("a", play = { true }, onStarted = { log += "player"; start.leave() }, onError = {})
        repeat(5) { yield() }
        assertEquals(listOf("player"), log)
    }

    @Test
    fun leavingThePlayerAlwaysStopsAndNothingStartsAfterwards() = runBlocking {
        val start = PlayStart(this) { log += "stop" }
        start.leave(always = true)
        start.start("a", play = { log += "play"; true }, onStarted = {}, onError = {})
        repeat(5) { yield() }
        assertEquals(listOf("stop"), log)
    }

    @Test
    fun aSourceThatFailsLetsAnotherBePicked() = runBlocking {
        val start = PlayStart(this) { log += "stop" }
        start.start("a", play = { error("no") }, onStarted = { log += "player" }, onError = { log += "error" })
        start.start("b", play = { log += "second"; true }, onStarted = {}, onError = {}) // one at a time
        repeat(5) { yield() }
        assertNull(start.pending)
        start.start("c", play = { true }, onStarted = { log += "player" }, onError = {})
        repeat(5) { yield() }
        assertEquals(listOf("error", "player"), log)
    }
}

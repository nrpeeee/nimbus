package dev.nimbus.media.tv.ui.screens

import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import dev.nimbus.media.tv.core.AppException
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent

sealed interface Load<out T> {
    data object Loading : Load<Nothing>
    data class Ok<T>(val value: T) : Load<T>
    data class Err(val message: String, val code: String? = null) : Load<Nothing>
}

/**
 * Last result per load key, so going back to a screen shows what it had
 * straight away (keeping scroll and focus) while it refreshes.
 */
private object LoadCache {
    private val map = object : LinkedHashMap<Any, Any?>(16, 0.75f, true) {
        override fun removeEldestEntry(eldest: MutableMap.MutableEntry<Any, Any?>?) = size > 24
    }
    @Synchronized operator fun get(key: Any?): Any? = key?.let { map[it] }
    @Synchronized operator fun set(key: Any?, value: Any?) {
        if (key != null) map[key] = value
    }
    @Synchronized fun clear() = map.clear()
}

/** Forget every screen's last result: another profile's library must not flash up for the next person. */
fun clearLoadCache() = LoadCache.clear()

class Loader<T>(val state: Load<T>, val reload: () -> Unit)

fun Throwable.userMessage(): String = (this as? AppException)?.message ?: (message ?: "Something went wrong")

/**
 * Runs [block] when [key] changes and again whenever the core reports one of
 * [refreshOn] (library or add-on changes). Keeps showing the old value while
 * refreshing, so focus doesn't jump.
 */
@Composable
fun <T> rememberLoad(
    core: Core,
    key: Any?,
    refreshOn: Set<CoreEvent> = emptySet(),
    block: suspend () -> T,
): Loader<T> {
    @Suppress("UNCHECKED_CAST")
    var state by remember(key) { mutableStateOf<Load<T>>(LoadCache[key]?.let { Load.Ok(it as T) } ?: Load.Loading) }
    var tick by remember(key) { mutableIntStateOf(0) }
    // The key decides when to reload; the lambda and event set may change between recompositions.
    val currentBlock by rememberUpdatedState(block)
    val currentRefresh by rememberUpdatedState(refreshOn)
    LaunchedEffect(key, tick) {
        state = try {
            Load.Ok(currentBlock().also { LoadCache[key] = it })
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: AppException) {
            if (state is Load.Ok) state else Load.Err(e.message, e.code)
        } catch (e: Exception) {
            if (state is Load.Ok) state else Load.Err(e.userMessage())
        }
    }
    if (refreshOn.isNotEmpty()) {
        LaunchedEffect(key) {
            core.events.collect { if (it in currentRefresh) tick++ }
        }
    }
    return Loader(state) { tick++ }
}

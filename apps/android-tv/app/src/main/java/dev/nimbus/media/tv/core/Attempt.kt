package dev.nimbus.media.tv.core

import kotlin.coroutines.cancellation.CancellationException

/**
 * `runCatching` for code that suspends. A cancelled coroutine (the screen was left, a newer search replaced this one)
 * is not a failure: it is passed on, instead of being shown to the user as an error.
 */
inline fun <T> attempt(block: () -> T): Result<T> = try {
    Result.success(block())
} catch (e: CancellationException) {
    throw e
} catch (e: Throwable) {
    Result.failure(e)
}

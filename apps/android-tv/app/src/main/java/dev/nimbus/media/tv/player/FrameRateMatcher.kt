package dev.nimbus.media.tv.player

import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import android.view.Display
import android.view.Surface
import android.view.Window
import kotlin.math.abs

/**
 * Matches the Android display refresh rate to the playing video's frame rate
 * when the user enabled `matchFrameRate`.
 *
 * - API 31+: calls `Surface.setFrameRate(fps, FRAME_RATE_COMPATIBILITY_FIXED_SOURCE, CHANGE_FRAME_RATE_ALWAYS)`.
 * - API 23–30 fallback: selects the closest matching `Display.Mode` at the current physical resolution via
 *   `window.attributes.preferredDisplayModeId`.
 *
 * Always restores the previous mode / frame-rate hint when playback stops or releases.
 */
class FrameRateMatcher {
    private val main = Handler(Looper.getMainLooper())
    private val lock = Any()
    private var savedModeId: Int? = null
    private var appliedSurface: Surface? = null
    private var appliedFps: Float = 0f
    private var pendingFps: Float = 0f
    private var generation: Long = 0L

    fun apply(fps: Float, surface: Surface?, window: Window?) {
        if (!fps.isFinite() || fps < 10f || fps > 240f) return
        val snapped = canonicalFps(fps)
        val gen: Long = synchronized(lock) {
            pendingFps = snapped
            if (abs(appliedFps - snapped) < 0.05f && (surface === appliedSurface || savedModeId != null)) {
                return
            }
            ++generation
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            if (surface != null && surface.isValid) {
                runCatching {
                    surface.setFrameRate(
                        snapped,
                        Surface.FRAME_RATE_COMPATIBILITY_FIXED_SOURCE,
                        Surface.CHANGE_FRAME_RATE_ALWAYS,
                    )
                    synchronized(lock) {
                        if (generation == gen) {
                            appliedSurface = surface
                            appliedFps = snapped
                        }
                    }
                    Log.d(TAG, "Surface.setFrameRate($snapped Hz, FIXED_SOURCE, ALWAYS)")
                }.onFailure { Log.w(TAG, "Surface.setFrameRate failed", it) }
            }
            // If `surface` is null or not yet valid (e.g. FILE_LOADED arrived before surfaceCreated),
            // `pendingFps` stays recorded so `reapplyOnSurface()` applies it once the surface attaches.
            return
        }

        if (window == null) return
        main.post {
            synchronized(lock) {
                if (generation != gen) return@post
            }
            runCatching {
                val display = windowDisplay(window) ?: return@runCatching
                val current = display.mode
                val candidates = display.supportedModes.map {
                    ModeCandidate(it.modeId, it.physicalWidth, it.physicalHeight, it.refreshRate)
                }
                val targetId = pickDisplayModeId(snapped, current.physicalWidth, current.physicalHeight, candidates)
                    ?: return@runCatching
                if (targetId == current.modeId) return@runCatching
                synchronized(lock) {
                    if (generation != gen) return@runCatching
                    if (savedModeId == null) savedModeId = window.attributes.preferredDisplayModeId
                    val lp = window.attributes
                    lp.preferredDisplayModeId = targetId
                    window.attributes = lp
                    appliedFps = snapped
                    Log.d(TAG, "Set preferredDisplayModeId=$targetId for $snapped fps (saved=$savedModeId)")
                }
            }.onFailure { Log.w(TAG, "preferredDisplayModeId switch failed", it) }
        }
    }

    /** Re-apply the last requested frame rate when a `Surface` attaches after `FILE_LOADED` / `STATE_READY`. */
    fun reapplyOnSurface(surface: Surface?, window: Window?) {
        val fps = synchronized(lock) { pendingFps }
        if (fps > 0f) apply(fps, surface, window)
    }

    fun restore(surface: Surface?, window: Window?) {
        val prevSurface: Surface?
        val hadAppliedFps: Boolean
        val modeToRestore: Int?
        synchronized(lock) {
            generation++
            prevSurface = appliedSurface ?: surface
            hadAppliedFps = appliedFps > 0f
            modeToRestore = savedModeId
            appliedSurface = null
            appliedFps = 0f
            pendingFps = 0f
            savedModeId = null
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && prevSurface != null && prevSurface.isValid && hadAppliedFps) {
            runCatching {
                prevSurface.setFrameRate(
                    0f,
                    Surface.FRAME_RATE_COMPATIBILITY_DEFAULT,
                    Surface.CHANGE_FRAME_RATE_ONLY_IF_SEAMLESS,
                )
            }
        }

        if (modeToRestore == null || window == null) return
        main.post {
            runCatching {
                val lp = window.attributes
                lp.preferredDisplayModeId = modeToRestore
                window.attributes = lp
                Log.d(TAG, "Restored preferredDisplayModeId=$modeToRestore")
            }.onFailure { Log.w(TAG, "Failed to restore preferredDisplayModeId", it) }
        }
    }

    internal fun pendingFpsForTest(): Float = synchronized(lock) { pendingFps }

    @Suppress("DEPRECATION")
    private fun windowDisplay(window: Window): Display? =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            window.context.display ?: window.windowManager.defaultDisplay
        } else {
            window.windowManager.defaultDisplay
        }

    data class ModeCandidate(val modeId: Int, val width: Int, val height: Int, val refreshRate: Float)

    companion object {
        private const val TAG = "NimbusFrameRate"
        private val STANDARD_RATES = floatArrayOf(23.976f, 24f, 25f, 50f, 59.94f, 60f)

        fun canonicalFps(fps: Float): Float {
            val nearest = STANDARD_RATES.minByOrNull { abs(fps - it) } ?: return fps
            return if (abs(fps - nearest) <= 0.08f) nearest else fps
        }

        /**
         * Pick the best display mode at the current physical resolution.
         * Prefers exact 1:1 matches, then clean integer multiples (`2x`–`5x`).
         */
        fun pickDisplayModeId(contentFps: Float, width: Int, height: Int, modes: List<ModeCandidate>): Int? {
            if (!contentFps.isFinite() || contentFps < 10f || contentFps > 240f) return null
            val target = canonicalFps(contentFps)
            var bestMult = Int.MAX_VALUE
            var bestErr = Float.MAX_VALUE
            var bestId: Int? = null
            for (m in modes) {
                if (m.width != width || m.height != height || m.refreshRate <= 0f) continue
                for (mult in 1..5) {
                    val ideal = target * mult
                    val err = abs(m.refreshRate - ideal)
                    val tol = (ideal * 0.0015f).coerceAtLeast(0.08f)
                    if (err <= tol) {
                        if (mult < bestMult || (mult == bestMult && err < bestErr)) {
                            bestMult = mult
                            bestErr = err
                            bestId = m.modeId
                        }
                        break
                    }
                }
            }
            return bestId
        }
    }
}

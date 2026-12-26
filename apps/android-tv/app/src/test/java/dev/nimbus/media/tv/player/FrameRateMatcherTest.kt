package dev.nimbus.media.tv.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class FrameRateMatcherTest {
    @Test
    fun picksExactModeThenIntegerMultipleAtMatchingResolution() {
        val modes = listOf(
            FrameRateMatcher.ModeCandidate(1, 3840, 2160, 60f),
            FrameRateMatcher.ModeCandidate(2, 3840, 2160, 59.94f),
            FrameRateMatcher.ModeCandidate(3, 3840, 2160, 50f),
            FrameRateMatcher.ModeCandidate(4, 3840, 2160, 24f),
            FrameRateMatcher.ModeCandidate(5, 3840, 2160, 23.976f),
            FrameRateMatcher.ModeCandidate(6, 1920, 1080, 23.976f),
        )
        assertEquals(5, FrameRateMatcher.pickDisplayModeId(23.976f, 3840, 2160, modes))
        assertEquals(4, FrameRateMatcher.pickDisplayModeId(24.0f, 3840, 2160, modes))
        assertEquals(3, FrameRateMatcher.pickDisplayModeId(25.0f, 3840, 2160, modes))
        assertEquals(2, FrameRateMatcher.pickDisplayModeId(59.94f, 3840, 2160, modes))
        assertEquals(1, FrameRateMatcher.pickDisplayModeId(60.0f, 3840, 2160, modes))
        assertNull(FrameRateMatcher.pickDisplayModeId(0f, 3840, 2160, modes))
        assertNull(FrameRateMatcher.pickDisplayModeId(23.976f, 1280, 720, modes))
    }

    @Test
    fun retainsPendingFpsWhenSurfaceIsNullAndClearsOnRestore() {
        val matcher = FrameRateMatcher()
        matcher.apply(23.98f, surface = null, window = null)
        assertEquals(23.976f, matcher.pendingFpsForTest(), 0.01f)
        matcher.reapplyOnSurface(surface = null, window = null)
        assertEquals(23.976f, matcher.pendingFpsForTest(), 0.01f)
        matcher.restore(surface = null, window = null)
        assertEquals(0f, matcher.pendingFpsForTest(), 0.001f)
    }

    @Test
    fun exoSubtitleLoopbackGuardRejectsNonLoopbackUrls() {
        assertTrue(ExoNativePlayer.isLoopbackProxyUrl("http://127.0.0.1:41234/s/0123456789abcdef0123456789abcdef/sub.srt"))
        assertTrue(ExoNativePlayer.isLoopbackProxyUrl("http://localhost:41234/s/0123456789abcdef0123456789abcdef/sub.vtt"))
        assertFalse(ExoNativePlayer.isLoopbackProxyUrl("https://evil.example/sub.srt"))
        assertFalse(ExoNativePlayer.isLoopbackProxyUrl("http://169.254.169.254/latest/meta-data/"))
        assertFalse(ExoNativePlayer.isLoopbackProxyUrl("file:///etc/passwd"))
    }
}

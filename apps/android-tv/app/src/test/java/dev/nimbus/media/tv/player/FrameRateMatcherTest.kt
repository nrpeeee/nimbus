package dev.nimbus.media.tv.player

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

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
}

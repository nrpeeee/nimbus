package dev.nimbus.media.tv.player

import android.media.AudioFormat
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class AudioChainMonitorTest {
    @Test
    fun mapsStereoOnlyWhenNoSurroundEncodingsPresent() {
        val caps = AudioChainMonitor.fromEncodings(emptySet(), 2)
        assertEquals(2, caps.maxChannels)
        assertFalse(caps.supportsEac3Atmos)
        assertFalse(caps.supportsTruehd)
        assertFalse(caps.supportsDtsHd)
    }

    @Test
    fun mapsAvrHdBitstreamsAndAtmosCorrectly() {
        val caps = AudioChainMonitor.fromEncodings(
            setOf(
                AudioFormat.ENCODING_AC3,
                AudioFormat.ENCODING_E_AC3,
                AudioFormat.ENCODING_E_AC3_JOC,
                AudioFormat.ENCODING_DOLBY_TRUEHD,
                AudioFormat.ENCODING_DTS,
                AudioFormat.ENCODING_DTS_HD,
            ),
            2,
        )
        assertEquals(8, caps.maxChannels)
        assertTrue(caps.supportsEac3Atmos)
        assertTrue(caps.supportsTruehd)
        assertTrue(caps.supportsDtsHd)
    }

    @Test
    fun mapsSoundbarWithEac3OnlyToSixChannels() {
        val caps = AudioChainMonitor.fromEncodings(setOf(AudioFormat.ENCODING_AC3, AudioFormat.ENCODING_E_AC3), 2)
        assertEquals(6, caps.maxChannels)
        assertFalse(caps.supportsEac3Atmos)
        assertFalse(caps.supportsTruehd)
        assertFalse(caps.supportsDtsHd)
    }
}

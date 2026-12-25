package dev.nimbus.media.tv.player

import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.int
import kotlinx.serialization.json.jsonPrimitive
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class PlaybackStatsJsonTest {
    @Test
    fun unknownFieldsAreLeftOutAndKnownOnesUseTheCoresNames() {
        val json = playbackStatsJson(
            engine = "libmpv", hwdec = "mediacodec", videoCodec = "hevc", width = 3840, height = 2160,
            fps = 23.976, droppedFrames = 4, decoderDroppedFrames = 0,
        )
        assertEquals("libmpv", json["engine"]?.jsonPrimitive?.content)
        assertEquals("mediacodec", json["hwdec"]?.jsonPrimitive?.content)
        assertEquals(3840, json["width"]?.jsonPrimitive?.int)
        assertEquals(4L, json["droppedFrames"]?.jsonPrimitive?.content?.toLong())
        assertFalse("nothing was said about the audio", json.containsKey("audioCodec"))
        assertFalse(json.containsKey("videoBitrate"))
    }

    @Test
    fun nonsenseNumbersAreNotReported() {
        val json = playbackStatsJson(engine = "Media3 ExoPlayer", width = 0, height = -1, fps = Double.NaN, droppedFrames = -5)
        assertEquals(setOf("engine"), json.keys)
        assertEquals(JsonPrimitive("Media3 ExoPlayer"), json["engine"])
    }

    @Test
    fun media3MimeTypesBecomeTheNamesTheCompatibilityCheckKnows() {
        assertEquals("h264", videoCodecFromMime("video/avc"))
        assertEquals("hevc", videoCodecFromMime("video/hevc"))
        assertEquals("av1", videoCodecFromMime("video/av01"))
        assertEquals("vp9", videoCodecFromMime("video/x-vnd.on2.vp9"))
        assertNull(videoCodecFromMime("audio/mp4a-latm"))
        assertNull(videoCodecFromMime(null))
    }

    @Test
    fun decoderNamesTellHardwareFromSoftware() {
        assertEquals("mediacodec", hwdecFromDecoderName("c2.qti.hevc.decoder"))
        assertEquals("mediacodec", hwdecFromDecoderName("OMX.amlogic.avc.decoder.awesome"))
        assertEquals("no", hwdecFromDecoderName("c2.android.hevc.decoder"))
        assertEquals("no", hwdecFromDecoderName("OMX.google.h264.decoder"))
        assertEquals("no", hwdecFromDecoderName("libgav1"))
        assertNull(hwdecFromDecoderName(null))
        assertNull(hwdecFromDecoderName("  "))
        assertTrue(hwdecFromDecoderName("c2.mtk.avc.decoder") == "mediacodec")
    }
}

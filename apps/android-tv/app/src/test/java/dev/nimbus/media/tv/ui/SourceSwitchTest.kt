package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.MediaSummary
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.QualityInfo
import dev.nimbus.media.tv.core.RankedStream
import dev.nimbus.media.tv.core.StreamDescriptor
import dev.nimbus.media.tv.core.StreamSource
import dev.nimbus.media.tv.core.StreamsView
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SourceSwitchTest {
    private fun ranked(id: String, playable: Boolean = true, kind: String = "url", name: String? = null, q: QualityInfo = QualityInfo()) =
        RankedStream(id, StreamDescriptor("p", "Provider", StreamSource(kind, url = "http://x/$id"), name = name), playable, quality = q)

    @Test
    fun onlyPlayableSourcesAreOfferedInRankedOrderWithTheCurrentOneMarked() {
        val view = StreamsView(
            listOf(
                ranked("a", name = "Best\n1080p"),
                ranked("b", playable = false),
                ranked("c", kind = "torrent", q = QualityInfo(resolution = "720p", sizeBytes = 3L shl 30, seeders = 12)),
                ranked("a"), // a repeat
            ),
        )
        val choices = sourceChoices(view, currentStreamId = "c")
        assertEquals(listOf("a", "c"), choices.map { it.id })
        assertEquals(listOf(false, true), choices.map { it.current })
        assertEquals("Best · 1080p", choices[0].title)
        assertEquals("Provider · 720p · 3.0 GB · Torrent · 12 seeders", choices[1].detail)
    }

    @Test
    fun nothingPlayableMeansNothingToSwitchTo() {
        assertTrue(sourceChoices(StreamsView(listOf(ranked("x", playable = false))), null).isEmpty())
        assertTrue(sourceChoices(StreamsView(), "x").isEmpty())
    }

    @Test
    fun theListIsCappedAndNothingIsMarkedWhenTheCurrentSourceIsNotInIt() {
        val view = StreamsView((1..50).map { ranked("s$it") })
        val choices = sourceChoices(view, currentStreamId = "gone", limit = 10)
        assertEquals(10, choices.size)
        assertFalse(choices.any { it.current })
    }

    @Test
    fun theTargetIsTheTitleAndEpisodeThatIsPlaying() {
        val info = NowPlayingInfo(
            summary = MediaSummary(id = "tt1", mediaType = "series", name = "Show"),
            videoId = "tt1:1:2", streamId = "a", streamLabel = "A", providerName = "P",
        )
        val t = info.sourceTarget()
        assertEquals(Triple("series", "tt1", "tt1:1:2"), Triple(t.mediaType, t.id, t.videoId))
    }
}

package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.ResumeHint
import dev.nimbus.media.tv.core.Video
import dev.nimbus.media.tv.ui.components.episodeToPlay
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class EpisodeToPlayTest {
    private fun video(season: Int, episode: Int) = Video("s${season}e$episode", "Episode $episode", season, episode)
    private val videos = listOf(video(0, 1), video(1, 1), video(1, 2), video(2, 1))

    @Test
    fun theSuggestedEpisodeIsOfferedEvenFromItsStart() {
        val next = ResumeHint(videoId = "s1e2", label = "Play S1:E2", positionMs = 0, durationMs = 0)
        assertEquals("s1e2", episodeToPlay(videos, next)?.id)
    }

    @Test
    fun withoutAUsableSuggestionItIsTheFirstRealEpisode() {
        assertEquals("s1e1", episodeToPlay(videos, null)?.id)
        val gone = ResumeHint(videoId = "s9e9", label = "Play S9:E9", positionMs = 0, durationMs = 0)
        assertEquals("s1e1", episodeToPlay(videos, gone)?.id)
        assertNull(episodeToPlay(emptyList(), gone))
    }
}

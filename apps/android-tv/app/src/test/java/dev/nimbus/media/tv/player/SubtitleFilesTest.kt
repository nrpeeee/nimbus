package dev.nimbus.media.tv.player

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

class SubtitleFilesTest {
    @Test
    fun plansSingleTextSubtitle() {
        val plan = planSubtitleFiles(listOf(PickedSubtitleFile("Movie.en.srt", 42_000)))
        assertEquals(SubtitlePlan.Single(0), plan)
    }

    @Test
    fun plansVobSubPairInEitherOrderAndCaseInsensitive() {
        val forward = planSubtitleFiles(
            listOf(
                PickedSubtitleFile("Movie (2024).idx", 64_000),
                PickedSubtitleFile("Movie (2024).sub", 12 * 1024 * 1024),
            ),
        )
        assertEquals(SubtitlePlan.VobSub(idx = 0, sub = 1), forward)

        val reversed = planSubtitleFiles(
            listOf(
                PickedSubtitleFile("MOVIE.SUB", VOBSUB_SUB_MAX),
                PickedSubtitleFile("movie.IDX", VOBSUB_IDX_MAX),
            ),
        )
        assertEquals(SubtitlePlan.VobSub(idx = 1, sub = 0), reversed)
    }

    @Test
    fun allowsUnknownDocumentSizesToBeCheckedWhileStreaming() {
        assertEquals(SubtitlePlan.Single(0), planSubtitleFiles(listOf(PickedSubtitleFile("film.vtt", -1))))
        assertEquals(
            SubtitlePlan.VobSub(idx = 0, sub = 1),
            planSubtitleFiles(listOf(PickedSubtitleFile("film.idx", -1), PickedSubtitleFile("film.sub", -1))),
        )
    }

    @Test
    fun rejectsEmptyLoneIdxMismatchedStemsAndTooManyFiles() {
        assertTrue(planSubtitleFiles(emptyList()) is SubtitlePlan.Error)

        val loneIdx = planSubtitleFiles(listOf(PickedSubtitleFile("movie.idx", 1024)))
        assertTrue(loneIdx is SubtitlePlan.Error && loneIdx.message.contains(".idx"))

        val mismatched = planSubtitleFiles(
            listOf(PickedSubtitleFile("a.idx", 1024), PickedSubtitleFile("b.sub", 1024)),
        )
        assertTrue(mismatched is SubtitlePlan.Error && mismatched.message.contains("same name"))

        val twoSrts = planSubtitleFiles(
            listOf(PickedSubtitleFile("a.srt", 1024), PickedSubtitleFile("b.srt", 1024)),
        )
        assertTrue(twoSrts is SubtitlePlan.Error)

        val three = planSubtitleFiles(
            listOf(
                PickedSubtitleFile("a.idx", 1024),
                PickedSubtitleFile("a.sub", 1024),
                PickedSubtitleFile("a.srt", 1024),
            ),
        )
        assertTrue(three is SubtitlePlan.Error)
    }

    @Test
    fun enforcesTextAndVobSubSizeLimits() {
        val bigText = planSubtitleFiles(listOf(PickedSubtitleFile("huge.srt", TEXT_SUBTITLE_MAX + 1)))
        assertTrue(bigText is SubtitlePlan.Error && bigText.message.contains("5 MB"))

        val bigIdx = planSubtitleFiles(
            listOf(PickedSubtitleFile("movie.idx", VOBSUB_IDX_MAX + 1), PickedSubtitleFile("movie.sub", 1024)),
        )
        assertTrue(bigIdx is SubtitlePlan.Error && bigIdx.message.contains(".idx"))

        val bigSub = planSubtitleFiles(
            listOf(PickedSubtitleFile("movie.idx", 1024), PickedSubtitleFile("movie.sub", VOBSUB_SUB_MAX + 1)),
        )
        assertTrue(bigSub is SubtitlePlan.Error && bigSub.message.contains("32 MB"))
    }

    @Test
    fun readLimitedBytesHonorsExactBoundAndRejectsOverflow() {
        val payload = ByteArray(1024) { (it % 251).toByte() }
        assertArrayEquals(payload, readLimitedBytes(ByteArrayInputStream(payload), 1024))
        assertNull(readLimitedBytes(ByteArrayInputStream(payload), 1023))
        assertArrayEquals(ByteArray(0), readLimitedBytes(ByteArrayInputStream(ByteArray(0)), 0))
    }

    @Test
    fun displaySubtitleTitleStripsImportUuidPrefix() {
        assertEquals("Movie (2024).idx", displaySubtitleTitle("a1b2c3d4-Movie (2024).idx"))
        assertEquals("Movie.en.srt", displaySubtitleTitle("Movie.en.srt"))
        assertEquals("nothex12-sub.srt", displaySubtitleTitle("nothex12-sub.srt"))
    }
}

package dev.nimbus.media.tv.core

import dev.nimbus.media.tv.ui.screens.LiveChannelList
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ChaptersTest {
    @Test
    fun parsesSanitizesAndClassifiesMpvChapters() {
        val raw = """[
            {"title": "  Previously\u0007 on Show  ", "time": 0.0},
            {"title": "OP - Theme", "time": 30.0},
            {"title": "Stop and Hope", "time": 120.0},
            {"title": "End Credits", "time": 1300.0},
            {"title": "Preview", "time": 1400.0},
            {"title": "Negative", "time": -2.0}
        ]"""
        val chapters = parseMpvChapters(raw, 1_450_000L)
        assertEquals(5, chapters.size)
        assertEquals("Previously on Show", chapters[0].title)
        assertEquals(ChapterKind.Recap, chapters[0].kind)
        assertEquals(ChapterKind.Intro, chapters[1].kind)
        assertEquals(ChapterKind.Normal, chapters[2].kind)
        assertEquals(ChapterKind.Credits, chapters[3].kind)
        assertEquals(ChapterKind.Preview, chapters[4].kind)
        assertEquals(1_450_000L, chapters[4].endMs)
    }

    @Test
    fun enforcesIntroDurationBoundsAndCap() {
        assertEquals(ChapterKind.Normal, classifyChapter("Intro", 0L, 20_000L, 1_200_000L))
        assertEquals(ChapterKind.Normal, classifyChapter("Intro", 0L, 200_000L, 1_200_000L))
        assertEquals(ChapterKind.Intro, classifyChapter("Intro", 0L, 90_000L, 1_200_000L))
        val many = (0 until MAX_CHAPTERS + 10).map { Chapter("Ch $it", it * 10_000L, 0L) }
        assertEquals(MAX_CHAPTERS, normalizeChapters(many, 5_000_000L).size)
    }

    @Test
    fun chapterJumpHelpersAndEpgProgress() {
        val chapters = listOf(
            Chapter("Recap", 0L, 30_000L, ChapterKind.Recap),
            Chapter("Intro", 30_000L, 120_000L, ChapterKind.Intro),
            Chapter("Act 1", 120_000L, 600_000L, ChapterKind.Normal),
        )
        assertEquals(ChapterKind.Intro, chapterAt(chapters, 45_000L)?.kind)
        assertEquals(30_000L, prevChapterMs(chapters, 121_000L))
        assertEquals(120_000L, nextChapterMs(chapters, 30_000L))
        assertNull(nextChapterMs(chapters, 120_000L))

        val slot = ProgramSlot("News", "2026-01-01T10:00:00Z", "2026-01-01T11:00:00Z")
        val mid = java.time.Instant.parse("2026-01-01T10:30:00Z").toEpochMilli()
        assertEquals(0.5f, epgProgress(slot, mid) ?: -1f, 0.001f)
        assertNull(epgProgress(ProgramSlot("No times"), mid))
    }

    @Test
    fun liveChannelListWrapsAround() {
        val ch1 = MediaSummary("tv:1", "tv", "One")
        val ch2 = MediaSummary("tv:2", "tv", "Two")
        val ch3 = MediaSummary("tv:3", "tv", "Three")
        LiveChannelList.update(listOf(ch1, ch2, ch3))
        assertEquals("tv:2", LiveChannelList.adjacent("tv:1", 1)?.id)
        assertEquals("tv:3", LiveChannelList.adjacent("tv:1", -1)?.id)
        assertEquals("tv:1", LiveChannelList.adjacent("tv:3", 1)?.id)
    }

    @Test
    fun coreDecodesChaptersChangedEvent() {
        val json = """{"kind":"player","event":{"type":"chaptersChanged","chapters":[{"title":"Intro","startMs":10000,"endMs":70000,"kind":"intro"}]}}"""
        val ev = Core.decodeEvent(json) as CoreEvent.ChaptersChanged
        assertEquals(1, ev.chapters.size)
        assertEquals(ChapterKind.Intro, ev.chapters[0].kind)
    }
}

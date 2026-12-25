package dev.nimbus.media.tv.core

import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonArray
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.put
import java.time.Instant

const val MAX_CHAPTERS = 128
private const val MAX_CHAPTER_TITLE_CHARS = 120

/** Strip control characters, trim/collapse whitespace, and cap length for untrusted chapter titles. */
fun sanitizeChapterTitle(raw: String?): String? {
    if (raw == null) return null
    val cleaned = raw
        .map { if (it == '\n' || it == '\r' || it == '\t') ' ' else it }
        .filter { !it.isISOControl() }
        .joinToString("")
        .trim()
        .split(Regex("""\s+"""))
        .filter { it.isNotEmpty() }
        .joinToString(" ")
        .take(MAX_CHAPTER_TITLE_CHARS)
        .trim()
    return cleaned.takeIf { it.isNotEmpty() }
}

private fun containsPhrase(words: List<String>, phrase: List<String>): Boolean {
    if (phrase.isEmpty() || words.size < phrase.size) return false
    for (i in 0..words.size - phrase.size) {
        if (words.subList(i, i + phrase.size) == phrase) return true
    }
    return false
}

/** Deterministically classify a chapter from its sanitized title and duration sanity bounds (mirrors Rust core). */
fun classifyChapter(title: String?, startMs: Long, endMs: Long, durationMs: Long): ChapterKind {
    if (title.isNullOrBlank()) return ChapterKind.Normal
    val words = title.lowercase(java.util.Locale.ROOT)
        .split(Regex("""[^a-z0-9]+"""))
        .filter { it.isNotEmpty() }
    if (words.isEmpty()) return ChapterKind.Normal
    fun has(vararg phrase: String) = containsPhrase(words, phrase.toList())
    val lenMs = (endMs - startMs).coerceAtLeast(0L)
    val hasLen = endMs > startMs

    val recapMatch = has("recap") || has("previously", "on") || has("previously") || has("last", "time")
    if (recapMatch) {
        val lenOk = !hasLen || lenMs in 10_000L..240_000L
        val posOk = durationMs <= 0L || startMs <= minOf(600_000L, durationMs / 2)
        if (lenOk && posOk) return ChapterKind.Recap
    }

    val introMatch = has("intro") ||
        has("opening", "theme") ||
        has("opening", "credits") ||
        has("opening", "title") ||
        has("opening", "titles") ||
        has("opening") ||
        has("op") ||
        has("main", "title") ||
        has("main", "titles") ||
        has("title", "sequence") ||
        has("theme", "song")
    if (introMatch) {
        val lenOk = !hasLen || lenMs in 25_000L..180_000L
        val posOk = durationMs <= 0L || startMs <= minOf(900_000L, durationMs / 2)
        if (lenOk && posOk) return ChapterKind.Intro
    }

    val previewMatch = has("preview") || has("next", "episode") || has("next", "time") || has("sneak", "peek") || has("teaser")
    if (previewMatch) {
        val lenOk = !hasLen || lenMs in 10_000L..180_000L
        val posOk = durationMs <= 0L || startMs >= durationMs / 2
        if (lenOk && posOk) return ChapterKind.Preview
    }

    val creditsMatch = has("end", "credits") ||
        has("closing", "credits") ||
        has("ending", "theme") ||
        has("credits") ||
        has("ending") ||
        has("outro") ||
        has("closing") ||
        has("ed")
    if (creditsMatch) {
        val lenOk = !hasLen || lenMs in 10_000L..600_000L
        val posOk = durationMs > 0L && startMs >= durationMs / 2 && (durationMs - startMs) <= 900_000L
        if (lenOk && posOk) return ChapterKind.Credits
    }

    return ChapterKind.Normal
}

fun normalizeChapters(raw: List<Chapter>, durationMs: Long): List<Chapter> {
    val dur = durationMs.coerceAtLeast(0L)
    val sorted = raw
        .filter { it.startMs >= 0L }
        .map { Chapter(sanitizeChapterTitle(it.title), it.startMs, it.endMs.coerceAtLeast(0L), ChapterKind.Normal) }
        .sortedBy { it.startMs }
        .take(MAX_CHAPTERS)
    return sorted.mapIndexed { i, ch ->
        val nextStart = sorted.getOrNull(i + 1)?.startMs
        val rawEnd = when {
            ch.endMs > ch.startMs -> ch.endMs
            nextStart != null -> maxOf(nextStart, ch.startMs)
            dur > ch.startMs -> dur
            else -> ch.startMs
        }
        val end = if (dur > 0L) rawEnd.coerceAtMost(maxOf(dur, ch.startMs)) else rawEnd
        Chapter(ch.title, ch.startMs, end, classifyChapter(ch.title, ch.startMs, end, dur))
    }
}

/** Parse libmpv's `chapter-list` JSON into sanitized, bounded, classified chapters. */
fun parseMpvChapters(json: String?, durationMs: Long): List<Chapter> {
    if (json.isNullOrBlank()) return emptyList()
    val items = runCatching { CoreJson.parseToJsonElement(json) as? JsonArray }.getOrNull() ?: return emptyList()
    val raw = items.mapNotNull { el ->
        val obj = el as? JsonObject ?: return@mapNotNull null
        val secs = (obj["time"] as? JsonPrimitive)?.doubleOrNull ?: return@mapNotNull null
        if (!secs.isFinite() || secs < 0.0) return@mapNotNull null
        val title = (obj["title"] as? JsonPrimitive)?.takeIf { it.isString }?.content
        Chapter(title = title, startMs = Math.round(secs * 1000.0), endMs = 0L, kind = ChapterKind.Normal)
    }
    return normalizeChapters(raw, durationMs)
}

fun chaptersToJsonArray(chapters: List<Chapter>): JsonArray = buildJsonArray {
    for (ch in chapters) {
        add(buildJsonObject {
            put("title", if (ch.title == null) JsonNull else JsonPrimitive(ch.title))
            put("startMs", ch.startMs)
            put("endMs", ch.endMs)
            put("kind", ch.kind.wire)
        })
    }
}

fun chapterAt(chapters: List<Chapter>, posMs: Long): Chapter? {
    for (i in chapters.indices) {
        val ch = chapters[i]
        val nextStart = chapters.getOrNull(i + 1)?.startMs
        val end = if (ch.endMs > ch.startMs) ch.endMs else (nextStart ?: Long.MAX_VALUE)
        if (posMs in ch.startMs until end) return ch
    }
    return null
}

fun prevChapterMs(chapters: List<Chapter>, posMs: Long): Long? {
    if (chapters.isEmpty()) return null
    val threshold = (posMs - 2_000L).coerceAtLeast(0L)
    for (i in chapters.indices.reversed()) {
        if (chapters[i].startMs < threshold) return chapters[i].startMs
    }
    return chapters[0].startMs
}

fun nextChapterMs(chapters: List<Chapter>, posMs: Long): Long? {
    for (ch in chapters) {
        if (ch.startMs > posMs + 500L) return ch.startMs
    }
    return null
}

/** Elapsed fraction (0..1) for optional ISO UTC program timestamps, or null if absent/invalid. */
fun epgProgress(slot: ProgramSlot?, nowMs: Long = System.currentTimeMillis()): Float? {
    val startStr = slot?.startUtc ?: return null
    val endStr = slot.endUtc ?: return null
    val start = runCatching { Instant.parse(startStr).toEpochMilli() }.getOrNull() ?: return null
    val end = runCatching { Instant.parse(endStr).toEpochMilli() }.getOrNull() ?: return null
    if (end <= start) return null
    return ((nowMs - start).toFloat() / (end - start).toFloat()).coerceIn(0f, 1f)
}

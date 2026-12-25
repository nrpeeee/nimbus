package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.RankedStream
import dev.nimbus.media.tv.core.StreamsView
import dev.nimbus.media.tv.core.attempt
import dev.nimbus.media.tv.ui.components.formatSize

/** Another source of what is playing, for the player's "Switch source" list. */
data class SourceChoice(
    val id: String,
    /** What the add-on calls it. */
    val title: String,
    /** The add-on's name and what is known of the quality, on one line. */
    val detail: String,
    /** This is the one playing now. */
    val current: Boolean,
)

/** The title (and episode) that is playing, as the core knows it, so its sources can be looked up again. */
fun NowPlayingInfo.sourceTarget() = PlayableRef(summary.mediaType, summary.id, videoId)

/**
 * The playable sources of [view], best-ranked first (the order the core ranked them in), with the one playing marked.
 * Sources this device can't play are left out, and so are repeats of an id.
 */
fun sourceChoices(view: StreamsView, currentStreamId: String?, limit: Int = 30): List<SourceChoice> =
    view.streams.asSequence()
        .filter { it.playable }
        .distinctBy { it.id }
        .take(limit)
        .map { it.toChoice(it.id == currentStreamId) }
        .toList()

private fun RankedStream.toChoice(current: Boolean): SourceChoice {
    val lines = (stream.name ?: stream.providerName).split('\n').map { it.trim() }.filter { it.isNotEmpty() }
    val q = quality
    val bits = listOfNotNull(
        q.resolution,
        if (q.dolbyVision) "DV" else if (q.hdr) "HDR" else null,
        formatSize(q.sizeBytes),
        if (stream.source.kind == "torrent") "Torrent" else null,
        if (q.cacheStatus == "cached") "Instant" else null,
        q.seeders?.takeIf { stream.source.kind == "torrent" }?.let { "$it seeders" },
    )
    return SourceChoice(
        id = id,
        title = lines.take(2).joinToString(" · ").ifBlank { stream.providerName },
        detail = (listOf(stream.providerName) + bits).joinToString(" · "),
        current = current,
    )
}

/** Look the sources of what is playing up again (the core answers from what it already has, when it has it). */
suspend fun loadSources(core: Core, nowPlaying: NowPlayingInfo): Result<StreamsView> = attempt { core.streams(nowPlaying.sourceTarget()) }

/**
 * Swap what is playing for [choice], carrying on from [positionMs] rather than from the saved resume point. The core
 * treats this as the user's own pick, so the automatic fail-over starts afresh from it.
 */
suspend fun switchSource(core: Core, choice: SourceChoice, positionMs: Long): Result<Unit> =
    attempt { core.play(choice.id, fromStart = false, startMs = positionMs.coerceAtLeast(0L)) }

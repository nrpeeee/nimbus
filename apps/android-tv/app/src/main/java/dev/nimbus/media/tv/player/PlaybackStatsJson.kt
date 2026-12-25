package dev.nimbus.media.tv.player

import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

/**
 * What a player reports about how a video is coping, as the core's `PlaybackStats` JSON (the same camelCase fields the
 * desktop player fills in). Kotlin pushes this to the core about once a second; the core keeps the newest one and never
 * asks the player, so no Rust thread waits on a player's own thread. A field the player doesn't know is left out.
 */
@Suppress("LongParameterList")
fun playbackStatsJson(
    engine: String,
    videoOutput: String? = null,
    hwdec: String? = null,
    videoCodec: String? = null,
    width: Int? = null,
    height: Int? = null,
    fps: Double? = null,
    displayFps: Double? = null,
    videoBitrate: Long? = null,
    audioCodec: String? = null,
    audioBitrate: Long? = null,
    audioChannels: String? = null,
    audioOutChannels: String? = null,
    gamma: String? = null,
    container: String? = null,
    droppedFrames: Long? = null,
    decoderDroppedFrames: Long? = null,
): JsonObject = buildJsonObject {
    put("engine", engine)
    videoOutput?.let { put("videoOutput", it) }
    hwdec?.let { put("hwdec", it) }
    videoCodec?.let { put("videoCodec", it) }
    width?.takeIf { it > 0 }?.let { put("width", it) }
    height?.takeIf { it > 0 }?.let { put("height", it) }
    fps?.takeIf { it > 0.0 && it.isFinite() }?.let { put("fps", it) }
    displayFps?.takeIf { it > 0.0 && it.isFinite() }?.let { put("displayFps", it) }
    videoBitrate?.takeIf { it >= 0 }?.let { put("videoBitrate", it) }
    audioCodec?.let { put("audioCodec", it) }
    audioBitrate?.takeIf { it >= 0 }?.let { put("audioBitrate", it) }
    audioChannels?.let { put("audioChannels", it) }
    audioOutChannels?.let { put("audioOutChannels", it) }
    gamma?.let { put("gamma", it) }
    container?.let { put("container", it) }
    droppedFrames?.takeIf { it >= 0 }?.let { put("droppedFrames", it) }
    decoderDroppedFrames?.takeIf { it >= 0 }?.let { put("decoderDroppedFrames", it) }
}

/** The names the core's compatibility check knows a video codec by (`h264`, `hevc`, `av1`), from a Media3 MIME type. */
fun videoCodecFromMime(mime: String?): String? {
    val m = mime?.lowercase()?.takeIf { it.startsWith("video/") } ?: return null
    return when (val sub = m.removePrefix("video/")) {
        "avc" -> "h264"
        "hevc" -> "hevc"
        "av01" -> "av1"
        "dolby-vision" -> "hevc"
        else -> sub.removePrefix("x-").removePrefix("vnd.on2.")
    }
}

/**
 * Media3's decoder name as the core's `hwdec` value: "mediacodec" for a hardware decoder, "no" for a software one,
 * null when no decoder has been opened yet. Android's own software codecs are named `OMX.google.*` and `c2.android.*`
 * (and a bundled FFmpeg decoder says so in its name).
 */
fun hwdecFromDecoderName(name: String?): String? {
    val n = name?.trim()?.lowercase()?.takeIf { it.isNotEmpty() } ?: return null
    val software = n.startsWith("omx.google.") || n.startsWith("c2.android.") || n.startsWith("c2.google.") ||
        n.contains("ffmpeg") || n.contains("libgav1") || n.contains("libdav1d") || n.contains("dav1d") || n.contains("software")
    return if (software) "no" else "mediacodec"
}

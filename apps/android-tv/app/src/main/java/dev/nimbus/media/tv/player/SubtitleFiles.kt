package dev.nimbus.media.tv.player

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.attempt
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.ByteArrayOutputStream
import java.io.InputStream

const val TEXT_SUBTITLE_MAX = 5L * 1024 * 1024
const val VOBSUB_IDX_MAX = 1L * 1024 * 1024
const val VOBSUB_SUB_MAX = 32L * 1024 * 1024

/** A file picked by the user before its bytes are read. [sizeBytes] is negative when the document provider didn't report a size. */
data class PickedSubtitleFile(val name: String, val sizeBytes: Long)

/** What to do with the files chosen in "Add subtitle file…". Pure, so it can be unit tested without Android. */
sealed interface SubtitlePlan {
    data class Single(val index: Int) : SubtitlePlan
    data class VobSub(val idx: Int, val sub: Int) : SubtitlePlan
    data class Error(val message: String) : SubtitlePlan
}

private fun stemOf(name: String): String = name.lowercase().replace(Regex("\\.[^.]*$"), "")

fun planSubtitleFiles(files: List<PickedSubtitleFile>): SubtitlePlan {
    if (files.isEmpty()) return SubtitlePlan.Error("No file was chosen.")
    if (files.size > 2) return SubtitlePlan.Error("Choose one subtitle file, or an .idx and .sub pair together.")

    val idx = files.indexOfFirst { it.name.lowercase().endsWith(".idx") }
    if (idx >= 0) {
        val idxFile = files[idx]
        val sub = files.indexOfFirst { it.name.lowercase().endsWith(".sub") && stemOf(it.name) == stemOf(idxFile.name) }
        if (sub < 0) {
            return SubtitlePlan.Error("A VobSub subtitle is two files with the same name, an .idx and a .sub. Select both at once.")
        }
        val subFile = files[sub]
        if (idxFile.sizeBytes > VOBSUB_IDX_MAX) return SubtitlePlan.Error("That .idx file is too large.")
        if (subFile.sizeBytes > VOBSUB_SUB_MAX) return SubtitlePlan.Error("That .sub file is too large (the limit is 32 MB).")
        return SubtitlePlan.VobSub(idx = idx, sub = sub)
    }

    if (files.size > 1) return SubtitlePlan.Error("Choose one subtitle file, or an .idx and .sub pair together.")
    if (files[0].sizeBytes > TEXT_SUBTITLE_MAX) return SubtitlePlan.Error("That subtitle file is too large (the limit is 5 MB).")
    return SubtitlePlan.Single(index = 0)
}

/** Read at most [maxBytes] from [stream], returning null if the stream exceeds the limit. */
fun readLimitedBytes(stream: InputStream, maxBytes: Long): ByteArray? {
    val out = ByteArrayOutputStream()
    val buf = ByteArray(16 * 1024)
    var total = 0L
    while (true) {
        val n = stream.read(buf)
        if (n < 0) break
        total += n
        if (total > maxBytes) return null
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

private val IMPORT_PREFIX = Regex("^[0-9a-f]{8}-(.+)$", RegexOption.IGNORE_CASE)

/** Strip the core's 8-hex-character import prefix so the track list shows the user's file name. */
fun displaySubtitleTitle(fileName: String): String = IMPORT_PREFIX.matchEntire(fileName)?.groupValues?.get(1) ?: fileName

private fun describeUri(context: Context, uri: Uri): PickedSubtitleFile {
    var name: String? = null
    var size = -1L
    runCatching {
        context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE), null, null, null)?.use { c ->
            if (c.moveToFirst()) {
                val nameCol = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                val sizeCol = c.getColumnIndex(OpenableColumns.SIZE)
                if (nameCol >= 0 && !c.isNull(nameCol)) name = c.getString(nameCol)
                if (sizeCol >= 0 && !c.isNull(sizeCol)) size = c.getLong(sizeCol)
            }
        }
    }
    val fallback = uri.lastPathSegment?.substringAfterLast('/')?.substringAfterLast(':') ?: "subtitles"
    return PickedSubtitleFile(name?.takeIf { it.isNotBlank() } ?: fallback, size)
}

private fun readUriBytes(context: Context, uri: Uri, maxBytes: Long): ByteArray? =
    context.contentResolver.openInputStream(uri)?.use { readLimitedBytes(it, maxBytes) }

/** Read the picked document URIs off the main thread and hand them to the core (text subtitle or VobSub .idx/.sub pair). */
suspend fun importPickedSubtitles(context: Context, core: Core, uris: List<Uri>): Result<String> = attempt {
    val picked = withContext(Dispatchers.IO) { uris.map { describeUri(context, it) } }
    when (val plan = planSubtitleFiles(picked)) {
        is SubtitlePlan.Error -> error(plan.message)
        is SubtitlePlan.Single -> {
            val file = picked[plan.index]
            val bytes = withContext(Dispatchers.IO) { readUriBytes(context, uris[plan.index], TEXT_SUBTITLE_MAX) }
                ?: error("That subtitle file couldn't be read or is over 5 MB.")
            core.addSubtitleFile(file.name, bytes)
            "Loaded ${file.name}"
        }
        is SubtitlePlan.VobSub -> {
            val idxFile = picked[plan.idx]
            val subFile = picked[plan.sub]
            val (idxBytes, subBytes) = withContext(Dispatchers.IO) {
                val idx = readUriBytes(context, uris[plan.idx], VOBSUB_IDX_MAX)
                    ?: error("That .idx file couldn't be read or is too large.")
                val sub = readUriBytes(context, uris[plan.sub], VOBSUB_SUB_MAX)
                    ?: error("That .sub file couldn't be read or is over 32 MB.")
                idx to sub
            }
            core.addVobSub(idxFile.name, idxBytes, subFile.name, subBytes)
            "Loaded ${idxFile.name.replace(Regex("\\.idx$", RegexOption.IGNORE_CASE), "")} (VobSub)"
        }
    }
}

package dev.nimbus.media.tv.core

import android.content.Context
import android.os.Build
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.atomic.AtomicInteger

/**
 * Kotlin-side crashes go into the same folder as the Rust core's reports
 * (`files/nimbus/crash-reports`), redacted the same way: no URLs beyond host
 * and harmless path, no tokens. Nothing is uploaded.
 */
object CrashReports {
    private val seq = AtomicInteger(0)
    private val url = Regex("""(?i)\b(?:https?|wss?|file|magnet)://[^\s"'<>)\]]+""")
    private val rules = listOf(
        Regex("""eyJ[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]{5,}\.[A-Za-z0-9_-]*""") to "<jwt>",
        Regex("""(?i)\b(bearer|basic)\s+[A-Za-z0-9._~+/=-]+""") to "$1 <redacted>",
        Regex("""(?i)((?:refresh_|access_|id_)?token|api[_-]?key|secret|password|authorization|cookie|code_verifier|device_code)(["']?\s*[:=]\s*["']?)[^\s"'&,}]+""") to "$1$2<redacted>",
        // A Cookie header holds several name=value pairs separated by spaces; drop the whole line.
        Regex("""(?i)(\bcookie["']?\s*[:=]\s*)[^\r\n]+""") to "$1<redacted>",
        Regex("""\b[A-Za-z0-9_-]{40,}\b""") to "<long-token>",
        // Home folders, as in the Rust core's redaction.
        Regex("""(?i)[A-Z]:(?:\\{1,2}|/)Users(?:\\{1,2}|/)[^\\/\r\n"'<>]+""") to "~",
        Regex("""(?:/home|/Users)/[^/\r\n"'<>]+""") to "~",
    )

    fun redact(text: String): String {
        var out = url.replace(text) { m ->
            val u = runCatching { java.net.URI(m.value) }.getOrNull()
            if (u?.host == null) "<url>" else "${u.scheme}://${u.host}${if (u.port > 0) ":${u.port}" else ""}/…"
        }
        for ((re, with) in rules) out = re.replace(out, with)
        return out
    }

    fun install(context: Context) {
        val dir = File(context.filesDir, "nimbus/crash-reports")
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, e ->
            runCatching {
                dir.mkdirs()
                val now = Date()
                val stamp = SimpleDateFormat("yyyyMMdd-HHmmss.SSS", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(now)
                val iso = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss'Z'", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(now)
                val suffix = seq.incrementAndGet()
                File(dir, "crash-$stamp-$suffix.txt").writeText(
                    "Nimbus TV crash report\nTime: $iso\nPlatform: Android ${Build.VERSION.SDK_INT} ${Build.SUPPORTED_ABIS.firstOrNull()}\n\n" +
                        "Uncaught exception in thread '${thread.name}'\n" + redact(e.stackTraceToString()) + "\n",
                )
            }
            previous?.uncaughtException(thread, e)
        }
    }
}
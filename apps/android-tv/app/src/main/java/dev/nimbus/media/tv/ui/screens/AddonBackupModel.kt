package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.AddonBackupEntry
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.attempt
import kotlinx.coroutines.CancellationException

// Shared extension backup and restore logic used by both the TV and phone screens.

sealed interface AddonRestoreOutcome {
    data class Invalid(val message: String) : AddonRestoreOutcome
    data class Done(val message: String, val hadFailures: Boolean) : AddonRestoreOutcome
}

/** Parse [text], install every listed extension, and re-apply any disabled flags from the backup. */
suspend fun restoreAddonsBackup(core: Core, text: String): AddonRestoreOutcome {
    val entries: List<AddonBackupEntry> = try {
        core.parseAddonsBackup(text)
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        return AddonRestoreOutcome.Invalid(e.userMessage())
    }
    var added = 0
    val failures = mutableListOf<String>()
    for (entry in entries) {
        try {
            core.install(entry.url)
            added++
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            failures += hostOf(entry.url) + ": " + e.userMessage()
        }
    }
    // Restore the enabled/disabled state where a backup asked for it.
    attempt { core.providers() }.getOrNull()?.let { installed ->
        for (entry in entries.filter { !it.enabled }) {
            val wanted = normalizeManifestUrl(entry.url)
            installed.firstOrNull { normalizeManifestUrl(it.manifestUrl) == wanted }?.let { p ->
                attempt { core.setEnabled(p.manifest.id, false) }
            }
        }
    }
    return AddonRestoreOutcome.Done(
        message = formatRestoreMessage(entries.size, added, failures),
        hadFailures = failures.isNotEmpty(),
    )
}

internal fun backupCountLabel(count: Int): String =
    if (count == 0) "No extensions are installed yet."
    else "$count extension${if (count == 1) "" else "s"}, in priority order."

internal fun formatRestoreMessage(total: Int, restored: Int, failures: List<String>): String = when {
    total == 0 -> "That backup has no extensions."
    failures.isEmpty() -> "Restored $restored extension${if (restored == 1) "" else "s"}."
    else -> "Restored $restored; ${failures.size} failed. ${failures.first()}"
}

internal fun hostOf(url: String): String = attempt {
    java.net.URI(url.replaceFirst(Regex("^stremio://", RegexOption.IGNORE_CASE), "https://")).host
}.getOrNull()?.takeIf { it.isNotBlank() } ?: "Extension"

/** Compare manifest URLs the way the core stores them: trimmed, without the scheme, lower-cased. */
// Compared without the scheme: core stores loopback `stremio://` links as http and the rest as https.
internal fun normalizeManifestUrl(url: String): String =
    url.trim().replaceFirst(Regex("^(https?|stremio)://", RegexOption.IGNORE_CASE), "").lowercase()

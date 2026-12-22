package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.AddonBackupEntry
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.TvTextArea
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

@Composable
fun AddonBackupScreen(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val list = rememberLoad(core, "addon-backup", setOf(CoreEvent.ProvidersChanged)) { core.providers() }
    var text by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<String?>(null) }
    val pasteFocus = remember { FocusRequester() }
    val restoreFocus = remember { FocusRequester() }

    val providers = (list.state as? Load.Ok)?.value.orEmpty()
    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager

    fun copyBackup() {
        scope.launch {
            try {
                clipboard?.setPrimaryClip(ClipData.newPlainText("Nimbus extensions", core.addonsBackup()))
                nav.toast("Backup copied to the clipboard")
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                nav.toast(e.userMessage(), true)
            }
        }
    }

    fun pasteBackup() {
        val value = clipboard?.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(context)?.toString()
        if (value.isNullOrBlank()) nav.toast("The clipboard is empty", true) else {
            text = value
            result = null
        }
    }

    fun restoreBackup() {
        if (busy) return
        busy = true
        result = null
        scope.launch {
            try {
                val entries: List<AddonBackupEntry> = try {
                    core.parseAddonsBackup(text)
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    nav.toast(e.userMessage(), true)
                    return@launch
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
                text = ""
                result = when {
                    entries.isEmpty() -> "That backup has no extensions."
                    failures.isEmpty() -> "Restored $added extension${if (added == 1) "" else "s"}."
                    else -> "Restored $added; ${failures.size} failed. ${failures.first()}"
                }
                list.reload()
            } finally {
                busy = false
            }
        }
    }

    if (list.state is Load.Err) {
        MessageBox("Couldn't load extensions", (list.state as Load.Err).message) { NeonButton("Try again", list.reload, primary = true) }
        return
    }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 48.dp, end = 48.dp, top = 32.dp, bottom = 48.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        item("h") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Backup & restore", style = MaterialTheme.typography.headlineMedium, color = c.text)
                Text(
                    "Move your extension list between devices. The backup contains extension URLs, which can include private tokens; treat it like a password.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = c.muted,
                )
            }
        }
        item("backup") {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Backup", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(
                    if (providers.isEmpty()) "No extensions are installed yet." else "${providers.size} extension${if (providers.size == 1) "" else "s"}, in priority order.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = c.muted,
                )
                ButtonRow {
                    NeonButton("Copy backup", ::copyBackup, enabled = providers.isNotEmpty() && !busy, primary = true)
                }
            }
        }
        item("restore") {
            Column(verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("Restore", style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(
                    "Paste a nimbus-addons backup, or one extension URL per line. Existing extensions are updated rather than duplicated.",
                    style = MaterialTheme.typography.bodyMedium,
                    color = c.muted,
                )
                TvTextArea(
                    text,
                    { text = it; result = null },
                    "Paste a backup or extension URLs here",
                    Modifier.widthIn(max = 1000.dp).height(150.dp).onPreviewKeyEvent { event ->
                        if (event.type == KeyEventType.KeyDown && event.key == Key.DirectionDown) {
                            pasteFocus.requestFocus()
                            true
                        } else false
                    },
                )
                ButtonRow {
                    NeonButton("Paste from clipboard", ::pasteBackup, Modifier.focusRequester(pasteFocus), enabled = !busy)
                    NeonButton("Restore", ::restoreBackup, Modifier.focusRequester(restoreFocus), enabled = text.isNotBlank() && !busy, primary = true)
                    if (text.isNotBlank()) NeonButton("Clear", { text = ""; result = null }, enabled = !busy)
                }
            }
        }
        result?.let { message ->
            item("result") { Text(message, color = if (message.contains("failed")) c.warn else c.ok, style = MaterialTheme.typography.bodyMedium) }
        }
        item("back") { NeonButton("Back", { nav.back() }) }
    }
}

private fun hostOf(url: String): String = attempt {
    java.net.URI(url.replaceFirst("stremio://", "https://")).host
}.getOrNull() ?: "Extension"

/** Compare manifest URLs the way the core stores them: trimmed, with stremio:// treated as https://. */
// Compared without the scheme: core stores loopback `stremio://` links as http and the rest as https.
private fun normalizeManifestUrl(url: String): String =
    url.trim().replaceFirst(Regex("^(https?|stremio)://", RegexOption.IGNORE_CASE), "").lowercase()

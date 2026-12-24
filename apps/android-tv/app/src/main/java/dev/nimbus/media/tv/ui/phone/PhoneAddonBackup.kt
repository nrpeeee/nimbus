package dev.nimbus.media.tv.ui.phone

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.screens.AddonRestoreOutcome
import dev.nimbus.media.tv.ui.screens.Load
import dev.nimbus.media.tv.ui.screens.backupCountLabel
import dev.nimbus.media.tv.ui.screens.rememberLoad
import dev.nimbus.media.tv.ui.screens.restoreAddonsBackup
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch

/** Touch UI for backing up and restoring the extension list, sharing core backup format with TV and desktop. */
@Composable
fun PhoneAddonBackup(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val list = rememberLoad(core, "addon-backup", setOf(CoreEvent.ProvidersChanged)) { core.providers() }
    var text by rememberSaveable { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var result by remember { mutableStateOf<AddonRestoreOutcome.Done?>(null) }

    val clipboard = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager

    fun copyBackup() {
        if (busy) return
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

    fun shareBackup() {
        if (busy) return
        scope.launch {
            try {
                val backup = core.addonsBackup()
                val send = Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, backup)
                runCatching { context.startActivity(Intent.createChooser(send, "Share extensions backup")) }
                    .onFailure { nav.toast("Couldn't open the share sheet", true) }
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
        if (busy || text.isBlank()) return
        busy = true
        result = null
        scope.launch {
            try {
                when (val outcome = restoreAddonsBackup(core, text)) {
                    is AddonRestoreOutcome.Invalid -> nav.toast(outcome.message, true)
                    is AddonRestoreOutcome.Done -> {
                        text = ""
                        result = outcome
                        list.reload()
                    }
                }
            } finally {
                busy = false
            }
        }
    }

    when (val s = list.state) {
        Load.Loading -> LoadingBox(Modifier.fillMaxSize())
        is Load.Err -> MessageBox("Couldn't load extensions", s.message) { PButton("Try again", list.reload, primary = true) }
        is Load.Ok -> {
            val providers = s.value
            LazyColumn(
                Modifier.fillMaxSize(),
                contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 12.dp, bottom = 24.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                item("header") {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            PButton("‹", { nav.back() }, description = "Back")
                            Text(
                                "Backup & restore",
                                style = MaterialTheme.typography.headlineMedium,
                                color = c.text,
                                modifier = Modifier.semantics { heading() },
                            )
                        }
                        Text(
                            "Move your extension list between devices. The backup contains extension URLs, which can include private tokens; treat it like a password.",
                            style = MaterialTheme.typography.bodySmall,
                            color = c.muted,
                        )
                    }
                }
                item("backup") {
                    Column(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(c.surface).padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Text("Backup", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.semantics { heading() })
                        Text(backupCountLabel(providers.size), style = MaterialTheme.typography.bodySmall, color = c.muted)
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            PButton("Copy backup", ::copyBackup, primary = true, enabled = providers.isNotEmpty() && !busy)
                            PButton("Share", ::shareBackup, enabled = providers.isNotEmpty() && !busy)
                        }
                    }
                }
                item("restore") {
                    Column(
                        Modifier.fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(c.surface).padding(16.dp),
                        verticalArrangement = Arrangement.spacedBy(10.dp),
                    ) {
                        Text("Restore", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.semantics { heading() })
                        Text(
                            "Paste a nimbus-addons backup, or one extension URL per line. Existing extensions are updated rather than duplicated.",
                            style = MaterialTheme.typography.bodySmall,
                            color = c.muted,
                        )
                        BasicTextField(
                            value = text,
                            onValueChange = {
                                text = it
                                result = null
                            },
                            textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
                            cursorBrush = SolidColor(c.accent),
                            modifier = Modifier.fillMaxWidth().heightIn(min = 136.dp).clip(RoundedCornerShape(12.dp)).background(c.surface2)
                                .padding(14.dp).semantics { contentDescription = "Backup text or extension URLs" },
                            decorationBox = { inner ->
                                if (text.isEmpty()) Text("Paste a backup or extension URLs here", color = c.muted, style = MaterialTheme.typography.bodyMedium)
                                inner()
                            },
                        )
                        FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            PButton("Paste", ::pasteBackup, enabled = !busy)
                            PButton(if (busy) "Restoring…" else "Restore backup", ::restoreBackup, primary = true, enabled = text.isNotBlank() && !busy)
                            if (text.isNotBlank()) PButton("Clear", { text = ""; result = null }, enabled = !busy)
                        }
                    }
                }
                result?.let { outcome ->
                    item("result") {
                        Text(
                            outcome.message,
                            color = if (outcome.hadFailures) c.warn else c.ok,
                            style = MaterialTheme.typography.bodyMedium,
                        )
                    }
                }
            }
        }
    }
}

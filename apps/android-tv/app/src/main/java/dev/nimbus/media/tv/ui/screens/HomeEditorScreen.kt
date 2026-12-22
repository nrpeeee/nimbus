package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.typeLabel
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

@Composable
fun HomeEditorScreen(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "home-editor", setOf(CoreEvent.ProvidersChanged, CoreEvent.HomeChanged)) { core.home() to core.settings() }
    var order by remember { mutableStateOf<List<String>>(emptyList()) }
    var hidden by remember { mutableStateOf<Set<String>>(emptySet()) }
    var showContinue by remember { mutableStateOf(true) }
    var initialized by remember { mutableStateOf(false) }
    var moved by remember { mutableStateOf(false) }

    val data = (loaded.state as? Load.Ok)?.value
    LaunchedEffect(data) {
        if (!initialized && data != null) {
            order = data.first.rows.map { it.key } // already in the saved order
            hidden = data.second.homeRowsHidden.toSet()
            showContinue = data.second.homeShowContinue
            initialized = true
        }
    }

    if (loaded.state is Load.Err) {
        MessageBox("Couldn't load Home", (loaded.state as Load.Err).message) { NeonButton("Try again", loaded.reload, primary = true) }
        return
    }
    if (data == null) {
        LoadingBox(Modifier.fillMaxSize())
        return
    }
    val (home, settings) = data
    val byKey = home.rows.associateBy { it.key }
    // Rows that appeared since the screen opened go last.
    val all = order.mapNotNull(byKey::get) + home.rows.filter { it.key !in order }
    val keys = all.map { it.key }

    if (all.isEmpty()) {
        MessageBox("No Home rows yet", "Install an extension that provides catalogs, then come back.") {
            NeonButton("Back", { nav.back() }, primary = true)
        }
        return
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp, start = 48.dp, end = 48.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        item("head") {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Customize Home", style = MaterialTheme.typography.headlineMedium, color = c.text)
                Text("Saved for this profile on this TV.", style = MaterialTheme.typography.bodyMedium, color = c.muted)
            }
        }
        item("continue") {
            Row(Modifier.widthIn(max = 1200.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text("Continue watching", style = MaterialTheme.typography.titleMedium, color = c.text)
                    Text("Show titles you have not finished.", style = MaterialTheme.typography.bodySmall, color = c.muted)
                }
                NeonButton(if (showContinue) "Shown" else "Hidden", { showContinue = !showContinue }, selected = showContinue)
            }
        }
        itemsIndexed(all, key = { _, row -> row.key }) { index, row ->
            val key = row.key
            val isHidden = key in hidden
            Row(
                Modifier.fillMaxWidth().widthIn(max = 1200.dp)
                    .clip(RoundedCornerShape(12.dp)).background(c.surface).padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Text(
                        row.title,
                        style = MaterialTheme.typography.titleMedium,
                        color = if (isHidden) c.muted else c.text,
                    )
                    Text(
                        "${row.providerName} · ${typeLabel(row.mediaType)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = c.muted,
                    )
                }
                ButtonRow {
                    NeonButton("Up", { order = moveHomeRow(keys, key, -1); moved = true }, enabled = index > 0)
                    NeonButton("Down", { order = moveHomeRow(keys, key, 1); moved = true }, enabled = index < all.lastIndex)
                    NeonButton(if (isHidden) "Show" else "Hide", {
                        hidden = if (isHidden) hidden - key else hidden + key
                    })
                }
            }
        }
        item("actions") {
            ButtonRow(Modifier.padding(top = 10.dp)) {
                NeonButton("Save", {
                    scope.launch {
                        attempt {
                            core.saveSettings(
                                settings.copy(
                                    homeRowOrder = if (moved) keys else settings.homeRowOrder,
                                    homeRowsHidden = hidden.toList(),
                                    homeShowContinue = showContinue,
                                ),
                            )
                        }.onSuccess {
                            nav.toast("Home layout saved")
                            nav.back()
                        }.onFailure { nav.toast(it.userMessage(), true) }
                    }
                }, primary = true)
                // Saved at once: only the core knows the rows' usual order.
                NeonButton("Reset to default", {
                    scope.launch {
                        attempt {
                            core.saveSettings(settings.copy(homeRowOrder = emptyList(), homeRowsHidden = emptyList(), homeShowContinue = true))
                        }.onSuccess {
                            nav.toast("Home layout reset")
                            nav.back()
                        }.onFailure { nav.toast(it.userMessage(), true) }
                    }
                })
                NeonButton("Cancel", { nav.back() })
            }
        }
    }
}
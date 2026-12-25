package dev.nimbus.media.tv.ui.screens

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.StreamsView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.SourceChoice
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.loadSources
import dev.nimbus.media.tv.ui.sourceChoices
import dev.nimbus.media.tv.ui.sourceTarget
import dev.nimbus.media.tv.ui.switchSource
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * The player's "Switch source" list: the other ranked sources of what is playing, from the core's cached lookup.
 * Picking one carries on from [positionMs] in it. Meant to sit inside a column the caller sizes and scrolls.
 */
@Composable
fun SourceSwitchPanel(
    core: Core,
    nowPlaying: NowPlayingInfo?,
    positionMs: Long,
    appScope: CoroutineScope,
    onSwitched: () -> Unit,
    onBack: () -> Unit,
    backLabel: String,
) {
    val c = Neon.c
    val nav = LocalNav.current
    val target = nowPlaying?.sourceTarget()
    var loaded by remember(target) { mutableStateOf<Result<StreamsView>?>(null) }
    var switchingTo by remember { mutableStateOf<String?>(null) }
    val backFocus = remember { FocusRequester() }
    val firstChoice = remember { FocusRequester() }
    LaunchedEffect(target) {
        loaded = null
        if (nowPlaying != null) loaded = loadSources(core, nowPlaying)
    }
    LaunchedEffect(Unit) { runCatching { backFocus.requestFocus() } }

    fun pick(choice: SourceChoice) {
        if (switchingTo != null || choice.current) return
        switchingTo = choice.id
        // Not tied to this panel: the call finishes even if the panel closes, and then the screen follows what plays.
        appScope.launch {
            switchSource(core, choice, positionMs)
                .onSuccess {
                    nav.toast("Switched source")
                    onSwitched()
                }
                .onFailure { nav.toast(it.userMessage(), true) }
            switchingTo = null
        }
    }

    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        NeonButton(backLabel, onBack, Modifier.focusRequester(backFocus))
        Text("Switch source", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.padding(top = 8.dp))
        Text("Carries on from ${formatTime(positionMs)}.", style = MaterialTheme.typography.bodySmall, color = c.muted)
        val result = loaded
        when {
            target == null -> Text("Nothing is playing.", style = MaterialTheme.typography.bodyMedium, color = c.text2)
            result == null -> Spinner(32.dp)
            result.isFailure -> Text(
                result.exceptionOrNull()?.userMessage() ?: "Couldn't get the sources.",
                style = MaterialTheme.typography.bodyMedium, color = c.danger,
            )
            else -> {
                val choices = sourceChoices(result.getOrThrow(), nowPlaying?.streamId)
                LaunchedEffect(choices.size) {
                    if (choices.any { !it.current }) runCatching { firstChoice.requestFocus() }
                }
                if (choices.isEmpty()) Text("There is no other source to switch to.", style = MaterialTheme.typography.bodyMedium, color = c.text2)
                var focusAssigned = false
                choices.forEach { choice ->
                    val modifier = if (!choice.current && !focusAssigned) {
                        focusAssigned = true
                        Modifier.focusRequester(firstChoice)
                    } else {
                        Modifier
                    }
                    Text(choice.detail, style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1, modifier = Modifier.padding(top = 6.dp))
                    NeonButton(
                        when {
                            choice.current -> "${choice.title}  (playing)"
                            switchingTo == choice.id -> "Switching…"
                            else -> choice.title
                        },
                        { pick(choice) }, modifier, selected = choice.current, enabled = switchingTo == null,
                    )
                }
            }
        }
    }
}

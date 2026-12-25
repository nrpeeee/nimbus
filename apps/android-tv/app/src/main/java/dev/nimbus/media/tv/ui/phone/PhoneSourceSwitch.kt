package dev.nimbus.media.tv.ui.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.StreamsView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.SourceChoice
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.loadSources
import dev.nimbus.media.tv.ui.sourceChoices
import dev.nimbus.media.tv.ui.sourceTarget
import dev.nimbus.media.tv.ui.switchSource
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.launch

/**
 * The phone player's "Switch source" sheet: the other ranked sources of what is playing, from the core's cached lookup.
 * Picking one carries on from [positionMs] in it. Tapping outside the sheet closes it.
 */
@Composable
fun PhoneSourcePanel(
    core: Core,
    nowPlaying: NowPlayingInfo?,
    positionMs: Long,
    appScope: CoroutineScope,
    onSwitched: () -> Unit,
    onClose: () -> Unit,
) {
    val c = Neon.c
    val nav = LocalNav.current
    val target = nowPlaying?.sourceTarget()
    var loaded by remember(target) { mutableStateOf<Result<StreamsView>?>(null) }
    var switchingTo by remember { mutableStateOf<String?>(null) }
    LaunchedEffect(target) {
        loaded = null
        if (nowPlaying != null) loaded = loadSources(core, nowPlaying)
    }

    fun pick(choice: SourceChoice) {
        if (switchingTo != null || choice.current) return
        switchingTo = choice.id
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

    Box(Modifier.fillMaxSize()) {
        Box(Modifier.fillMaxSize().background(Color.Black.copy(alpha = .4f)).clickable(onClick = onClose))
        Column(
            Modifier.align(Alignment.CenterEnd).fillMaxHeight().width(340.dp).background(c.surface.copy(alpha = .97f))
                .verticalScroll(rememberScrollState()).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Text("Switch source", style = MaterialTheme.typography.titleMedium, color = c.accent)
            Text("Carries on from ${formatTime(positionMs)}.", style = MaterialTheme.typography.bodySmall, color = c.muted)
            val result = loaded
            when {
                target == null -> Text("Nothing is playing.", color = c.text2, style = MaterialTheme.typography.bodyMedium)
                result == null -> Spinner(32.dp)
                result.isFailure -> Text(
                    result.exceptionOrNull()?.userMessage() ?: "Couldn't get the sources.",
                    color = c.danger, style = MaterialTheme.typography.bodyMedium,
                )
                else -> {
                    val choices = sourceChoices(result.getOrThrow(), nowPlaying?.streamId)
                    if (choices.isEmpty()) Text("There is no other source to switch to.", color = c.text2, style = MaterialTheme.typography.bodyMedium)
                    choices.forEach { choice ->
                        Text(choice.detail, color = c.muted, style = MaterialTheme.typography.bodySmall, maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.padding(top = 6.dp))
                        PButton(
                            when {
                                choice.current -> "${choice.title}  ✓"
                                switchingTo == choice.id -> "Switching…"
                                else -> choice.title
                            },
                            { pick(choice) },
                            Modifier.fillMaxWidth(),
                            primary = choice.current,
                            enabled = switchingTo == null,
                        )
                    }
                }
            }
            PButton("Close", onClose, Modifier.fillMaxWidth().padding(top = 8.dp))
        }
    }
}

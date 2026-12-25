package dev.nimbus.media.tv.ui.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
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
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.ConnectTarget
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.HandoffRequest
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.RemotePlaybackStatus
import dev.nimbus.media.tv.core.Track
import dev.nimbus.media.tv.core.attempt
import dev.nimbus.media.tv.ui.components.formatTime
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put

@Composable
fun WatchOnTvDialog(
    core: Core,
    np: NowPlayingInfo,
    positionMs: Long,
    tracks: List<Track>,
    subDelayMs: Long,
    onDismiss: () -> Unit,
    onHandedOff: (RemotePlaybackStatus) -> Unit,
    onError: (String) -> Unit,
) {
    val c = Neon.c
    val scope = rememberCoroutineScope()
    var devices by remember { mutableStateOf<List<ConnectTarget>>(emptyList()) }
    var loading by remember { mutableStateOf(true) }
    var busyId by remember { mutableStateOf<String?>(null) }
    var pairingId by remember { mutableStateOf<String?>(null) }
    var pairCode by remember { mutableStateOf("") }

    fun reload() {
        scope.launch {
            loading = true
            attempt { core.connectDevices() }.onSuccess { devices = it }
            loading = false
        }
    }

    LaunchedEffect(Unit) {
        attempt { core.connectSetEnabled(true) }
        reload()
        core.events.collect {
            if (it is CoreEvent.ConnectChanged) reload()
        }
    }

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(c.surface).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Text("Watch on TV", style = MaterialTheme.typography.titleLarge, color = c.text)
            Text("Zero-URL handoff: your TV resolves the stream locally through its own extensions.", style = MaterialTheme.typography.bodySmall, color = c.muted)
            if (loading && devices.isEmpty()) {
                Text("Searching for Nimbus TVs…", color = c.muted, style = MaterialTheme.typography.bodyMedium)
            } else if (devices.isEmpty()) {
                Text("No Nimbus TVs found yet. Turn on Nimbus Connect in Settings on your TV.", color = c.muted, style = MaterialTheme.typography.bodyMedium)
            }
            devices.forEach { d ->
                val meta = listOfNotNull(
                    d.platform,
                    if (d.lanReachable) "LAN" else null,
                    if (d.syncOnline) "Sync" else null,
                    if (d.paired) "Paired" else "Pair required",
                ).joinToString(" · ")
                Column(
                    Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface2).padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        Column(Modifier.weight(1f)) {
                            Text(d.deviceName, color = c.text, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            Text(meta, color = c.muted, style = MaterialTheme.typography.bodySmall)
                        }
                        PButton(
                            label = if (busyId == d.deviceId) "…" else if (!d.paired && d.lanReachable && !d.syncOnline) "Pair" else "Send",
                            primary = d.paired || d.syncOnline,
                            enabled = busyId == null,
                            onClick = {
                                if (!d.paired && d.lanReachable && !d.syncOnline) {
                                    pairingId = d.deviceId
                                    pairCode = ""
                                } else {
                                    busyId = d.deviceId
                                    scope.launch {
                                        val profileId = attempt { core.profiles().activeId }.getOrDefault("default")
                                        val req = HandoffRequest(
                                            profileId = profileId,
                                            target = PlayableRef(np.summary.mediaType, np.summary.id, np.videoId),
                                            providerHint = null,
                                            bingeGroup = np.bingeGroup,
                                            positionMs = positionMs.coerceAtLeast(0L),
                                            audioLang = tracks.firstOrNull { it.kind == "audio" && it.selected }?.lang,
                                            subtitleLang = tracks.firstOrNull { it.kind == "subtitle" && it.selected }?.lang,
                                            subDelayMs = subDelayMs,
                                        )
                                        attempt { core.connectHandoff(d.deviceId, req) }
                                            .onSuccess { status ->
                                                attempt { core.raw("player_pause") }
                                                onHandedOff(status)
                                            }
                                            .onFailure { onError(it.userMessage()) }
                                        busyId = null
                                    }
                                }
                            },
                        )
                    }
                    if (pairingId == d.deviceId) {
                        Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                            BasicTextField(
                                value = pairCode,
                                onValueChange = { pairCode = it.filter(Char::isDigit).take(6) },
                                singleLine = true,
                                cursorBrush = SolidColor(c.accent),
                                textStyle = MaterialTheme.typography.titleMedium.copy(color = c.text),
                                modifier = Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).background(c.surface).padding(horizontal = 12.dp, vertical = 10.dp),
                                decorationBox = { inner ->
                                    if (pairCode.isEmpty()) Text("6-digit code", color = c.muted)
                                    inner()
                                },
                            )
                            PButton("Confirm", {
                                busyId = d.deviceId
                                scope.launch {
                                    attempt { core.connectPairConfirm(d.deviceId, pairCode) }
                                        .onSuccess {
                                            pairingId = null
                                            pairCode = ""
                                            reload()
                                        }
                                        .onFailure { onError(it.userMessage()) }
                                    busyId = null
                                }
                            }, primary = true, enabled = pairCode.length == 6 && busyId == null)
                        }
                    }
                }
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.End) {
                PButton("Close", onDismiss)
            }
        }
    }
}

@Composable
fun CompanionRemoteSheet(
    core: Core,
    initialStatus: RemotePlaybackStatus,
    onDismiss: () -> Unit,
    onError: (String) -> Unit,
) {
    val c = Neon.c
    val scope = rememberCoroutineScope()
    var status by remember { mutableStateOf(initialStatus) }
    var searchText by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }

    LaunchedEffect(initialStatus.deviceId) {
        core.events.collect {
            if (it is CoreEvent.RemoteStatus && it.status.deviceId == status.deviceId) {
                status = it.status
            }
        }
    }

    fun send(action: kotlinx.serialization.json.JsonObject) {
        if (busy) return
        busy = true
        scope.launch {
            attempt { core.connectSendAction(status.deviceId, action) }
                .onSuccess { status = it }
                .onFailure { onError(it.userMessage()) }
            busy = false
        }
    }

    val playing = status.state == "playing" || status.state == "buffering"

    Dialog(onDismissRequest = onDismiss) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(18.dp)).background(c.surface).padding(20.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            Column {
                Text(status.deviceName, style = MaterialTheme.typography.titleLarge, color = c.text)
                Text(
                    listOfNotNull(
                        status.title,
                        status.state.replaceFirstChar { it.uppercase() },
                        if (status.durationMs > 0) "${formatTime(status.positionMs)} / ${formatTime(status.durationMs)}" else null,
                    ).joinToString(" · "),
                    style = MaterialTheme.typography.bodySmall,
                    color = c.muted,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp, Alignment.CenterHorizontally)) {
                PButton("⏪ 10s", {
                    send(buildJsonObject {
                        put("kind", "seek")
                        put("positionMs", (status.positionMs - 10_000L).coerceAtLeast(0L))
                    })
                }, enabled = !busy)
                PButton(if (playing) "Pause" else "Play", {
                    send(buildJsonObject { put("kind", if (playing) "pause" else "resume") })
                }, primary = true, enabled = !busy)
                PButton("10s ⏩", {
                    send(buildJsonObject {
                        put("kind", "seek")
                        put("positionMs", (status.positionMs + 10_000L).coerceAtLeast(0L))
                    })
                }, enabled = !busy)
                PButton("Stop", {
                    send(buildJsonObject { put("kind", "stop") })
                }, enabled = !busy)
            }
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                BasicTextField(
                    value = searchText,
                    onValueChange = { searchText = it.take(200) },
                    singleLine = true,
                    cursorBrush = SolidColor(c.accent),
                    textStyle = MaterialTheme.typography.bodyMedium.copy(color = c.text),
                    modifier = Modifier.weight(1f).clip(RoundedCornerShape(8.dp)).background(c.surface2).padding(horizontal = 12.dp, vertical = 10.dp),
                    decorationBox = { inner ->
                        if (searchText.isEmpty()) Text("Send search to TV…", color = c.muted)
                        inner()
                    },
                )
                PButton("Send", {
                    val q = searchText.trim()
                    if (q.isNotEmpty()) {
                        send(buildJsonObject {
                            put("kind", "sendSearchQuery")
                            put("query", q)
                        })
                        searchText = ""
                    }
                }, primary = true, enabled = !busy && searchText.isNotBlank())
            }
            Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween) {
                PButton("Subs off", {
                    send(buildJsonObject {
                        put("kind", "selectTrack")
                        put("trackKind", "subtitle")
                        put("trackId", null as Long?)
                    })
                }, enabled = !busy)
                PButton("Close", onDismiss)
            }
        }
    }
}

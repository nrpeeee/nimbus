package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.JellyfinCredentials
import dev.nimbus.media.tv.core.ProviderHealth
import dev.nimbus.media.tv.core.ProviderInfo
import dev.nimbus.media.tv.core.ProviderPreview
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.components.Art
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.Pill
import dev.nimbus.media.tv.ui.components.SectionTitle
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

private sealed interface AddState {
    data object Idle : AddState
    data object Busy : AddState
    data class NeedsApproval(val host: String, val message: String) : AddState
    /** Asked before a Jellyfin sign-in goes over the internet unencrypted. */
    data class NotEncrypted(val message: String) : AddState
    data class Preview(val p: ProviderPreview) : AddState
    data class Failed(val message: String) : AddState
}

/** Where the Jellyfin form is in the list, after the title, the address field, its result and the backup buttons. */
private const val JELLYFIN_ITEM = 4

@Composable
fun AddonsScreen(core: Core) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val keyboard = LocalSoftwareKeyboardController.current
    val list = rememberLoad(core, "providers", setOf(CoreEvent.ProvidersChanged)) { core.providers() }
    var url by rememberSaveable { mutableStateOf("") }
    var add by remember { mutableStateOf<AddState>(AddState.Idle) }
    var showJellyfin by rememberSaveable { mutableStateOf(false) }
    var jfUrl by rememberSaveable { mutableStateOf("") }
    var jfUseSignIn by rememberSaveable { mutableStateOf(false) }
    var jfApiKey by remember { mutableStateOf("") }
    var jfUser by rememberSaveable { mutableStateOf("") }
    var jfPassword by remember { mutableStateOf("") }
    var jfState by remember { mutableStateOf<AddState>(AddState.Idle) }
    // The address the user agreed to use without encryption. Another address is asked about again.
    var jfUnencryptedOk by remember { mutableStateOf<String?>(null) }
    var jfPendingConnect by remember { mutableStateOf(false) }
    val previewFocus = remember { FocusRequester() }
    val scroll = rememberLazyListState()
    val jfUrlFocus = remember { FocusRequester() }
    var reconnects by remember { mutableIntStateOf(0) }
    LaunchedEffect(reconnects) {
        if (reconnects == 0) return@LaunchedEffect
        scroll.scrollToItem(JELLYFIN_ITEM) // the form is only there to focus once it is on screen
        runCatching { jfUrlFocus.requestFocus() }
    }
    fun jfCreds() = JellyfinCredentials(
        serverUrl = jfUrl.trim(),
        apiKey = if (!jfUseSignIn) jfApiKey.trim() else null,
        username = if (jfUseSignIn) jfUser.trim() else null,
        password = if (jfUseSignIn) jfPassword else null,
        allowUnencrypted = jfUnencryptedOk == jfUrl.trim(),
    )
    fun runJellyfin(connect: Boolean) {
        if (jfUrl.isBlank()) return
        keyboard?.hide()
        jfPendingConnect = connect
        jfState = AddState.Busy
        scope.launch {
            try {
                if (connect) {
                    val info = core.addJellyfin(jfCreds())
                    jfApiKey = ""
                    jfPassword = ""
                    jfUser = ""
                    jfUrl = ""
                    jfState = AddState.Idle
                    showJellyfin = false
                    nav.toast("Connected ${info.manifest.name}")
                    list.reload()
                } else {
                    jfState = AddState.Preview(core.testJellyfin(jfCreds()))
                }
            } catch (e: dev.nimbus.media.tv.core.AppException) {
                jfState = when {
                    e.code == "localNeedsApproval" && e.host != null -> AddState.NeedsApproval(e.host, e.message)
                    e.code == "notEncrypted" -> AddState.NotEncrypted(e.message)
                    else -> AddState.Failed(e.message)
                }
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                jfState = AddState.Failed(e.userMessage())
            }
        }
    }
    fun preview() {
        val u = url.trim()
        if (u.isEmpty()) return
        keyboard?.hide()
        add = AddState.Busy
        scope.launch {
            add = try {
                AddState.Preview(core.preview(u))
            } catch (e: dev.nimbus.media.tv.core.AppException) {
                if (e.code == "localNeedsApproval" && e.host != null) AddState.NeedsApproval(e.host, e.message) else AddState.Failed(e.message)
            } catch (e: kotlinx.coroutines.CancellationException) {
                throw e
            } catch (e: Exception) {
                AddState.Failed(e.userMessage())
            }
        }
    }

    fun act(block: suspend () -> Unit) {
        scope.launch {
            attempt { block() }.onFailure { nav.toast(it.userMessage(), true) }
            list.reload()
        }
    }

    LazyColumn(
        Modifier.fillMaxSize(),
        state = scroll,
        contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp, start = 48.dp, end = 48.dp),
        verticalArrangement = Arrangement.spacedBy(18.dp),
    ) {
        item("h") {
            Column {
                Text("Extensions", style = MaterialTheme.typography.headlineMedium, color = c.text)
                Text(
                    "Paste a Stremio add-on or Nimbus provider manifest URL. Tip: the Google TV app on your phone can paste into this box.",
                    style = MaterialTheme.typography.bodyMedium, color = c.muted,
                )
            }
        }
        item("add") {
            ButtonRow {
                TvTextField(
                    url, { url = it; if (add !is AddState.Busy) add = AddState.Idle }, "https://…/manifest.json",
                    Modifier.widthIn(max = 620.dp).weight(1f, fill = false).onPreviewKeyEvent { event ->
                        if (event.type == KeyEventType.KeyDown &&
                            (event.key == Key.DirectionRight || event.key == Key.DirectionDown)
                        ) {
                            if (url.isNotBlank()) keyboard?.hide()
                            previewFocus.requestFocus()
                            true
                        } else false
                    },
                    keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go,
                    onSubmit = { keyboard?.hide(); previewFocus.requestFocus(); preview() },
                )
                NeonButton("Preview", ::preview, Modifier.focusRequester(previewFocus), icon = Icons.Filled.Add, primary = true, enabled = url.isNotBlank() && add !is AddState.Busy)
            }
        }
        item("state") {
            when (val a = add) {
                AddState.Idle -> {}
                AddState.Busy -> Spinner(32.dp)
                is AddState.Failed -> Text(a.message, color = c.danger)
                is AddState.NotEncrypted -> {} // only the Jellyfin form asks this
                is AddState.NeedsApproval -> Panel {
                    Text("Allow a local address?", style = MaterialTheme.typography.titleMedium, color = c.text)
                    Text(
                        "${a.host} is on your own network or this device. Nimbus only connects to local addresses you approve. " +
                            "Allow it only if you run this extension yourself.",
                        color = c.text2,
                    )
                    ButtonRow {
                        NeonButton("Allow ${a.host}", {
                            scope.launch {
                                attempt { core.approveHost(a.host) }.onSuccess { preview() }.onFailure { add = AddState.Failed(it.userMessage()) }
                            }
                        }, primary = true)
                        NeonButton("Cancel", { add = AddState.Idle })
                    }
                }
                is AddState.Preview -> Panel {
                    val m = a.p.manifest
                    Row(horizontalArrangement = Arrangement.spacedBy(14.dp), verticalAlignment = Alignment.CenterVertically) {
                        Art(m.logo, m.name.take(1), Modifier.size(56.dp).clip(RoundedCornerShape(12.dp)))
                        Column {
                            Text(m.name, style = MaterialTheme.typography.titleLarge, color = c.text)
                            Text("v${m.version} · ${protocolLabel(m.protocol)} · ${m.catalogs.size} catalogs", color = c.muted)
                        }
                    }
                    m.description?.let { Text(it, color = c.text2, maxLines = 3, overflow = TextOverflow.Ellipsis) }
                    val resources = m.resources.map { it.resource }.distinct()
                    if (resources.isNotEmpty()) {
                        Text("Provides: " + resources.joinToString(" · ") { resourceLabel(it) }, color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    if (resources.contains("stream") && m.catalogs.isEmpty()) {
                        Text("Sources only. It won't add rows to Home or Discover.", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                        TrustPill(a.p.trust)
                        Text(trustHelp(a.p.trust), color = c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                    if (m.expiringUrls) Text("Uses expiring or signed links.", color = c.muted, style = MaterialTheme.typography.bodySmall)
                    ButtonRow {
                        if (a.p.alreadyInstalled) {
                            Pill("Already installed", c.ok)
                        } else {
                            NeonButton("Install", {
                                add = AddState.Busy
                                scope.launch {
                                    attempt { core.install(a.p.manifestUrl) }
                                        .onSuccess { url = ""; add = AddState.Idle; nav.toast("Installed ${m.name}"); list.reload() }
                                        .onFailure { add = AddState.Failed(it.userMessage()) }
                                }
                            }, primary = true)
                        }
                        NeonButton("Close", { add = AddState.Idle })
                    }
                }
            }
        }
        item("backup") {
            ButtonRow {
                NeonButton(
                    if (showJellyfin) "Hide Jellyfin setup" else "Connect Jellyfin Server",
                    { showJellyfin = !showJellyfin; if (!showJellyfin) jfState = AddState.Idle },
                    primary = !showJellyfin,
                )
                NeonButton("Backup & restore", { nav.open(Screen.AddonBackup) })
            }
        }
        if (showJellyfin) {
            item("jellyfin") {
                Panel {
                    Text("Connect Jellyfin Server", style = MaterialTheme.typography.titleMedium, color = c.text)
                    Text(
                        "Direct-play streams from your personal server. Your API token is encrypted in the Android Keystore, never stored in the database.",
                        style = MaterialTheme.typography.bodySmall, color = c.muted,
                    )
                    ButtonRow {
                        NeonButton("API key", { jfUseSignIn = false; jfState = AddState.Idle }, primary = !jfUseSignIn)
                        NeonButton("Sign in", { jfUseSignIn = true; jfState = AddState.Idle }, primary = jfUseSignIn)
                    }
                    TvTextField(
                        jfUrl, { jfUrl = it; if (jfState !is AddState.Busy) jfState = AddState.Idle },
                        "http://192.168.1.50:8096",
                        Modifier.widthIn(max = 620.dp).fillMaxWidth().focusRequester(jfUrlFocus),
                        keyboardType = KeyboardType.Uri, imeAction = ImeAction.Next,
                    )
                    if (!jfUseSignIn) {
                        TvTextField(
                            jfApiKey, { jfApiKey = it; if (jfState !is AddState.Busy) jfState = AddState.Idle },
                            "Jellyfin API key",
                            Modifier.widthIn(max = 620.dp).fillMaxWidth(),
                            keyboardType = KeyboardType.Password, imeAction = ImeAction.Done,
                            onSubmit = { runJellyfin(false) },
                        )
                    } else {
                        TvTextField(
                            jfUser, { jfUser = it; if (jfState !is AddState.Busy) jfState = AddState.Idle },
                            "Username",
                            Modifier.widthIn(max = 620.dp).fillMaxWidth(),
                            imeAction = ImeAction.Next,
                        )
                        TvTextField(
                            jfPassword, { jfPassword = it; if (jfState !is AddState.Busy) jfState = AddState.Idle },
                            "Password",
                            Modifier.widthIn(max = 620.dp).fillMaxWidth(),
                            keyboardType = KeyboardType.Password, imeAction = ImeAction.Done,
                            onSubmit = { runJellyfin(false) },
                        )
                    }
                    val jfReady = jfUrl.isNotBlank() && if (!jfUseSignIn) jfApiKey.isNotBlank() else jfUser.isNotBlank()
                    ButtonRow {
                        NeonButton("Test connection", { runJellyfin(false) }, enabled = jfReady && jfState !is AddState.Busy)
                        NeonButton("Connect server", { runJellyfin(true) }, icon = Icons.Filled.Add, primary = true, enabled = jfReady && jfState !is AddState.Busy)
                    }
                    when (val js = jfState) {
                        AddState.Idle -> {}
                        AddState.Busy -> Spinner(28.dp)
                        is AddState.Failed -> Text(js.message, color = c.danger)
                        is AddState.NeedsApproval -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Allow local server ${js.host}?", style = MaterialTheme.typography.titleSmall, color = c.text)
                            Text(
                                "Nimbus blocks private and LAN addresses until you approve them on this TV.",
                                style = MaterialTheme.typography.bodySmall, color = c.text2,
                            )
                            ButtonRow {
                                NeonButton("Allow ${js.host}", {
                                    scope.launch {
                                        attempt { core.approveHost(js.host) }
                                            .onSuccess { runJellyfin(jfPendingConnect) }
                                            .onFailure { jfState = AddState.Failed(it.userMessage()) }
                                    }
                                }, primary = true)
                                NeonButton("Cancel", { jfState = AddState.Idle })
                            }
                        }
                        is AddState.NotEncrypted -> Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text("Send your sign-in unencrypted?", style = MaterialTheme.typography.titleSmall, color = c.text)
                            Text("${js.message} Nothing has been sent yet.", style = MaterialTheme.typography.bodySmall, color = c.text2)
                            ButtonRow {
                                NeonButton("Don't send", { jfState = AddState.Idle }, primary = true)
                                NeonButton("Send anyway", { jfUnencryptedOk = jfUrl.trim(); runJellyfin(jfPendingConnect) })
                            }
                        }
                        is AddState.Preview -> {
                            val m = js.p.manifest
                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                Text("Connected to ${m.name} (v${m.version}) · ${m.catalogs.size} libraries", color = c.ok)
                                ButtonRow {
                                    NeonButton(if (js.p.alreadyInstalled) "Update server" else "Save & connect", { runJellyfin(true) }, primary = true)
                                    NeonButton("Close", { jfState = AddState.Idle })
                                }
                            }
                        }
                    }
                }
            }
        }
        item("installed") { SectionTitle("Installed", Modifier.padding(top = 12.dp)) }
        when (val s = list.state) {
            Load.Loading -> item("l") { LoadingBox() }
            is Load.Err -> item("e") {
                Column(verticalArrangement = Arrangement.spacedBy(12.dp), horizontalAlignment = Alignment.Start) {
                    Text("Couldn't load your extensions: ${s.message}", color = c.danger)
                    NeonButton("Try again", list.reload)
                }
            }
            is Load.Ok -> {
                if (s.value.isEmpty()) item("none") { Text("No extensions yet.", color = c.muted) }
                itemsIndexed(s.value, key = { _, p -> p.manifest.id }) { i, p ->
                    ProviderRow(
                        p, first = i == 0, last = i == s.value.lastIndex,
                        onToggle = { act { core.setEnabled(p.manifest.id, !p.enabled) } },
                        onMove = { up -> act { core.move(p.manifest.id, up) } },
                        onRemove = { act { core.remove(p.manifest.id) } },
                        onRefresh = { act { core.refreshProvider(p.manifest.id); nav.toast("${p.manifest.name} is up to date") } },
                        onAllow = { host -> act { core.approveHost(host); nav.toast("Allowed $host") } },
                        onReconnect = {
                            jfUrl = p.manifestUrl
                            jfState = AddState.Idle
                            showJellyfin = true
                            reconnects++
                        },
                    )
                }
            }
        }
    }
}

@Composable
private fun Panel(content: @Composable () -> Unit) {
    val c = Neon.c
    Column(
        Modifier.widthIn(max = 860.dp).clip(RoundedCornerShape(16.dp)).background(c.surface)
            .border(1.dp, c.border, RoundedCornerShape(16.dp)).padding(22.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) { content() }
}

@Composable
private fun ProviderRow(p: ProviderInfo, first: Boolean, last: Boolean, onToggle: () -> Unit, onMove: (Boolean) -> Unit, onRemove: () -> Unit, onRefresh: () -> Unit, onAllow: (String) -> Unit, onReconnect: () -> Unit) {
    val c = Neon.c
    var confirm by remember(p.manifest.id) { mutableStateOf(false) }
    Column(
        Modifier.widthIn(max = 1100.dp).fillMaxWidth().clip(RoundedCornerShape(14.dp)).background(c.surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
            Art(p.manifest.logo, p.manifest.name.take(1), Modifier.size(48.dp).clip(RoundedCornerShape(10.dp)))
            Column(Modifier.weight(1f)) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(p.manifest.name, style = MaterialTheme.typography.titleMedium, color = if (p.enabled) c.text else c.muted)
                    TrustPill(p.trust)
                    if (!p.enabled) Pill("Off", c.muted)
                }
                Text(
                    "v${p.manifest.version} · ${p.manifest.types.joinToString(", ")}" +
                        p.manifest.resources.map { it.resource }.distinct().takeIf { it.isNotEmpty() }
                            ?.joinToString(prefix = " · ") { resourceLabel(it) }.orEmpty(),
                    style = MaterialTheme.typography.bodySmall, color = c.muted, maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                if (p.problem != null) {
                    Text(p.problem.explanation, style = MaterialTheme.typography.bodySmall, color = c.warn)
                } else {
                    Text(healthText(p.health), style = MaterialTheme.typography.bodySmall, color = if (p.health.failures > 0) c.warn else c.muted, maxLines = 1)
                }
            }
        }
        ButtonRow {
            val blocked = p.problem?.hostToAllow
            if (blocked != null) NeonButton("Allow $blocked", { onAllow(blocked) }, primary = true)
            else if (p.problem != null && p.manifest.protocol == "jellyfin") NeonButton("Reconnect", onReconnect, primary = true)
            NeonButton(if (p.enabled) "Turn off" else "Turn on", onToggle)
            if (blocked == null) NeonButton(if (p.problem != null) "Try again" else "Refresh", onRefresh)
            NeonButton("Up", { onMove(true) }, icon = Icons.Filled.KeyboardArrowUp, enabled = !first)
            NeonButton("Down", { onMove(false) }, icon = Icons.Filled.KeyboardArrowDown, enabled = !last)
            // One button for both steps, so focus stays on it; moving away cancels.
            NeonButton(
                if (confirm) "Really remove?" else "Remove",
                { if (confirm) onRemove() else confirm = true },
                Modifier.onFocusChanged { if (!it.isFocused) confirm = false },
                icon = Icons.Filled.Delete, primary = confirm,
            )
        }
    }
}

/** How an extension is reached. Who runs it is something Nimbus can't know, so this doesn't suggest otherwise. */
@Composable
internal fun TrustPill(trust: String) = when (trust) {
    "personal" -> Pill("Personal server", Neon.c.ok)
    "local" -> Pill("Local network")
    "unencrypted" -> Pill("Not encrypted", Neon.c.warn)
    else -> Pill("Encrypted", Neon.c.ok)
}

internal fun trustHelp(trust: String): String = when (trust) {
    "personal" -> "Your own media server (direct play). Its API token is stored only in the Android Keystore."
    "local" -> "Runs on this device or your own network, at an address you allowed."
    "unencrypted" -> "Reached over plain HTTP: anyone on the way can see your requests and change the answers."
    else -> "Reached over HTTPS, so nobody in between can read or change what it sends. This doesn't vouch for who runs it."
}

private fun protocolLabel(protocol: String): String = when (protocol) {
    "stremio" -> "Stremio add-on"
    "jellyfin" -> "Jellyfin server"
    else -> "Nimbus provider"
}

internal fun healthText(health: ProviderHealth): String = when {
    health.requests == 0 -> "No requests yet"
    health.failures > 0 -> "${health.failures} of ${health.requests} recent requests failed"
    else -> "Healthy · avg ${health.averageMs ?: 0} ms"
}

private fun resourceLabel(resource: String): String = when (resource) {
    "catalog" -> "Catalogs"
    "meta" -> "Details"
    "stream" -> "Streams"
    "subtitles" -> "Subtitles"
    else -> resource
}

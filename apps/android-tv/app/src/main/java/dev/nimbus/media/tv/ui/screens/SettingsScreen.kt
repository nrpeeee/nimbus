package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.platform.LocalContext
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.AppStatus
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.Settings
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.LoadingBox
import dev.nimbus.media.tv.ui.components.MessageBox
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.OptionRow
import dev.nimbus.media.tv.ui.components.SectionTitle
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

private val resolutions = listOf(null, "2160p", "1080p", "720p", "480p")

@Composable
fun SettingsScreen(core: Core, onChanged: (Settings) -> Unit) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "settings", setOf(dev.nimbus.media.tv.core.CoreEvent.SettingsChanged)) {
        Triple(core.settings(), core.network().approvedHosts, core.status())
    }
    var settings by remember { mutableStateOf<Settings?>(null) }
    var hosts by remember { mutableStateOf<List<String>>(emptyList()) }
    var audio by remember { mutableStateOf("") }
    var subs by remember { mutableStateOf("") }

    LaunchedEffect(loaded.state) {
        (loaded.state as? Load.Ok)?.value?.let { (s, h, _) ->
            settings = s
            hosts = h
            audio = s.audioLanguages.joinToString(", ")
            subs = s.subtitleLanguages.joinToString(", ")
        }
    }

    fun save(next: Settings) {
        val prev = settings
        settings = next
        scope.launch {
            attempt { core.saveSettings(next) }
                .onSuccess { onChanged(next) }
                .onFailure { settings = prev; nav.toast(it.userMessage(), true) }
        }
    }
    fun langs(s: String) = s.split(',', ' ').map { it.trim().lowercase() }.filter { it.isNotEmpty() }.distinct()

    val st = loaded.state
    val s = settings
    if (st is Load.Err) return MessageBox("Couldn't load settings", st.message) { NeonButton("Try again", loaded.reload, primary = true) }
    if (s == null) return LoadingBox(Modifier.fillMaxSize())
    val status = (st as? Load.Ok)?.value?.third

    var tab by rememberSaveable { mutableStateOf("general") }
    LazyColumn(
        Modifier.fillMaxSize(),
        contentPadding = PaddingValues(top = 32.dp, bottom = 48.dp, start = 48.dp, end = 48.dp),
        verticalArrangement = Arrangement.spacedBy(22.dp),
    ) {
        item { Text("Settings", style = MaterialTheme.typography.headlineMedium, color = Neon.c.text) }
        item {
            OptionRow {
                listOf("general" to "General", "playback" to "Playback", "subtitles" to "Subtitles", "audio" to "Audio", "network" to "Sync & network", "about" to "About")
                    .forEach { (id, label) -> NeonButton(label, { tab = id }, selected = tab == id) }
            }
        }
        if (tab == "general") {
        item { SectionTitle("Playback") }
        item {
            Setting("Preferred quality", "Sources at this resolution are ranked first.") {
                resolutions.forEach { r ->
                    NeonButton(r ?: "Any", { save(s.copy(preferredResolution = r)) }, selected = s.preferredResolution == r)
                }
            }
        }
        item {
            Setting("Autoplay next episode", "Shows “Up next” near the end and plays it after a countdown.") {
                Toggle(s.autoplayNext) { save(s.copy(autoplayNext = it)) }
            }
        }
        item {
            Setting("Quick play", "Skip the source list and play the best-ranked source.") {
                Toggle(s.quickPlay) { save(s.copy(quickPlay = it)) }
            }
        }

        item {
            Setting("Auto-switch source", "If a source stalls or fails, try the next best one automatically.") {
                Toggle(s.autoSwitchSource) { save(s.copy(autoSwitchSource = it)) }
            }
        }
        item {
            Setting("Count as watched at", "Titles are marked watched once you pass this much of them.") {
                Choices(listOf(80, 90, 92, 95, 98).map { it to "$it%" }, s.watchedPercent) { save(s.copy(watchedPercent = it)) }
            }
        }

        item { SectionTitle("Languages", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Audio", "Language codes, most preferred first (e.g. en, ja).") {
                TvTextField(audio, { audio = it }, "en", Modifier.width(320.dp), onSubmit = { save(s.copy(audioLanguages = langs(audio))) })
                NeonButton("Save", { save(s.copy(audioLanguages = langs(audio))) })
            }
        }
        item {
            Setting("Subtitles", "Leave empty to start with subtitles off.") {
                TvTextField(subs, { subs = it }, "off", Modifier.width(320.dp), onSubmit = { save(s.copy(subtitleLanguages = langs(subs))) })
                NeonButton("Save", { save(s.copy(subtitleLanguages = langs(subs))) })
            }
        }

        item { SectionTitle("Appearance", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Theme", null) {
                listOf("dark" to "Dark", "light" to "Light", "system" to "System").forEach { (v, l) ->
                    NeonButton(l, { save(s.copy(theme = v)) }, selected = s.theme == v)
                }
            }
        }
        item {
            Setting("High contrast", "Stronger text, borders and selections, easier to see from far away.") {
                Toggle(s.highContrast) { save(s.copy(highContrast = it)) }
            }
        }

        item { SectionTitle("Profiles", Modifier.padding(top = 10.dp)) }
        item { ProfilesPanel(core) }

        }
        if (tab == "playback") {
        item { SectionTitle("Source ranking", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Preferred codec", "Sources using this codec are ranked first. Check your TV can decode it.") {
                Choices(listOf<Pair<String?, String>>(null to "Any", "av1" to "AV1", "hevc" to "HEVC", "h264" to "H.264"), s.preferredCodec) { save(s.copy(preferredCodec = it)) }
            }
        }
        item {
            Setting("HDR", "Rank HDR sources higher, lower, or leave the order alone.") {
                Choices(listOf("any" to "Any", "hdr" to "HDR", "sdr" to "SDR"), s.hdrPreference) { save(s.copy(hdrPreference = it)) }
            }
        }
        item {
            Setting("Audio format", "Rank sources with this sound higher. Atmos needs a TV or receiver that decodes it.") {
                Choices(AUDIO_FORMATS, s.audioFormat) { save(s.copy(audioFormat = it)) }
            }
        }
        item {
            Setting("HDMI Audio Passthrough", "Send compressed surround bitstreams directly to your receiver or soundbar. PCM filters and downmix are bypassed while active. This device only.") {
                Choices(AUDIO_PASSTHROUGH, s.audioPassthrough) { save(s.copy(audioPassthrough = it)) }
            }
        }
        item {
            Setting("Match content frame rate", "Switch display refresh rate to match the video (23.976 / 24 / 25 / 50 / 59.94 / 60 Hz) and restore it on stop. This device only.") {
                Toggle(s.matchFrameRate) { save(s.copy(matchFrameRate = it)) }
            }
        }
        item {
            Setting("Biggest bitrate", "Sources above this many Mbps rank lower.") {
                Choices(listOf<Pair<Int?, String>>(null to "No limit", 10 to "10", 25 to "25", 50 to "50", 100 to "100"), s.maxBitrateMbps) { save(s.copy(maxBitrateMbps = it)) }
            }
        }

        item { SectionTitle("Torrents (this device only)", Modifier.padding(top = 10.dp)) }
        item {
            Setting(
                "Play torrent sources",
                if (status?.torrentAvailable == false) "This build has no torrent engine."
                else "Stream torrent sources peer to peer; other peers can see your IP address. Never synced to your other devices.",
            ) {
                Toggle(s.torrentEnabled) { save(s.copy(torrentEnabled = it)) }
            }
        }
        item {
            Setting("Torrent speed", "How hard streaming pulls: faster uses more peers and more of your connection. This device only.") {
                Choices(TORRENT_PROFILES, s.torrentProfile) { save(s.copy(torrentProfile = it)) }
            }
        }
        item {
            Setting("Torrent cache budget", "Limits disk usage for large streams using a sliding ring buffer. This device only.") {
                Choices(TORRENT_CACHE_BUDGETS, s.torrentCacheBudgetMb) { save(s.copy(torrentCacheBudgetMb = it)) }
            }
        }

        item { SectionTitle("Device compatibility", Modifier.padding(top = 10.dp)) }
        item { CompatPanel(core) }

        item { SectionTitle("Buffering", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Wait after running dry", "How much video to gather before resuming. Longer means fewer pauses.") {
                Choices(listOf(2, 4, 8, 15).map { it to "$it s" }, s.bufferResumeSecs) { save(s.copy(bufferResumeSecs = it)) }
            }
        }
        item {
            Setting("Network timeout", "How long to wait for data before giving up on a source.") {
                Choices(listOf(15, 30, 60, 120).map { it to "$it s" }, s.networkTimeoutSecs) { save(s.copy(networkTimeoutSecs = it)) }
            }
        }

        }
        if (tab == "subtitles") {
        item { SectionTitle("Subtitles") }
        item {
            Setting("Subtitles from extensions", "Offer subtitles that extensions provide, alongside the ones in the file.") {
                Toggle(s.addonSubtitles) { save(s.copy(addonSubtitles = it)) }
            }
        }
        item {
            Setting("Remember subtitle timing", "Keep a subtitle delay you set, for each subtitle language, and use it for the next video too.") {
                Toggle(s.rememberSubtitleDelay) { save(s.copy(rememberSubtitleDelay = it)) }
            }
        }

        item { SectionTitle("Subtitle style", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Size", "Applies to text subtitles, right away while a video plays.") {
                Choices(listOf(75, 100, 125, 150, 200).map { it to "$it%" }, s.subtitleSizePercent) { save(s.copy(subtitleSizePercent = it)) }
            }
        }
        item {
            Setting("Height", "Higher keeps them clear of the bottom edge on TVs that crop it.") {
                Choices(listOf(100 to "Bottom", 94 to "Raised", 85 to "High"), s.subtitlePosition) { save(s.copy(subtitlePosition = it)) }
            }
        }
        item {
            Setting("Color", null) {
                Choices(
                    listOf("#FFFFFF" to "White", "#FFFF00" to "Yellow", "#00FFFF" to "Cyan", "#00FF00" to "Green"),
                    s.subtitleColor.uppercase(),
                ) { save(s.copy(subtitleColor = it)) }
            }
        }
        item {
            Setting("Outline", null) {
                Choices(listOf(0 to "None", 2 to "Thin", 3 to "Normal", 5 to "Thick"), s.subtitleOutline) { save(s.copy(subtitleOutline = it)) }
            }
        }
        item {
            Setting("Shadow", null) {
                Choices(listOf(0 to "Off", 2 to "Soft", 4 to "Strong"), s.subtitleShadow) { save(s.copy(subtitleShadow = it)) }
            }
        }
        item {
            Setting("Background box", "A dark box behind the text, for busy scenes.") {
                Toggle(s.subtitleBackground) { save(s.copy(subtitleBackground = it)) }
            }
        }

        }
        if (tab == "audio") {
        item { SectionTitle("Audio", Modifier.padding(top = 10.dp)) }
        item {
            Setting("Mix down to stereo", "For a TV's own speakers or headphones that aren't surround.") {
                Toggle(s.audioDownmix) { save(s.copy(audioDownmix = it)) }
            }
        }
        item {
            Setting("Sound", "Even out loud and quiet parts, or keep explosions down at night.") {
                Choices(listOf("off" to "Off", "normalize" to "Even out", "night" to "Night"), s.audioProcessing) { save(s.copy(audioProcessing = it)) }
            }
        }

        }
        if (tab == "network") {
        item { SectionTitle("Sync", Modifier.padding(top = 10.dp)) }
        item { SyncPanel(core) }

        item { SectionTitle("Nimbus Connect", Modifier.padding(top = 10.dp)) }
        item { ConnectPanel(core) }

        item { SectionTitle("Local network", Modifier.padding(top = 10.dp)) }
        item {
            Text(
                "Addresses on your own network you've allowed Nimbus to reach. Everything else private is blocked.",
                color = Neon.c.muted, style = MaterialTheme.typography.bodyMedium,
            )
        }
        if (hosts.isEmpty()) item { Text("None", color = Neon.c.muted) }
        items(hosts, key = { it }) { h ->
            Setting(h, null) {
                NeonButton("Remove", {
                    val next = hosts - h
                    scope.launch {
                        attempt { core.setApprovedHosts(next) }.onSuccess { hosts = next }.onFailure { nav.toast(it.userMessage(), true) }
                    }
                })
            }
        }

        }
        if (tab == "about") {
        item { SectionTitle("About", Modifier.padding(top = 10.dp)) }
        item { About(status) }
        item { ReportPanel(core) }
        item { Crashes(core) }
        }
    }
}

@Composable
internal fun Setting(title: String, help: String?, controls: @Composable () -> Unit) {
    Row(Modifier.widthIn(max = 1200.dp), verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.width(360.dp).padding(end = 24.dp)) {
            Text(title, style = MaterialTheme.typography.titleMedium, color = Neon.c.text)
            if (help != null) Text(help, style = MaterialTheme.typography.bodySmall, color = Neon.c.muted)
        }
        OptionRow { controls() }
    }
}

internal val TORRENT_PROFILES = listOf("soft" to "Soft", "standard" to "Standard", "fast" to "Fast", "ultraFast" to "Ultra fast")

internal val TORRENT_CACHE_BUDGETS = listOf<Pair<Long?, String>>(
    null to "Auto (1.5 GB)",
    512L to "512 MB",
    1024L to "1 GB",
    2048L to "2 GB",
    4096L to "4 GB",
)

/** One button per choice; the current one is checked. */
internal val AUDIO_FORMATS = listOf("any" to "Any", "atmos" to "Atmos", "surround" to "Surround", "stereo" to "Stereo")

internal val AUDIO_PASSTHROUGH = listOf("off" to "Off", "auto" to "Auto", "ac3Eac3" to "DD / DD+", "allHd" to "All HD")

@Composable
private fun <T> Choices(options: List<Pair<T, String>>, current: T, onPick: (T) -> Unit) {
    options.forEach { (value, label) -> NeonButton(label, { onPick(value) }, selected = value == current) }
}

@Composable
internal fun Toggle(on: Boolean, onChange: (Boolean) -> Unit) {
    NeonButton("On", { onChange(true) }, selected = on)
    NeonButton("Off", { onChange(false) }, selected = !on)
}

@Composable
private fun ConnectPanel(core: Core) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "connect-status", setOf(dev.nimbus.media.tv.core.CoreEvent.ConnectChanged)) {
        core.connectStatus()
    }
    var busy by remember { mutableStateOf(false) }
    val status = (loaded.state as? Load.Ok)?.value
    if (status == null) {
        Text("Loading Nimbus Connect…", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Setting(
            "Cross-device handoff",
            "Discover nearby Nimbus phones and laptops over encrypted LAN mTLS (offline) or sync presence. Raw stream URLs are never sent.",
        ) {
            Toggle(status.enabled) { enabled ->
                if (busy) return@Toggle
                busy = true
                scope.launch {
                    attempt { core.connectSetEnabled(enabled) }
                        .onSuccess { loaded.reload() }
                        .onFailure { nav.toast(it.userMessage(), true) }
                    busy = false
                }
            }
        }
        if (status.enabled) {
            Setting("Pair a phone or laptop", "Generate a one-time 6-digit code and QR code to pair securely.") {
                NeonButton(if (status.pairing != null) "New pairing code" else "Show pairing code", {
                    scope.launch {
                        attempt { core.connectPairStart() }
                            .onSuccess { loaded.reload() }
                            .onFailure { nav.toast(it.userMessage(), true) }
                    }
                }, primary = status.pairing == null)
            }
            status.pairing?.let { p ->
                Row(horizontalArrangement = Arrangement.spacedBy(24.dp), verticalAlignment = Alignment.CenterVertically) {
                    if (p.qr.isNotEmpty()) QrCode(p.qr, 160.dp)
                    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                        Text("Pairing code", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
                        Text(p.code, color = Neon.c.accent, style = MaterialTheme.typography.displaySmall)
                        Text("Enter this code on your phone or laptop. Expires in 5 minutes.", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
                    }
                }
            }
        }
        if (status.pairedDevices.isNotEmpty()) {
            Text("Paired devices", color = Neon.c.text, style = MaterialTheme.typography.titleSmall)
            status.pairedDevices.forEach { d ->
                Setting(d.deviceName, d.platform) {
                    NeonButton("Unpair", {
                        scope.launch {
                            attempt { core.connectUnpair(d.deviceId) }
                                .onSuccess { loaded.reload() }
                                .onFailure { nav.toast(it.userMessage(), true) }
                        }
                    })
                }
            }
        }
    }
}

@Composable
private fun About(status: AppStatus?) {
    // The app's own version name carries the build number ("0.3.0 (build 19)"); the core's version is the fallback.
    val context = LocalContext.current
    val appVersion = remember(context) {
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull()
    }
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text("Nimbus ${appVersion ?: status?.version ?: ""} · Android TV · ${dev.nimbus.media.tv.player.Players.engine}", color = Neon.c.text2)
        Text("Your library and history stay on this TV. Sync is optional and runs through a server you host.", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
        status?.let {
            Text("This device: ${it.deviceId.take(8)}", color = Neon.c.muted, style = MaterialTheme.typography.bodySmall)
        }
    }
}

/**
 * Codecs this TV struggled to play, which the core noticed on its own (decoded in software, or many dropped frames) and
 * now ranks lower. Kept on this device, never synced; forgetting one ranks it normally again.
 */
@Composable
private fun CompatPanel(core: Core) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val list = rememberLoad(core, "compat") { core.compatList() }
    var busy by remember { mutableStateOf(false) }
    (list.state as? Load.Err)?.let { e ->
        return Setting("Codecs this TV struggled with", "Couldn't read them: ${e.message}") { NeonButton("Try again", list.reload) }
    }
    val entries = (list.state as? Load.Ok)?.value.orEmpty()
    fun forget(codec: String) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                attempt { core.compatForget(codec) }
                    .onSuccess { list.reload() }
                    .onFailure { nav.toast(it.userMessage(), true) }
            } finally {
                busy = false
            }
        }
    }
    if (entries.isEmpty()) {
        Setting("Codecs this TV struggled with", "None so far. If a codec plays badly here, Nimbus remembers it for 90 days and ranks other sources first.") {}
        return
    }
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        entries.forEach { e ->
            val times = if (e.times > 1) " (${e.times} times)" else ""
            Setting(e.codec, "${e.reason.replaceFirstChar { it.uppercase() }}$times. Ranked lower on this TV only.") {
                NeonButton("Forget", { forget(e.codec) }, enabled = !busy)
            }
        }
    }
}

/** Builds a report with the app's logs and settings (addresses and tokens removed) and saves it on the TV. */
@Composable
private fun ReportPanel(core: Core) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    var busy by remember { mutableStateOf(false) }
    var saved by remember { mutableStateOf<dev.nimbus.media.tv.core.DiagnosticReport?>(null) }
    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Setting("Diagnostic report", "System, player, extension health and recent logs, with tokens and private addresses removed. Saved on this TV, never sent.") {
            NeonButton(if (busy) "Working…" else "Create report", {
                if (busy) return@NeonButton
                busy = true
                scope.launch {
                    try {
                        attempt { core.diagnosticReport() }
                            .onSuccess { saved = it; nav.toast("Report saved") }
                            .onFailure { nav.toast(it.userMessage(), true) }
                    } finally {
                        busy = false
                    }
                }
            }, enabled = !busy)
        }
        saved?.let { r ->
            Text("Saved to ${r.path}", color = Neon.c.text2, style = MaterialTheme.typography.bodySmall)
            val pkg = androidx.compose.ui.platform.LocalContext.current.packageName
            val relative = "files/" + r.path.substringAfter("/files/")
            Text(
                "To copy it to a computer (debug builds): adb shell run-as $pkg cat $relative > report.txt",
                color = Neon.c.muted, style = MaterialTheme.typography.bodySmall,
            )
        }
    }
}

@Composable
private fun Crashes(core: Core) {
    val scope = rememberCoroutineScope()
    val list = rememberLoad(core, "crashes") { core.crashReports() }
    var clearing by remember { mutableStateOf(false) }
    (list.state as? Load.Err)?.let { e ->
        return Setting("Crash reports", "Couldn't read the crash reports: ${e.message}") { NeonButton("Try again", list.reload) }
    }
    val n = (list.state as? Load.Ok)?.value?.size ?: 0
    Setting("Crash reports", if (n == 0) "None. Reports stay on this TV and are never sent anywhere." else "$n saved on this TV, with addresses and tokens removed. Get them with adb (see docs/OPERATIONS.md).") {
        if (n > 0) NeonButton("Delete all", {
            if (clearing) return@NeonButton
            clearing = true
            scope.launch {
                try {
                    attempt { core.clearCrashReports() }
                    list.reload()
                } finally {
                    clearing = false
                }
            }
        }, enabled = !clearing)
    }
}

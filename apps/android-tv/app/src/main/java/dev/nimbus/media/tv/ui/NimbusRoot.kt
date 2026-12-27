package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.core.attempt
import androidx.compose.runtime.saveable.listSaver
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.snapshots.SnapshotStateList
import androidx.compose.runtime.toMutableStateList
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.wrapContentWidth
import androidx.compose.foundation.border
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Home
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Settings
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.input.key.KeyEventType
import androidx.compose.ui.input.key.key
import androidx.compose.ui.input.key.onPreviewKeyEvent
import androidx.compose.ui.input.key.type
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.zIndex
import androidx.tv.material3.Icon
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.core.ProfileView
import dev.nimbus.media.tv.core.ProfilesView
import dev.nimbus.media.tv.core.Settings
import dev.nimbus.media.tv.player.TvPlayer
import dev.nimbus.media.tv.ui.components.BrandMark
import dev.nimbus.media.tv.ui.components.NimbusIcons
import dev.nimbus.media.tv.ui.components.focusRing
import dev.nimbus.media.tv.ui.screens.AddonBackupScreen
import dev.nimbus.media.tv.ui.screens.AddonsScreen
import dev.nimbus.media.tv.ui.screens.DetailsScreen
import dev.nimbus.media.tv.ui.screens.DiscoverScreen
import dev.nimbus.media.tv.ui.screens.HomeEditorScreen
import dev.nimbus.media.tv.ui.screens.HomeScreen
import dev.nimbus.media.tv.ui.screens.LibraryScreen
import dev.nimbus.media.tv.ui.screens.LiveScreen
import dev.nimbus.media.tv.ui.screens.isLiveMediaType
import dev.nimbus.media.tv.ui.screens.PlayerScreen
import dev.nimbus.media.tv.ui.screens.ProfileAvatar
import dev.nimbus.media.tv.ui.screens.ProfilePicker
import dev.nimbus.media.tv.ui.screens.clearLoadCache
import kotlinx.coroutines.launch
import dev.nimbus.media.tv.ui.screens.SearchScreen
import dev.nimbus.media.tv.ui.screens.SettingsScreen
import dev.nimbus.media.tv.ui.screens.SourcesScreen
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.delay

sealed interface Screen {
    enum class Top(val label: String, val icon: ImageVector) : Screen {
        Home("Home", Icons.Filled.Home),
        Search("Search", Icons.Filled.Search),
        Live("Live", NimbusIcons.LiveTv),
        Library("Library", NimbusIcons.Bookmark),
        Addons("Extensions", NimbusIcons.Puzzle),
        Settings("Settings", Icons.Filled.Settings),
    }
    data class Details(val mediaType: String, val id: String, val providerHint: String?) : Screen
    data object Discover : Screen
    /** Discover, opened at one catalog ("See all" on a Home row). */
    data class Catalog(val providerId: String, val catalogId: String, val mediaType: String) : Screen
    data object HomeEditor : Screen
    data object AddonBackup : Screen
    /** [allowQuickPlay] is cleared once the player has opened from it, so coming back shows the list. */
    data class Sources(val target: PlayableRef, val title: String, val fromStart: Boolean, val allowQuickPlay: Boolean = true) : Screen
    data object Player : Screen
}

/** The screens opened, kept when Android rebuilds the activity or restarts the app. */
@Composable
fun rememberScreenStack(start: List<Screen>): SnapshotStateList<Screen> =
    rememberSaveable(saver = listSaver(save = { saveScreens(it) }, restore = { restoreScreens(it).toMutableStateList() })) {
        start.toMutableStateList()
    }

/** Tells a rebuilt activity (same process, video still loaded) from a restarted app. */
private val PROCESS = java.util.UUID.randomUUID().toString()

internal fun saveScreens(stack: List<Screen>, process: String = PROCESS): List<String> = listOf(process) + stack.map { s ->
    val fields = when (s) {
        is Screen.Top -> listOf("top", s.name)
        is Screen.Details -> listOf("details", s.mediaType, s.id, s.providerHint)
        is Screen.Sources -> listOf(
            "sources", s.target.mediaType, s.target.id, s.target.videoId, s.title, s.fromStart.toString(), s.allowQuickPlay.toString(),
        )
        Screen.Discover -> listOf("discover")
        is Screen.Catalog -> listOf("catalog", s.providerId, s.catalogId, s.mediaType)
        Screen.HomeEditor -> listOf("homeEditor")
        Screen.AddonBackup -> listOf("addonBackup")
        Screen.Player -> listOf("player")
    }
    kotlinx.serialization.json.JsonArray(fields.map { kotlinx.serialization.json.JsonPrimitive(it) }).toString()
}

internal fun restoreScreens(saved: List<String>, process: String = PROCESS): List<Screen> {
    val restarted = saved.firstOrNull() != process
    val screens = saved.drop(1).mapNotNull { line ->
        val f = (kotlinx.serialization.json.Json.parseToJsonElement(line) as kotlinx.serialization.json.JsonArray)
            .map { (it as kotlinx.serialization.json.JsonPrimitive).let { p -> if (p.isString) p.content else null } }
        when (f[0]) {
            "top" -> Screen.Top.entries.firstOrNull { it.name == f[1] }
            "details" -> Screen.Details(f[1]!!, f[2]!!, f[3])
            // A restarted app must not start playing by itself, and has nothing loaded to show in the player.
            "sources" -> Screen.Sources(PlayableRef(f[1]!!, f[2]!!, f[3]), f[4]!!, f[5].toBoolean(), f[6].toBoolean() && !restarted)
            "discover" -> Screen.Discover
            "catalog" -> Screen.Catalog(f[1]!!, f[2]!!, f[3]!!)
            "homeEditor" -> Screen.HomeEditor
            "addonBackup" -> Screen.AddonBackup
            "player" -> Screen.Player.takeUnless { restarted }
            else -> null
        }
    }
    return screens.ifEmpty { listOf(Screen.Top.Home) }
}

/** Navigation + transient messages, available to every screen. */
class Nav(private val stack: MutableList<Screen>, private val toastState: (String, Boolean) -> Unit) {
    val current: Screen get() = stack.last()

    /** Last focused item per screen key (see [rememberedFocus]). */
    val focusMemory = mutableMapOf<String, String>()

    /** The screen key that has had something take focus since it was last entered. */
    var claimedFocusScreen: String? = null

    fun open(s: Screen) {
        claimedFocusScreen = null
        stack.add(s)
    }
    fun top(t: Screen) {
        stack.clear()
        stack.add(t)
        focusMemory.clear()
        claimedFocusScreen = null
    }
    fun back(): Boolean = if (stack.size > 1) {
        focusMemory.remove(stack.removeAt(stack.lastIndex).toString())
        claimedFocusScreen = null
        true
    } else false

    /** Leave the player: drop it (and the sources list that led to it) from the stack. */
    fun leavePlayer() {
        while (stack.size > 1 && (stack.last() is Screen.Player || stack.last() is Screen.Sources)) {
            focusMemory.remove(stack.removeAt(stack.lastIndex).toString())
        }
        claimedFocusScreen = null
    }
    fun replaceWithPlayer() {
        val last = stack.last()
        if (last is Screen.Player) return
        if (last is Screen.Sources && last.allowQuickPlay) stack[stack.lastIndex] = last.copy(allowQuickPlay = false)
        stack.add(Screen.Player)
    }
    fun toast(message: String, error: Boolean = false) = toastState(message, error)
}

val LocalNav = staticCompositionLocalOf<Nav> { error("no nav") }

@Composable
fun NimbusRoot(
    core: Core,
    player: TvPlayer,
    onSettingsChanged: (Settings) -> Unit,
    start: List<Screen> = listOf(Screen.Top.Home),
) {
    val stack = rememberScreenStack(start)
    var toast by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    var toastSeq by remember { mutableStateOf(0) }
    val nav = remember { Nav(stack) { m, e -> toast = m to e; toastSeq++ } }
    val scope = rememberCoroutineScope()
    // Keeps each screen's saved state (scroll positions) while it's under another one.
    val stateHolder = rememberSaveableStateHolder()
    // Screens that left the stack must not keep their saved state around (or restore it if opened again).
    var knownKeys by remember { mutableStateOf<Set<String>>(emptySet()) }
    val activeKeys = stack.map { it.toString() }.toSet()
    LaunchedEffect(activeKeys) {
        (knownKeys - activeKeys).forEach { stateHolder.removeState(it) }
        knownKeys = activeKeys
    }

    LaunchedEffect(toastSeq) {
        if (toast != null) {
            delay(3500)
            toast = null
        }
    }

    BackHandler(enabled = stack.size > 1 || stack.last() != Screen.Top.Home) {
        if (!nav.back()) nav.top(Screen.Top.Home)
    }

    // Who's watching: loaded once, and again whenever a profile is added, changed or switched.
    var profiles by remember { mutableStateOf<ProfilesView?>(null) }
    var hasLiveCatalogs by remember { mutableStateOf(false) }
    var picking by remember { mutableStateOf(false) }
    var pendingUnlock by remember { mutableStateOf<CoreEvent.ProfileUnlockRequired?>(null) }
    var unlockPin by remember { mutableStateOf("") }
    var unlockError by remember { mutableStateOf<String?>(null) }
    var unlockBusy by remember { mutableStateOf(false) }
    var remoteSearchSeq by remember { mutableStateOf(0) }
    var pendingRemoteSearch by remember { mutableStateOf<Pair<Int, String>?>(null) }
    suspend fun refreshLiveAvailability() {
        attempt { core.discoverCatalogs().any { isLiveMediaType(it.catalog.mediaType) } }
            .onSuccess { hasLiveCatalogs = it }
    }
    LaunchedEffect(core) {
        profiles = attempt { core.profiles() }.onFailure { nav.toast(it.userMessage(), true) }.getOrNull()
        refreshLiveAvailability()
        core.events.collect {
            when (it) {
                CoreEvent.ProfileChanged -> profiles = attempt { core.profiles() }.getOrNull()
                CoreEvent.ProvidersChanged, CoreEvent.SettingsChanged -> refreshLiveAvailability()
                is CoreEvent.Notice -> nav.toast(it.message)
                is CoreEvent.RemoteSearch -> {
                    val q = it.query.trim()
                    if (q.isNotEmpty()) {
                        remoteSearchSeq++
                        pendingRemoteSearch = remoteSearchSeq to q
                        nav.top(Screen.Top.Search)
                        nav.toast("Remote search: $q")
                    }
                }
                is CoreEvent.ProfileUnlockRequired -> {
                    pendingUnlock = it
                    unlockPin = ""
                    unlockError = null
                    unlockBusy = false
                }
                is CoreEvent.State -> {
                    if (it.state == "buffering" && nav.current !is Screen.Player) {
                        val active = attempt { core.playerState().nowPlaying }.getOrNull()
                        if (active != null) nav.open(Screen.Player)
                    }
                }
                else -> {}
            }
        }
    }
    val pv = profiles
    BackHandler(enabled = picking && pv?.needsChoice != true) { picking = false }
    if (pv != null && (pv.needsChoice || picking)) {
        ProfilePicker(
            core, pv,
            onChosen = { next ->
                val switched = next.activeId != pv.activeId
                profiles = next
                picking = false
                if (switched) {
                    clearLoadCache()
                    nav.top(Screen.Top.Home)
                    scope.launch { attempt { core.settings() }.onSuccess { onSettingsChanged(it) } }
                }
            },
            onCancel = if (pv.needsChoice) null else ({ picking = false }),
        )
        return
    }
    // Only offered when there is someone else to switch to.
    val activeProfile = pv?.takeIf { it.profiles.size > 1 }?.let { v -> v.profiles.firstOrNull { it.id == v.activeId } }

    CompositionLocalProvider(LocalNav provides nav) {
        Box(Modifier.fillMaxSize()) {
            val s = stack.last()
            val screenKey = s.toString()
            stateHolder.SaveableStateProvider(screenKey) {
            CompositionLocalProvider(LocalScreenKey provides screenKey) {
            when (s) {
                is Screen.Top -> TopLevel(s, nav, activeProfile, hasLiveCatalogs, { picking = true }) {
                    when (s) {
                        Screen.Top.Home -> HomeScreen(core)
                        Screen.Top.Search -> SearchScreen(
                            core = core,
                            remoteSearch = pendingRemoteSearch,
                            onRemoteSearchConsumed = { seq ->
                                if (pendingRemoteSearch?.first == seq) pendingRemoteSearch = null
                            },
                        )
                        Screen.Top.Live -> LiveScreen(core)
                        Screen.Top.Library -> LibraryScreen(core)
                        Screen.Top.Addons -> AddonsScreen(core)
                        Screen.Top.Settings -> SettingsScreen(core, onSettingsChanged)
                    }
                }
                Screen.Discover -> TopLevel(s, nav, activeProfile, hasLiveCatalogs, { picking = true }) { DiscoverScreen(core) }
                is Screen.Catalog -> TopLevel(s, nav, activeProfile, hasLiveCatalogs, { picking = true }) { DiscoverScreen(core, s) }
                Screen.HomeEditor -> HomeEditorScreen(core)
                Screen.AddonBackup -> AddonBackupScreen(core)
                is Screen.Details -> DetailsScreen(core, s)
                is Screen.Sources -> SourcesScreen(core, s, scope)
                Screen.Player -> PlayerScreen(core, player, scope)
            }
            }
            }
            pendingUnlock?.let { req ->
                val c = Neon.c
                val targetName = pv?.profiles?.firstOrNull { p -> p.id == req.profileId }?.name ?: "Locked profile"
                val firstDigitFocus = remember { FocusRequester() }
                fun dismissUnlock() {
                    scope.launch { attempt { core.connectDismissPendingHandoff() } }
                    pendingUnlock = null
                    unlockPin = ""
                    unlockError = null
                    unlockBusy = false
                }
                fun submitUnlock() {
                    if (unlockPin.length < 4 || unlockBusy) return
                    unlockBusy = true
                    unlockError = null
                    scope.launch {
                        try {
                            attempt { core.connectAcceptPendingHandoff(unlockPin) }
                                .onSuccess {
                                    pendingUnlock = null
                                    unlockPin = ""
                                    unlockError = null
                                    nav.open(Screen.Player)
                                }
                                .onFailure {
                                    unlockError = it.message ?: "Wrong PIN"
                                    unlockPin = ""
                                }
                        } finally {
                            unlockBusy = false
                        }
                    }
                }
                fun appendDigit(d: Char) {
                    if (unlockPin.length < 8) {
                        unlockPin += d
                        unlockError = null
                    }
                }
                Dialog(
                    onDismissRequest = ::dismissUnlock,
                    properties = DialogProperties(usePlatformDefaultWidth = false),
                ) {
                    LaunchedEffect(req) { runCatching { firstDigitFocus.requestFocus() } }
                    Box(
                        Modifier.fillMaxSize().background(Color.Black.copy(alpha = 0.72f)).onPreviewKeyEvent { e ->
                            if (e.type != KeyEventType.KeyDown) return@onPreviewKeyEvent false
                            when (e.key) {
                                Key.Zero, Key.NumPad0 -> { appendDigit('0'); true }
                                Key.One, Key.NumPad1 -> { appendDigit('1'); true }
                                Key.Two, Key.NumPad2 -> { appendDigit('2'); true }
                                Key.Three, Key.NumPad3 -> { appendDigit('3'); true }
                                Key.Four, Key.NumPad4 -> { appendDigit('4'); true }
                                Key.Five, Key.NumPad5 -> { appendDigit('5'); true }
                                Key.Six, Key.NumPad6 -> { appendDigit('6'); true }
                                Key.Seven, Key.NumPad7 -> { appendDigit('7'); true }
                                Key.Eight, Key.NumPad8 -> { appendDigit('8'); true }
                                Key.Nine, Key.NumPad9 -> { appendDigit('9'); true }
                                Key.Backspace, Key.Delete -> {
                                    if (unlockPin.isNotEmpty()) unlockPin = unlockPin.dropLast(1)
                                    true
                                }
                                else -> false
                            }
                        },
                        contentAlignment = Alignment.Center,
                    ) {
                        Column(
                            Modifier.width(440.dp).clip(RoundedCornerShape(18.dp)).background(c.surface).border(1.dp, c.border, RoundedCornerShape(18.dp)).padding(28.dp),
                            verticalArrangement = Arrangement.spacedBy(14.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Text("Unlock $targetName", style = MaterialTheme.typography.headlineSmall, color = c.text)
                            Text(
                                "${req.fromDeviceName} sent a video to this PIN-locked profile. Enter the PIN to play it.",
                                style = MaterialTheme.typography.bodyMedium,
                                color = c.muted,
                            )
                            Box(
                                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface2).border(1.dp, c.border, RoundedCornerShape(12.dp)).padding(vertical = 12.dp, horizontal = 16.dp),
                                contentAlignment = Alignment.Center,
                            ) {
                                Text(
                                    if (unlockPin.isEmpty()) "Enter 4–8 digit PIN" else "• ".repeat(unlockPin.length).trim(),
                                    style = MaterialTheme.typography.titleLarge,
                                    color = if (unlockPin.isEmpty()) c.muted else c.text,
                                )
                            }
                            unlockError?.let { Text(it, color = c.danger, style = MaterialTheme.typography.bodySmall) }
                            val keypadRows = listOf(
                                listOf("1", "2", "3"),
                                listOf("4", "5", "6"),
                                listOf("7", "8", "9"),
                                listOf("⌫", "0", "Clear"),
                            )
                            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                                keypadRows.forEachIndexed { rowIdx, keys ->
                                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                        keys.forEachIndexed { colIdx, label ->
                                            val mod = if (rowIdx == 0 && colIdx == 0) {
                                                Modifier.width(104.dp).focusRequester(firstDigitFocus)
                                            } else {
                                                Modifier.width(104.dp)
                                            }
                                            dev.nimbus.media.tv.ui.components.NeonButton(
                                                text = label,
                                                onClick = {
                                                    when (label) {
                                                        "⌫" -> if (unlockPin.isNotEmpty()) unlockPin = unlockPin.dropLast(1)
                                                        "Clear" -> { unlockPin = ""; unlockError = null }
                                                        else -> appendDigit(label[0])
                                                    }
                                                },
                                                modifier = mod,
                                                enabled = !unlockBusy,
                                            )
                                        }
                                    }
                                }
                            }
                            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                                dev.nimbus.media.tv.ui.components.NeonButton(
                                    text = if (unlockBusy) "Unlocking…" else "Unlock & Play",
                                    onClick = ::submitUnlock,
                                    primary = true,
                                    enabled = unlockPin.length >= 4 && !unlockBusy,
                                )
                                dev.nimbus.media.tv.ui.components.NeonButton("Cancel", ::dismissUnlock, enabled = !unlockBusy)
                            }
                        }
                    }
                }
            }
            AnimatedVisibility(
                visible = toast != null,
                enter = fadeIn(), exit = fadeOut(),
                modifier = Modifier.align(Alignment.BottomCenter).padding(bottom = 40.dp),
            ) {
                val (msg, err) = toast ?: ("" to false)
                val c = Neon.c
                Box(
                    Modifier.clip(RoundedCornerShape(14.dp)).background(if (err) c.danger.copy(alpha = .95f) else c.surface2)
                        .padding(horizontal = 22.dp, vertical = 12.dp),
                ) { Text(msg, color = if (err) c.onAccent else c.text, style = MaterialTheme.typography.bodyLarge) }
            }
        }
    }
}

@Composable
private fun TopLevel(
    current: Screen,
    nav: Nav,
    activeProfile: ProfileView?,
    hasLiveCatalogs: Boolean,
    onSwitchProfile: () -> Unit,
    content: @Composable () -> Unit,
) {
    val c = Neon.c
    Row(Modifier.fillMaxSize()) {
        // A permanent rail, rather than a modal drawer: on a TV the drawer kept focus on its items and made the
        // content to the right unreachable with the D-pad.
        Column(
            Modifier.zIndex(1f).fillMaxHeight().width(80.dp).background(c.sidebar).padding(horizontal = 12.dp, vertical = 24.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Row(Modifier.padding(start = 10.dp, bottom = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                BrandMark(30.dp)
            }
            Screen.Top.entries.forEach { t ->
                if (t == Screen.Top.Live && !hasLiveCatalogs && current != Screen.Top.Live) return@forEach
                if (t == Screen.Top.Addons) Spacer(Modifier.height(18.dp))
                if (t == Screen.Top.Library) {
                    RailButton("Discover", current == Screen.Discover || current is Screen.Catalog, { if (current != Screen.Discover) nav.top(Screen.Discover) }) { tint ->
                        Icon(NimbusIcons.Compass, contentDescription = null, tint = tint)
                    }
                }
                RailButton(t.label, t == current, { if (t != current) nav.top(t) }) { tint ->
                    Icon(t.icon, contentDescription = null, tint = tint)
                }
            }
            if (activeProfile != null) {
                Spacer(Modifier.height(18.dp))
                RailButton("Switch profile", selected = false, onClick = onSwitchProfile) { ProfileAvatar(activeProfile, 24.dp) }
            }
        }
        Box(Modifier.weight(1f).fillMaxSize()) { content() }
    }
}

/**
 * One rail item. The current section has an amber icon and a bar on the screen's edge; focus is the amber ring, and
 * shows the item's name beside the rail (drawn over the page, so nothing moves).
 */
@Composable
private fun RailButton(label: String, selected: Boolean, onClick: () -> Unit, content: @Composable (Color) -> Unit) {
    val c = Neon.c
    var focused by remember { mutableStateOf(false) }
    Box(Modifier.zIndex(if (focused) 1f else 0f).fillMaxWidth().height(50.dp)) {
        Box(
            Modifier.fillMaxSize()
                .focusRing(focused, c.accent, 10.dp, gap = 0.dp)
                .clip(RoundedCornerShape(10.dp))
                .background(if (selected) c.active else c.sidebar)
                .onFocusChanged { focused = it.isFocused }
                .semantics {
                    contentDescription = label
                    this.selected = selected
                }
                .clickable(onClick = onClick),
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.clearAndSetSemantics {}) { content(if (selected) c.accent else if (focused) c.text else c.muted) }
        }
        if (selected) Box(Modifier.align(Alignment.CenterStart).offset(x = (-12).dp).width(4.dp).height(28.dp).background(c.accent))
        if (focused) {
            Box(
                Modifier.align(Alignment.CenterStart).offset(x = 74.dp).wrapContentWidth(Alignment.Start, unbounded = true)
                    .clearAndSetSemantics {}
                    .clip(RoundedCornerShape(8.dp)).background(c.surface2).border(1.dp, c.border, RoundedCornerShape(8.dp))
                    .padding(horizontal = 14.dp, vertical = 8.dp),
            ) { Text(label, style = MaterialTheme.typography.titleSmall, color = c.text, maxLines = 1, softWrap = false) }
        }
    }
}

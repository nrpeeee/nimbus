package dev.nimbus.media.tv.ui.phone

import dev.nimbus.media.tv.core.attempt
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.tv.material3.Icon
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.ProfilesView
import dev.nimbus.media.tv.core.Settings
import dev.nimbus.media.tv.player.TvPlayer
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.LocalScreenKey
import dev.nimbus.media.tv.ui.Nav
import dev.nimbus.media.tv.ui.Screen
import dev.nimbus.media.tv.ui.rememberScreenStack
import dev.nimbus.media.tv.ui.components.NimbusIcons
import dev.nimbus.media.tv.ui.screens.PhoneLive
import dev.nimbus.media.tv.ui.screens.ProfilePicker
import dev.nimbus.media.tv.ui.screens.isLiveMediaType
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import dev.nimbus.media.tv.ui.screens.clearLoadCache
import dev.nimbus.media.tv.ui.screens.userMessage
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** The phone and tablet app: the same core, navigation and player as the TV app, with touch screens. */
@Composable
fun PhoneRoot(
    core: Core,
    player: TvPlayer,
    onSettingsChanged: (Settings) -> Unit,
    onPlaybackActive: (Boolean) -> Unit = {},
    start: List<Screen> = listOf(Screen.Top.Home),
) {
    val stack = rememberScreenStack(start)
    var toast by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    var toastSeq by remember { mutableIntStateOf(0) }
    val nav = remember { Nav(stack) { m, e -> toast = m to e; toastSeq++ } }
    val scope = rememberCoroutineScope()
    val stateHolder = rememberSaveableStateHolder()

    LaunchedEffect(toastSeq) {
        if (toast != null) {
            delay(3500)
            toast = null
        }
    }
    BackHandler(enabled = stack.size > 1 || stack.last() != Screen.Top.Home) {
        if (!nav.back()) nav.top(Screen.Top.Home)
    }

    var profiles by remember { mutableStateOf<ProfilesView?>(null) }
    var hasLiveCatalogs by remember { mutableStateOf(false) }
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
                else -> {}
            }
        }
    }
    val pv = profiles
    if (pv != null && pv.needsChoice) {
        Box(Modifier.fillMaxSize().statusBarsPadding()) {
            ProfilePicker(
                core, pv,
                onChosen = { next ->
                    profiles = next
                    clearLoadCache()
                    nav.top(Screen.Top.Home)
                    scope.launch { attempt { core.settings() }.onSuccess { onSettingsChanged(it) } }
                },
                onCancel = null,
            )
        }
        return
    }

    // A screen that has left the stack keeps its saved state until it is removed. Drop it for the screens opened from
    // others (details, sources); the top-level tabs keep theirs so they come back where they were.
    val activeKeys = stack.map { it.toString() }
    val seen = remember { mutableMapOf<String, Screen>() }
    LaunchedEffect(activeKeys) {
        stack.forEach { seen[it.toString()] = it }
        for (gone in seen.keys - activeKeys.toSet()) {
            if (seen[gone] !is Screen.Top && seen[gone] != Screen.Discover) stateHolder.removeState(gone)
            seen.remove(gone)
        }
    }

    CompositionLocalProvider(LocalNav provides nav) {
        Box(Modifier.fillMaxSize().background(Neon.c.bg)) {
            val s = stack.last()
            val key = s.toString()
            stateHolder.SaveableStateProvider(key) {
                CompositionLocalProvider(LocalScreenKey provides key) {
                    when (s) {
                        Screen.Player -> PhonePlayer(core, player, scope, onPlaybackActive)
                        else -> Column(Modifier.fillMaxSize()) {
                            Box(Modifier.weight(1f).fillMaxWidth().statusBarsPadding()) {
                                when (s) {
                                    is Screen.Top -> when (s) {
                                        Screen.Top.Home -> PhoneHome(core)
                                        Screen.Top.Search -> PhoneSearch(core)
                                        Screen.Top.Live -> PhoneLive(core)
                                        Screen.Top.Library -> PhoneLibrary(core)
                                        Screen.Top.Addons -> PhoneAddons(core)
                                        Screen.Top.Settings -> PhoneSettings(core, onSettingsChanged)
                                    }
                                    is Screen.Details -> PhoneDetails(core, s)
                                    is Screen.Sources -> PhoneSources(core, s, scope)
                                    Screen.Player -> {}
                                    Screen.Discover -> PhoneDiscover(core)
                                    is Screen.Catalog -> PhoneDiscover(core, s)
                                    Screen.AddonBackup -> PhoneAddonBackup(core)
                                    Screen.HomeEditor -> {}
                                }
                            }
                            if (s is Screen.Top || s == Screen.Discover) BottomBar(s, nav, hasLiveCatalogs)
                        }
                    }
                }
            }
            toast?.let { (msg, err) ->
                val c = Neon.c
                Box(
                    Modifier.align(Alignment.BottomCenter).navigationBarsPadding().padding(bottom = 80.dp, start = 16.dp, end = 16.dp)
                        .clip(RoundedCornerShape(14.dp)).background(if (err) c.danger else c.surface2).padding(horizontal = 18.dp, vertical = 12.dp),
                ) { Text(msg, color = if (err) c.onAccent else c.text, style = MaterialTheme.typography.bodyMedium) }
            }
        }
    }
}

/** The phone's tabs: the TV's sidebar, with Discover after Home. */
internal val PHONE_TABS: List<Pair<Screen, Pair<String, androidx.compose.ui.graphics.vector.ImageVector>>> =
    Screen.Top.entries.flatMap { t ->
        val tab = t to (t.label to t.icon)
        if (t == Screen.Top.Home) listOf(tab, Screen.Discover to ("Discover" to NimbusIcons.Compass)) else listOf(tab)
    }

@Composable
private fun BottomBar(current: Screen, nav: Nav, hasLiveCatalogs: Boolean) {
    val c = Neon.c
    val tabs = PHONE_TABS.filter { (t, _) -> t != Screen.Top.Live || hasLiveCatalogs || current == Screen.Top.Live }
    Row(Modifier.fillMaxWidth().background(c.sidebar).navigationBarsPadding().padding(vertical = 6.dp)) {
        tabs.forEach { (t, look) ->
            val (label, icon) = look
            val on = t == current
            Column(
                Modifier.weight(1f).clickable(role = Role.Tab) { if (!on) nav.top(t) }.semantics { selected = on }.padding(vertical = 6.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Icon(icon, contentDescription = null, tint = if (on) c.accent else c.muted, modifier = Modifier.size(24.dp))
                Text(label, color = if (on) c.accent else c.muted, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
            }
        }
    }
}

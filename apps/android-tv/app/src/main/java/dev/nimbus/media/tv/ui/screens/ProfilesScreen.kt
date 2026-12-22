package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.foundation.shape.CircleShape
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.Button
import androidx.tv.material3.ButtonDefaults
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.ProfileView
import dev.nimbus.media.tv.core.ProfilesView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.components.focusBorder
import dev.nimbus.media.tv.ui.phone.PButton
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch

/** A colored circle with the profile's first letter. */
@Composable
fun ProfileAvatar(profile: ProfileView, size: Dp, modifier: Modifier = Modifier) {
    val color = remember(profile.color) {
        runCatching { Color(("FF" + profile.color.removePrefix("#")).toLong(16)) }.getOrDefault(Color(0xFFF59E0B))
    }
    Box(modifier.size(size).clip(CircleShape).background(color), contentAlignment = Alignment.Center) {
        Text(
            profile.name.trim().take(1).uppercase().ifEmpty { "?" },
            color = Color(0xFF090B10),
            fontSize = (size.value * 0.46f).sp,
            fontWeight = FontWeight.Bold,
        )
    }
}

/**
 * "Who's watching?" The whole screen, shown at start-up when there is more than one profile and whenever someone
 * chooses "Switch profile". A profile with a PIN asks for it first.
 */
@Composable
fun ProfilePicker(core: Core, view: ProfilesView, onChosen: (ProfilesView) -> Unit, onCancel: (() -> Unit)?) {
    val c = Neon.c
    val scope = rememberCoroutineScope()
    var locked by remember { mutableStateOf<ProfileView?>(null) }
    var error by remember { mutableStateOf<String?>(null) }
    var busy by remember { mutableStateOf(false) }

    fun choose(p: ProfileView, pin: String?) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                attempt { core.selectProfile(p.id, pin) }
                    .onSuccess { onChosen(it) }
                    .onFailure { error = it.userMessage() }
            } finally {
                busy = false
            }
        }
    }

    Box(Modifier.fillMaxSize().background(c.bg), contentAlignment = Alignment.Center) {
        val pinFor = locked
        if (pinFor == null) {
            val first = remember { FocusRequester() }
            LaunchedEffect(Unit) { runCatching { first.requestFocus() } }
            Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(36.dp)) {
                Text("Who's watching?", style = MaterialTheme.typography.headlineMedium, color = c.text)
                LazyRow(horizontalArrangement = Arrangement.spacedBy(24.dp), contentPadding = PaddingValues(horizontal = 48.dp)) {
                    itemsIndexed(view.profiles, key = { _, p -> p.id }) { i, p ->
                        ProfileTile(p, modifier = if (i == 0) Modifier.focusRequester(first) else Modifier) {
                            error = null
                            if (p.hasPin) locked = p else choose(p, null)
                        }
                    }
                }
                error?.let { Text(it, color = c.danger) }
                if (onCancel != null) NeonButton("Cancel", onCancel)
            }
        } else {
            PinEntry(pinFor, error, busy, onSubmit = { choose(pinFor, it) }, onBack = { locked = null; error = null })
        }
    }
}

@Composable
private fun ProfileTile(p: ProfileView, modifier: Modifier, onClick: () -> Unit) {
    val c = Neon.c
    Button(
        onClick = onClick,
        modifier = modifier,
        shape = ButtonDefaults.shape(RoundedCornerShape(12.dp)),
        colors = ButtonDefaults.colors(
            containerColor = c.surface,
            contentColor = c.text2,
            focusedContainerColor = c.surface2,
            focusedContentColor = c.text,
        ),
        border = ButtonDefaults.border(focusedBorder = focusBorder(12.dp)),
        contentPadding = PaddingValues(22.dp),
    ) {
        Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(10.dp)) {
            ProfileAvatar(p, 96.dp)
            Text(p.name, style = MaterialTheme.typography.titleMedium, maxLines = 1)
            if (p.hasPin) Text("PIN", style = MaterialTheme.typography.labelMedium, color = c.muted)
        }
    }
}

@Composable
private fun PinEntry(p: ProfileView, error: String?, busy: Boolean, onSubmit: (String) -> Unit, onBack: () -> Unit) {
    val c = Neon.c
    var pin by remember { mutableStateOf("") }
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { runCatching { focus.requestFocus() } }
    BackHandler { onBack() }
    Column(horizontalAlignment = Alignment.CenterHorizontally, verticalArrangement = Arrangement.spacedBy(16.dp)) {
        ProfileAvatar(p, 96.dp)
        Text(p.name, style = MaterialTheme.typography.titleLarge, color = c.text)
        Text("Enter this profile's PIN", color = c.muted)
        TvTextField(
            pin, { pin = it.filter(Char::isDigit).take(8) }, "PIN",
            Modifier.width(220.dp).focusRequester(focus),
            keyboardType = KeyboardType.NumberPassword,
            onSubmit = { if (pin.length >= 4 && !busy) onSubmit(pin) },
            visualTransformation = PasswordVisualTransformation(),
        )
        error?.let { Text(it, color = c.danger) }
        ButtonRow {
            NeonButton("Open", { onSubmit(pin) }, primary = true, enabled = pin.length >= 4 && !busy)
            NeonButton("Back", onBack)
        }
    }
}

/** A failed part of a settings page: what went wrong and a way to try again. */
@Composable
internal fun RetryNote(message: String, onRetry: () -> Unit, compact: Boolean) {
    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
        Text(message, color = Neon.c.danger, style = MaterialTheme.typography.bodyMedium)
        if (compact) PButton("Try again", onRetry, Modifier.fillMaxWidth()) else NeonButton("Try again", onRetry)
    }
}

private enum class PinAction { Set, Remove, Delete }

/** Settings → Profiles: add, lock and delete profiles on this TV or phone. */
@Composable
fun ProfilesPanel(core: Core, compact: Boolean = false) {
    val nav = LocalNav.current
    val scope = rememberCoroutineScope()
    val loaded = rememberLoad(core, "profiles", setOf(CoreEvent.ProfileChanged)) { core.profiles() }
    var name by remember { mutableStateOf("") }
    var addPin by remember { mutableStateOf("") }
    var action by remember { mutableStateOf<Pair<String, PinAction>?>(null) }
    var busy by remember { mutableStateOf(false) }
    var newPin by remember { mutableStateOf("") }
    var currentPin by remember { mutableStateOf("") }

    val view = (loaded.state as? Load.Ok)?.value
    if (view == null) {
        val failed = loaded.state as? Load.Err
        if (failed == null) Text("Loading profiles…", color = Neon.c.muted) else RetryNote("Couldn't load profiles: ${failed.message}", loaded.reload, compact)
        return
    }

    fun fail(e: Throwable) = nav.toast(e.userMessage(), true)

    val device = if (compact) "this device" else "this TV"
    Column(verticalArrangement = Arrangement.spacedBy(14.dp)) {
        Text(
            "Each profile has its own saved titles, history and settings. Extensions are shared. When you sign in to sync, every profile and its library follow your account; PINs stay on $device. A PIN stops someone opening a profile by accident; it isn't strong security.",
            color = Neon.c.muted, style = MaterialTheme.typography.bodyMedium,
        )
        view.profiles.forEach { p ->
          androidx.compose.runtime.key(p.id) {
            val active = p.id == view.activeId
            val nameText = p.name + if (active) " · in use" else ""
            val detail = (if (p.isDefault) "Main profile" else "Own library and settings") +
                if (p.hasPin) " · PIN" else ""
            val startSet: () -> Unit = { action = p.id to PinAction.Set; newPin = ""; currentPin = "" }
            val startRemove: () -> Unit = { action = p.id to PinAction.Remove; newPin = ""; currentPin = "" }
            val startDelete: () -> Unit = { action = p.id to PinAction.Delete; newPin = ""; currentPin = "" }
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        ProfileAvatar(p, 40.dp)
                        Column(Modifier.weight(1f)) {
                            Text(nameText, style = MaterialTheme.typography.titleMedium, color = Neon.c.text)
                            Text(detail, style = MaterialTheme.typography.bodySmall, color = Neon.c.muted)
                        }
                    }
                    PButton(if (p.hasPin) "Change PIN" else "Set PIN", startSet, Modifier.fillMaxWidth())
                    if (p.hasPin) PButton("Remove PIN", startRemove, Modifier.fillMaxWidth())
                    if (!p.isDefault && !active) PButton("Delete", startDelete, Modifier.fillMaxWidth())
                }
            } else {
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(16.dp)) {
                    ProfileAvatar(p, 44.dp)
                    Column(Modifier.width(300.dp)) {
                        Text(nameText, style = MaterialTheme.typography.titleMedium, color = Neon.c.text)
                        Text(detail, style = MaterialTheme.typography.bodySmall, color = Neon.c.muted)
                    }
                    ButtonRow {
                        NeonButton(if (p.hasPin) "Change PIN" else "Set PIN", startSet)
                        if (p.hasPin) NeonButton("Remove PIN", startRemove)
                        if (!p.isDefault && !active) NeonButton("Delete", startDelete)
                    }
                }
            }
            val a = action
            if (a != null && a.first == p.id) {
                val label = when (a.second) { PinAction.Set -> "Save PIN"; PinAction.Remove -> "Remove PIN"; PinAction.Delete -> "Delete ${p.name}" }
                val save: () -> Unit = {
                    if (!busy) {
                        busy = true
                        scope.launch {
                            try {
                                attempt {
                                    val current = currentPin.ifEmpty { null }
                                    when (a.second) {
                                        PinAction.Set -> core.setProfilePin(p.id, newPin, current)
                                        PinAction.Remove -> core.setProfilePin(p.id, null, current)
                                        PinAction.Delete -> core.deleteProfile(p.id, current)
                                    }
                                }.onSuccess { action = null; loaded.reload() }.onFailure { fail(it) }
                            } finally {
                                busy = false
                            }
                        }
                    }
                }
                val enabled = !busy && (!p.hasPin || currentPin.length >= 4) && (a.second != PinAction.Set || newPin.length >= 4)
                if (compact) {
                    Column(Modifier.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        if (p.hasPin) {
                            TvTextField(
                                currentPin, { currentPin = it.filter(Char::isDigit).take(8) }, "Current PIN", Modifier.fillMaxWidth(),
                                keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                            )
                        }
                        if (a.second == PinAction.Set) {
                            TvTextField(
                                newPin, { newPin = it.filter(Char::isDigit).take(8) }, "New PIN (4–8 digits)", Modifier.fillMaxWidth(),
                                keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                            )
                        }
                        PButton(label, save, Modifier.fillMaxWidth(), primary = true, enabled = enabled)
                        PButton("Cancel", { action = null }, Modifier.fillMaxWidth())
                    }
                } else {
                    ButtonRow {
                        if (p.hasPin) {
                            TvTextField(
                                currentPin, { currentPin = it.filter(Char::isDigit).take(8) }, "Current PIN", Modifier.widthIn(max = 200.dp).weight(1f, fill = false),
                                keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                            )
                        }
                        if (a.second == PinAction.Set) {
                            TvTextField(
                                newPin, { newPin = it.filter(Char::isDigit).take(8) }, "New PIN (4–8 digits)", Modifier.widthIn(max = 240.dp).weight(1f, fill = false),
                                keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                            )
                        }
                        NeonButton(label, save, primary = true, enabled = enabled)
                        NeonButton("Cancel", { action = null })
                    }
                }
            }
          }
        }

        val add: () -> Unit = {
            if (!busy) {
                busy = true
                scope.launch {
                    try {
                        attempt { core.createProfile(name.trim(), addPin.ifEmpty { null }) }
                            .onSuccess { name = ""; addPin = ""; nav.toast("${it.name} added"); loaded.reload() }
                            .onFailure { fail(it) }
                    } finally {
                        busy = false
                    }
                }
            }
        }
        val canAdd = !busy && name.isNotBlank() && (addPin.isEmpty() || addPin.length >= 4)
        if (compact) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                TvTextField(name, { name = it }, "New profile name", Modifier.fillMaxWidth())
                TvTextField(
                    addPin, { addPin = it.filter(Char::isDigit).take(8) }, "PIN (optional)", Modifier.fillMaxWidth(),
                    keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                )
                PButton("Add profile", add, Modifier.fillMaxWidth(), primary = true, enabled = canAdd)
            }
        } else {
            ButtonRow {
                TvTextField(name, { name = it }, "New profile name", Modifier.widthIn(max = 280.dp).weight(1f, fill = false))
                TvTextField(
                    addPin, { addPin = it.filter(Char::isDigit).take(8) }, "PIN (optional)", Modifier.widthIn(max = 200.dp).weight(1f, fill = false),
                    keyboardType = KeyboardType.NumberPassword, visualTransformation = PasswordVisualTransformation(),
                )
                NeonButton("Add profile", add, primary = true, enabled = canAdd)
            }
        }

        if (view.profiles.size > 1) {
            val title = "Ask who's watching at start-up"
            val help = "Off: Nimbus opens straight to whoever used it last (unless that profile has a PIN)."
            val setAsk: (Boolean) -> Unit = { ask ->
                scope.launch { attempt { core.setAskAtLaunch(ask) }.onSuccess { loaded.reload() }.onFailure { fail(it) } }
            }
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                    Text(title, style = MaterialTheme.typography.titleSmall, color = Neon.c.text)
                    Text(help, style = MaterialTheme.typography.bodySmall, color = Neon.c.muted)
                    ButtonRow { Toggle(view.askAtLaunch, setAsk) }
                }
            } else {
                Setting(title, help) { Toggle(view.askAtLaunch, setAsk) }
            }
        }
    }
}

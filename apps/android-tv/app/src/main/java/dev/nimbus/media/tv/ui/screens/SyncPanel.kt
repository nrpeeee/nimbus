package dev.nimbus.media.tv.ui.screens

import dev.nimbus.media.tv.core.attempt
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Refresh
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
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.LoginView
import dev.nimbus.media.tv.core.SyncDevice
import dev.nimbus.media.tv.core.SyncStatus
import dev.nimbus.media.tv.core.VaultStatusView
import dev.nimbus.media.tv.ui.LocalNav
import dev.nimbus.media.tv.ui.components.ButtonRow
import dev.nimbus.media.tv.ui.components.NeonButton
import dev.nimbus.media.tv.ui.components.Pill
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.components.TvTextField
import dev.nimbus.media.tv.ui.phone.PButton
import dev.nimbus.media.tv.ui.theme.Neon
import kotlinx.coroutines.launch
import java.time.Duration
import java.time.Instant

private fun ago(iso: String?): String {
    if (iso == null) return "never"
    val t = runCatching { Instant.parse(iso) }.getOrNull() ?: runCatching { java.time.OffsetDateTime.parse(iso).toInstant() }.getOrNull() ?: return iso
    val s = Duration.between(t, Instant.now()).seconds.coerceAtLeast(0)
    return when {
        s < 45 -> "just now"
        s < 5400 -> "${s / 60} min ago"
        s < 129600 -> "${s / 3600} h ago"
        else -> "${s / 86400} days ago"
    }
}

/** A QR code from the core's module rows, with a light quiet zone. */
@Composable
fun QrCode(rows: List<String>, size: Dp = 200.dp) {
    if (rows.isEmpty()) return
    val n = rows.size + 8
    Canvas(Modifier.size(size).clip(RoundedCornerShape(12.dp)).background(Color.White)) {
        val m = this.size.width / n
        rows.forEachIndexed { y, row ->
            row.forEachIndexed { x, c ->
                if (c == '1') drawRect(Color(0xFF090B10), Offset((x + 4) * m, (y + 4) * m), Size(m + 0.5f, m + 0.5f))
            }
        }
    }
}

/**
 * Settings → Sync. On a TV the code is shown on screen and approved on a phone;
 * [compact] layouts it for a phone or tablet instead.
 */
@Composable
fun SyncPanel(core: Core, compact: Boolean = false) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val status = rememberLoad(core, "sync-status", setOf(CoreEvent.SyncChanged)) { core.syncStatus() }
    val s = (status.state as? Load.Ok<SyncStatus>)?.value
    var server by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }
    var armDelete by remember { mutableStateOf(false) }

    LaunchedEffect(s?.serverUrl) { if (server.isEmpty()) server = s?.serverUrl.orEmpty() }

    fun run(ok: String? = null, block: suspend () -> Unit) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                attempt { block() }
                    .onSuccess { ok?.let { nav.toast(it) } }
                    .onFailure { nav.toast(it.userMessage(), true) }
            } finally {
                busy = false
                status.reload()
            }
        }
    }

    Column(
        if (compact) Modifier.fillMaxWidth() else Modifier.widthIn(max = 1100.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        if (s == null) {
            val failed = status.state as? Load.Err
            if (failed == null) Spinner(28.dp) else RetryNote("Couldn't read the sync status: ${failed.message}", status.reload, compact)
            return@Column
        }
        if (!s.signedIn) {
            Text(
                "Sync favorites, watch progress and settings with your other devices through your own Nimbus sync server. " +
                    "Extensions, stream links and network approvals stay on ${if (compact) "this device" else "this TV"}.",
                style = MaterialTheme.typography.bodyMedium, color = c.muted,
            )
            val connect: () -> Unit = {
                if (server.isNotBlank()) run("Sync server found") { core.syncSetServer(server.trim()) }
            }
            val canConnect = !busy && server.isNotBlank() && server.trim() != s.serverUrl
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    TvTextField(
                        server, { server = it }, "https://sync.example.com", Modifier.fillMaxWidth(),
                        keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go, onSubmit = connect,
                    )
                    PButton("Connect", connect, Modifier.fillMaxWidth(), enabled = canConnect)
                }
            } else {
                ButtonRow {
                    TvTextField(
                        server, { server = it }, "https://sync.example.com", Modifier.widthIn(max = 520.dp).weight(1f, fill = false),
                        keyboardType = KeyboardType.Uri, imeAction = ImeAction.Go, onSubmit = connect,
                    )
                    NeonButton("Connect", connect, enabled = canConnect)
                }
            }
            val login = s.login
            when {
                login != null && login.kind == "device" -> DeviceCode(login, compact) { run { core.syncCancelSignIn() } }
                s.serverUrl != null && s.supportsDevice ->
                    if (compact) PButton("Sign in", { run { core.syncSignIn() } }, Modifier.fillMaxWidth(), primary = true, enabled = !busy)
                    else ButtonRow { NeonButton("Sign in", { run { core.syncSignIn() } }, primary = true, enabled = !busy) }
                s.serverUrl != null ->
                    Text("This server's identity provider doesn't support signing in with a code, which TVs need.", color = c.warn)
            }
            s.lastError?.let { Text(it, color = c.danger) }
        } else {
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    Text(s.accountName ?: "Signed in", style = MaterialTheme.typography.titleLarge, color = c.text)
                    when (s.phase) {
                        "syncing" -> Pill("Syncing…")
                        "error" -> Pill("Retrying", c.warn)
                        else -> Pill("Up to date", c.ok)
                    }
                }
            } else Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(s.accountName ?: "Signed in", style = MaterialTheme.typography.titleLarge, color = c.text)
                when (s.phase) {
                    "syncing" -> Pill("Syncing…")
                    "error" -> Pill("Retrying", c.warn)
                    else -> Pill("Up to date", c.ok)
                }
            }
            val pending = if (s.pending > 0) " · ${s.pending} change${if (s.pending == 1L) "" else "s"} waiting" else ""
            Text("${s.serverUrl} · last synced ${ago(s.lastSyncAt)}$pending", color = c.muted, style = MaterialTheme.typography.bodyMedium)
            s.lastError?.let { Text(it, color = c.danger) }
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PButton("Sync now", { run { core.syncNow() } }, Modifier.fillMaxWidth(), enabled = !busy && s.phase != "syncing")
                    PButton("Sign out", { run("Signed out of sync") { core.syncSignOut() } }, Modifier.fillMaxWidth(), enabled = !busy)
                }
            } else {
                ButtonRow {
                    NeonButton("Sync now", { run { core.syncNow() } }, icon = Icons.Filled.Refresh, enabled = !busy && s.phase != "syncing")
                    NeonButton("Sign out", { run("Signed out of sync") { core.syncSignOut() } }, enabled = !busy)
                }
            }
            Devices(core, compact)
            ExtensionVaultPanel(core, compact)
            val deleteHelp = "Delete cloud data removes your synced library from the server and signs every device out. Each device keeps its own library."
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(deleteHelp, color = c.muted, style = MaterialTheme.typography.bodySmall)
                    if (armDelete) {
                        PButton("Yes, delete it", { armDelete = false; run("Cloud data deleted") { core.syncDeleteCloudData() } }, Modifier.fillMaxWidth(), primary = true)
                        PButton("Keep it", { armDelete = false }, Modifier.fillMaxWidth())
                    } else {
                        PButton("Delete cloud data…", { armDelete = true }, Modifier.fillMaxWidth(), enabled = !busy)
                    }
                }
            } else Row(horizontalArrangement = Arrangement.spacedBy(16.dp), verticalAlignment = Alignment.CenterVertically) {
                Text(deleteHelp, Modifier.widthIn(max = 520.dp), color = c.muted, style = MaterialTheme.typography.bodySmall)
                // The first button stays in place, so focus does too, and lands on the safe answer.
                NeonButton(if (armDelete) "Keep it" else "Delete cloud data…", { armDelete = !armDelete }, enabled = armDelete || !busy)
                if (armDelete) {
                    NeonButton("Yes, delete it", { armDelete = false; run("Cloud data deleted") { core.syncDeleteCloudData() } }, primary = true)
                }
            }
        }
    }
}

@Composable
private fun DeviceCode(login: LoginView, compact: Boolean, onCancel: () -> Unit) {
    val c = Neon.c
    if (compact) {
        Column(
            Modifier.fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(c.surface).padding(18.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            QrCode(login.qr, 160.dp)
            DeviceCodeDetails(login, onCancel, centered = true, compact = true)
        }
    } else {
        Row(
            Modifier.clip(RoundedCornerShape(16.dp)).background(c.surface).padding(22.dp),
            horizontalArrangement = Arrangement.spacedBy(28.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            QrCode(login.qr)
            DeviceCodeDetails(login, onCancel)
        }
    }
}

@Composable
private fun DeviceCodeDetails(login: LoginView, onCancel: () -> Unit, centered: Boolean = false, compact: Boolean = false) {
    val c = Neon.c
    Column(
        horizontalAlignment = if (centered) Alignment.CenterHorizontally else Alignment.Start,
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Text(if (centered) "Sign in on another device" else "Sign in on your phone", style = MaterialTheme.typography.titleLarge, color = c.text)
        Text("Scan the code, or go to", color = c.text2)
        Text(login.verificationUri ?: "", style = MaterialTheme.typography.titleMedium, color = c.text)
        Text("and enter", color = c.text2)
        Box(Modifier.padding(vertical = 4.dp)) {
            Text(
                login.userCode ?: "",
                color = c.text,
                style = MaterialTheme.typography.displaySmall.copy(fontFamily = FontFamily.Monospace, fontWeight = FontWeight.Bold, letterSpacing = 4.sp),
            )
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), verticalAlignment = Alignment.CenterVertically) {
            Spinner(20.dp)
            Text("Waiting for you to approve…", color = c.muted, style = MaterialTheme.typography.bodySmall)
        }
        if (compact) PButton("Cancel", onCancel) else NeonButton("Cancel", onCancel)
    }
}

@Composable
private fun Devices(core: Core, compact: Boolean) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val devices = rememberLoad(core, "sync-devices", setOf(CoreEvent.SyncChanged)) { core.syncDevices() }
    var armed by remember { mutableStateOf<String?>(null) }
    var revokingId by remember { mutableStateOf<String?>(null) }
    val list = (devices.state as? Load.Ok<List<SyncDevice>>)?.value?.filter { it.revokedAt == null } ?: return
    Text("Devices", style = MaterialTheme.typography.titleMedium, color = c.text)
    list.forEach { d ->
      androidx.compose.runtime.key(d.id) {
        val revoking = revokingId == d.id
        val revoke: () -> Unit = {
            if (revokingId == null) {
                armed = null
                revokingId = d.id
                scope.launch {
                    try {
                        attempt { core.syncRevokeDevice(d.id) }
                            .onSuccess { nav.toast("${d.name} signed out") }
                            .onFailure { nav.toast(it.userMessage(), true) }
                        devices.reload()
                    } finally {
                        revokingId = null
                    }
                }
            }
        }
        if (compact) {
            Column(
                Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface).padding(14.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(d.name, style = MaterialTheme.typography.titleSmall, color = c.text, modifier = Modifier.weight(1f))
                    if (d.current) Pill("This device")
                }
                Text("${d.platform} · seen ${ago(d.lastSeenAt)}", color = c.muted, style = MaterialTheme.typography.bodySmall)
                if (armed == d.id) PButton("Sign it out", revoke, Modifier.fillMaxWidth(), primary = true, enabled = !revoking)
                else PButton("Remove", { armed = d.id }, Modifier.fillMaxWidth(), enabled = !revoking)
            }
        } else {
            Row(
                Modifier.widthIn(max = 900.dp).clip(RoundedCornerShape(12.dp)).background(c.surface).padding(horizontal = 16.dp, vertical = 10.dp),
                horizontalArrangement = Arrangement.spacedBy(16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(Modifier.weight(1f)) {
                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(d.name, style = MaterialTheme.typography.titleSmall, color = c.text)
                        if (d.current) Pill("This TV")
                    }
                    Text("${d.platform} · seen ${ago(d.lastSeenAt)}", color = c.muted, style = MaterialTheme.typography.bodySmall)
                }
                // One button for both steps, so focus stays on it; moving away cancels.
                NeonButton(
                    if (armed == d.id) "Sign it out" else "Remove",
                    { if (armed == d.id) revoke() else armed = d.id },
                    Modifier.onFocusChanged { if (!it.isFocused && armed == d.id) armed = null },
                    primary = armed == d.id, enabled = !revoking,
                )
            }
        }
      }
    }
}

@Composable
private fun ExtensionVaultPanel(core: Core, compact: Boolean) {
    val nav = LocalNav.current
    val c = Neon.c
    val scope = rememberCoroutineScope()
    val vault = rememberLoad(core, "vault-status", setOf(CoreEvent.SyncChanged)) { core.vaultStatus() }
    val v = (vault.state as? Load.Ok<VaultStatusView>)?.value ?: return
    var passphrase by remember { mutableStateOf("") }
    var busy by remember { mutableStateOf(false) }

    fun runVault(ok: String? = null, block: suspend () -> VaultStatusView) {
        if (busy) return
        busy = true
        scope.launch {
            try {
                attempt { block() }
                    .onSuccess {
                        passphrase = ""
                        ok?.let { nav.toast(it) }
                    }
                    .onFailure { nav.toast(it.userMessage(), true) }
            } finally {
                busy = false
                vault.reload()
            }
        }
    }

    Column(
        Modifier.fillMaxWidth().clip(RoundedCornerShape(12.dp)).background(c.surface).padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
            Text("Encrypted extension vault", style = MaterialTheme.typography.titleMedium, color = c.text, modifier = Modifier.weight(1f))
            when {
                v.enabled && v.unlocked -> Pill("Unlocked", c.ok)
                v.hasRemote && !v.unlocked -> Pill("Locked", c.warn)
                else -> Pill("Off")
            }
        }
        Text(
            "Enter your Vault Passphrase or 6-word pairing key to decrypt and pull your synced extensions. " +
                "The derived key stays in Android Keystore and never leaves this device.",
            color = c.muted,
            style = MaterialTheme.typography.bodySmall,
        )
        if (v.enabled && v.unlocked) {
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PButton("Sync vault now", { runVault("Extension vault updated") { core.vaultSyncNow() } }, Modifier.fillMaxWidth(), enabled = !busy)
                    PButton("Lock & disable", { runVault("Vault key cleared from this device") { core.vaultDisable() } }, Modifier.fillMaxWidth(), enabled = !busy)
                }
            } else {
                ButtonRow {
                    NeonButton("Sync vault now", { runVault("Extension vault updated") { core.vaultSyncNow() } }, enabled = !busy)
                    NeonButton("Lock & disable", { runVault("Vault key cleared from this device") { core.vaultDisable() } }, enabled = !busy)
                }
            }
        } else {
            val allowed = vaultPassphraseAllowed(v.hasRemote, passphrase)
            val unlockOrEnable: () -> Unit = {
                if (allowed) {
                    val label = if (v.hasRemote) "Vault unlocked and extensions restored" else "Encrypted extension vault enabled"
                    runVault(label) {
                        if (v.hasRemote) core.vaultUnlock(passphrase.trim()) else core.vaultEnable(passphrase.trim())
                    }
                }
            }
            val genKey: () -> Unit = {
                if (!busy) {
                    scope.launch {
                        attempt { core.vaultGeneratePairingKey() }
                            .onSuccess { passphrase = it }
                            .onFailure { nav.toast(it.userMessage(), true) }
                    }
                }
            }
            TvTextField(
                passphrase,
                { passphrase = it },
                if (v.hasRemote) "Passphrase or 6-word pairing key" else "New passphrase (at least $MIN_VAULT_PASSPHRASE_CHARS characters)",
                Modifier.fillMaxWidth(),
                imeAction = ImeAction.Done,
                onSubmit = unlockOrEnable,
            )
            if (compact) {
                Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    PButton(if (v.hasRemote) "Unlock vault" else "Enable vault", unlockOrEnable, Modifier.fillMaxWidth(), primary = true, enabled = !busy && allowed)
                    if (!v.hasRemote) PButton("Generate 6-word key", genKey, Modifier.fillMaxWidth(), enabled = !busy)
                }
            } else {
                ButtonRow {
                    NeonButton(if (v.hasRemote) "Unlock vault" else "Enable vault", unlockOrEnable, primary = true, enabled = !busy && allowed)
                    if (!v.hasRemote) NeonButton("Generate 6-word key", genKey, enabled = !busy)
                }
            }
        }
        if (v.pendingLocalHosts.isNotEmpty()) {
            Text(
                "Local network extensions require explicit approval on this device:",
                color = c.warn,
                style = MaterialTheme.typography.bodySmall,
            )
            v.pendingLocalHosts.forEach { host ->
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp), verticalAlignment = Alignment.CenterVertically) {
                    Text(host, color = c.text, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f))
                    val approve: () -> Unit = {
                        runVault("Approved $host") {
                            core.approveHost(host)
                            core.vaultSyncNow()
                        }
                    }
                    if (compact) PButton("Allow", approve, enabled = !busy) else NeonButton("Allow", approve, enabled = !busy)
                }
            }
        }
        v.lastError?.let { Text(it, color = c.danger, style = MaterialTheme.typography.bodySmall) }
    }
}

/** The core's `MIN_VAULT_PASSPHRASE_CHARS`. */
private const val MIN_VAULT_PASSPHRASE_CHARS = 12

/** Only a new vault needs a minimum length: an existing one opens with whatever it was made with. */
internal fun vaultPassphraseAllowed(hasRemote: Boolean, passphrase: String): Boolean {
    val p = passphrase.trim()
    return p.isNotEmpty() && (hasRemote || p.codePointCount(0, p.length) >= MIN_VAULT_PASSPHRASE_CHARS)
}

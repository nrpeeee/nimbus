package dev.nimbus.media.tv.core

import dev.nimbus.ffi.EventListener
import dev.nimbus.ffi.FfiException
import dev.nimbus.ffi.NativePlayer
import dev.nimbus.ffi.NativeSecrets
import dev.nimbus.ffi.NimbusCore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.BufferOverflow
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.withContext
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonNull
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.booleanOrNull
import kotlinx.serialization.json.contentOrNull
import kotlinx.serialization.json.doubleOrNull
import kotlinx.serialization.json.encodeToJsonElement
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import kotlinx.serialization.json.longOrNull
import kotlinx.serialization.json.put

/** Core events, decoded from the JSON the Rust side sends. */
sealed interface CoreEvent {
    data class State(val state: String) : CoreEvent
    data class Position(val positionMs: Long, val durationMs: Long) : CoreEvent
    data class Error(val message: String) : CoreEvent
    data object TracksChanged : CoreEvent
    data class ChaptersChanged(val chapters: List<Chapter>) : CoreEvent
    data class VolumeChanged(val volume: Double, val muted: Boolean) : CoreEvent
    data class SubtitleDelayChanged(val delayMs: Long) : CoreEvent
    data class AudioDelayChanged(val delayMs: Long) : CoreEvent
    data class NetStats(val bytesPerSec: Long, val bufferedMs: Long) : CoreEvent
    data class SwarmStats(val connectedPeers: Int, val seenPeers: Int, val bytesPerSec: Long) : CoreEvent
    /** The player was closed. */
    data object Closed : CoreEvent
    data object LibraryChanged : CoreEvent
    data object HomeChanged : CoreEvent
    data object ProvidersChanged : CoreEvent
    data object SettingsChanged : CoreEvent
    data object ProfileChanged : CoreEvent
    data object SyncChanged : CoreEvent
    data object ConnectChanged : CoreEvent
    data class RemoteStatus(val status: RemotePlaybackStatus) : CoreEvent
    data class RemoteSearch(val query: String) : CoreEvent
    data class ProfileUnlockRequired(val profileId: String, val fromDeviceName: String) : CoreEvent
    /** Something the core did on its own that the user should hear about (playback recovery, compatibility notes). */
    data class Notice(val message: String) : CoreEvent
}

val CoreJson = Json {
    ignoreUnknownKeys = true
    explicitNulls = false
    encodeDefaults = true
    coerceInputValues = true
}

/**
 * Typed access to the Rust core. Every command is the same JSON command the
 * desktop app uses; calls run on [Dispatchers.IO] because the core blocks
 * while it talks to add-ons and the database.
 */
class Core(dataDir: String, player: NativePlayer, secrets: NativeSecrets, deviceName: String, engine: String? = null) {
    private val _events = MutableSharedFlow<CoreEvent>(
        extraBufferCapacity = 128,
        onBufferOverflow = BufferOverflow.DROP_OLDEST,
    )
    val events: SharedFlow<CoreEvent> = _events.asSharedFlow()

    private val native: NimbusCore = NimbusCore(dataDir, player, object : EventListener {
        override fun onEvent(json: String) {
            decodeEvent(json)?.let { _events.tryEmit(it) }
        }
    }, secrets, deviceName).also { n ->
        // Settings → About and the diagnostic reports name the engine the core was given.
        engine?.let { runCatching { n.setPlayerEngine(it) } }
    }

    /** Forward a serialized player event from the native player. */
    fun reportPlayerEvent(json: String) {
        runCatching { native.playerEvent(json) }
    }

    /**
     * Forward a serialized `PlaybackStats` (decoder, codec, dropped frames…) from the native player. The core keeps the
     * newest and reads it without calling back into the player, so this never blocks and any thread may call it.
     */
    fun reportPlayerStats(json: String) {
        runCatching { native.playerStats(json) }
    }

    /** Report the connected audio sink's HDMI/bitstream capabilities for sink-aware stream ranking. */
    fun setAudioCapabilities(caps: AudioChainCapabilities) {
        runCatching { native.setAudioCapabilities(CoreJson.encodeToString(caps)) }
    }

    fun shutdown() {
        runCatching { native.shutdown() }
    }

    suspend fun raw(command: String, args: JsonObject = JsonObject(emptyMap())): String = withContext(Dispatchers.IO) {
        try {
            native.call(command, args.toString())
        } catch (e: FfiException.App) {
            throw decodeError(e.json)
        }
    }

    /** A large library or catalog takes a weak TV a while to decode, so that too is kept off the caller's thread. */
    suspend inline fun <reified T> call(command: String, args: JsonObject = JsonObject(emptyMap())): T {
        val json = raw(command, args)
        return withContext(Dispatchers.Default) { CoreJson.decodeFromString<T>(json) }
    }

    // ── catalog ──
    suspend fun home(): HomeView = call("home")
    suspend fun discoverCatalogs(): List<DiscoverCatalog> = call("discover_catalogs")
    suspend fun catalogPage(providerId: String, catalogId: String, mediaType: String, genre: String?, skip: Int): CatalogPage =
        call("catalog_page", buildJsonObject {
            put("query", buildJsonObject {
                put("providerId", providerId)
                put("catalogId", catalogId)
                put("mediaType", mediaType)
                put("genre", genre?.let { JsonPrimitive(it) } ?: JsonNull)
                put("skip", skip)
            })
        })
    suspend fun search(query: String): List<SearchGroup> = call("search", buildJsonObject { put("query", query) })
    /** This profile's recent searches, newest first. */
    suspend fun searchHistory(): List<String> = call("search_history")
    suspend fun addSearch(query: String): List<String> = call("search_history_add", buildJsonObject { put("query", query) })
    /** Forget one search, or all of them with null. */
    suspend fun removeSearch(query: String?): List<String> =
        call("search_history_remove", buildJsonObject { put("query", query?.let { JsonPrimitive(it) } ?: JsonNull) })
    suspend fun details(mediaType: String, id: String, providerHint: String? = null): DetailsView =
        call("details", buildJsonObject {
            put("mediaType", mediaType)
            put("id", id)
            put("providerHint", providerHint?.let { JsonPrimitive(it) } ?: JsonNull)
        })

    // ── playback ──
    suspend fun streams(target: PlayableRef): StreamsView =
        call("streams", buildJsonObject { put("target", CoreJson.encodeToJsonElement(target)) })

    /**
     * Play a source. With [startMs] it opens there instead of at the saved resume point, which is how the player
     * hot-swaps to another source of what is already playing without losing the place.
     */
    suspend fun play(streamId: String, fromStart: Boolean, startMs: Long? = null) {
        raw("play", buildJsonObject {
            put("streamId", streamId)
            put("fromStart", fromStart)
            if (startMs != null) put("startMs", startMs.coerceAtLeast(0L))
        })
    }

    /** Play the episode after the current one; the core picks the source. */
    suspend fun playNextEpisode(): EpisodeStart = call("player_play_episode")

    /** Look up the next episode's sources ahead of time. */
    suspend fun prefetchNextEpisode() { raw("player_prefetch_next") }

    suspend fun playerState(): PlayerView = call("player_state")
    suspend fun stop() { raw("player_stop") }
    /** Load a local text subtitle file (.srt, .ass, .ssa, .vtt or text .sub, up to 5 MB) and select it. */
    suspend fun addSubtitleFile(fileName: String, bytes: ByteArray) {
        val encoded = withContext(Dispatchers.Default) { kotlin.io.encoding.Base64.encode(bytes) }
        raw("player_subtitle_file", buildJsonObject {
            put("fileName", fileName)
            put("data", encoded)
        })
    }
    /** Load a local VobSub subtitle pair (.idx + .sub, up to 32 MB) directly as raw bytes and select it. */
    suspend fun addVobSub(idxName: String, idx: ByteArray, subName: String, pictures: ByteArray) = withContext(Dispatchers.IO) {
        try {
            native.addVobsub(idxName, idx, subName, pictures)
        } catch (e: FfiException.App) {
            throw decodeError(e.json)
        }
    }
    /** The network came, went or changed (Wi-Fi to mobile data, say), so a stalled video can reconnect. */
    suspend fun networkChanged(online: Boolean) { raw("network_changed", buildJsonObject { put("online", online) }) }

    // ── library ──
    suspend fun library(): LibraryView = call("library")
    suspend fun setFavorite(mediaType: String, id: String, favorite: Boolean) {
        raw("favorite_set", buildJsonObject {
            put("mediaType", mediaType)
            put("id", id)
            put("favorite", favorite)
        })
    }
    suspend fun hideFromContinue(id: String) { raw("continue_hide", buildJsonObject { put("id", id) }) }

    // ── add-ons ──
    suspend fun providers(): List<ProviderInfo> = call("providers_list")
    /** The installed add-ons as backup text (the same `nimbus-addons` format the desktop app uses). */
    suspend fun addonsBackup(): String = call("addons_backup")
    /** Read backup text into add-on links; fails with a message fit to show when it can't be read. */
    suspend fun parseAddonsBackup(text: String): List<AddonBackupEntry> = call("addons_backup_parse", buildJsonObject { put("text", text) })
    suspend fun preview(url: String): ProviderPreview = call("provider_preview", buildJsonObject { put("url", url) })
    suspend fun install(url: String) { raw("provider_install", buildJsonObject { put("url", url) }) }
    suspend fun testJellyfin(credentials: JellyfinCredentials): ProviderPreview =
        call("provider_test_jellyfin", buildJsonObject { put("credentials", CoreJson.encodeToJsonElement(credentials)) })
    suspend fun addJellyfin(credentials: JellyfinCredentials): ProviderInfo =
        call("provider_add_jellyfin", buildJsonObject { put("credentials", CoreJson.encodeToJsonElement(credentials)) })
    suspend fun remove(id: String) { raw("provider_remove", buildJsonObject { put("id", id) }) }
    suspend fun setEnabled(id: String, enabled: Boolean) {
        raw("provider_set_enabled", buildJsonObject {
            put("id", id)
            put("enabled", enabled)
        })
    }
    suspend fun move(id: String, up: Boolean) {
        raw("provider_move", buildJsonObject {
            put("id", id)
            put("up", up)
        })
    }
    suspend fun refreshProvider(id: String): ProviderInfo = call("provider_refresh", buildJsonObject { put("id", id) })
    suspend fun approveHost(host: String) {
        raw("network_approve_host", buildJsonObject { put("host", host) })
        runCatching { ArtworkGuard.setApproved(network().approvedHosts) }
    }
    suspend fun network(): NetworkSettings = call("network_get")
    suspend fun setApprovedHosts(hosts: List<String>) {
        raw("network_set_hosts", buildJsonObject { put("hosts", CoreJson.encodeToJsonElement(hosts)) })
        ArtworkGuard.setApproved(hosts)
    }

    // ── settings ──
    suspend fun settings(): Settings = call("settings_get")
    suspend fun saveSettings(s: Settings) {
        raw("settings_set", buildJsonObject { put("settings", CoreJson.encodeToJsonElement(s)) })
    }
    suspend fun status(): AppStatus = call("app_status")

    // ── device compatibility (what this device struggled to play; local to it, never synced) ──
    suspend fun compatList(): List<CompatEntry> = call("compat_list")
    /** Forget one codec's note; returns what is left. */
    suspend fun compatForget(codec: String): List<CompatEntry> = call("compat_forget", buildJsonObject { put("codec", codec) })

    // ── profiles ──
    suspend fun profiles(): ProfilesView = call("profiles_list")
    /** Switch profile (with its PIN, if it has one). Playback stops and progress is saved first. */
    suspend fun selectProfile(id: String, pin: String? = null): ProfilesView =
        call("profile_select", buildJsonObject {
            put("id", id)
            put("pin", pin?.let { JsonPrimitive(it) } ?: JsonNull)
        })
    suspend fun createProfile(name: String, pin: String? = null): ProfileView =
        call("profile_create", buildJsonObject {
            put("name", name)
            put("color", JsonNull)
            put("pin", pin?.let { JsonPrimitive(it) } ?: JsonNull)
        })
    /** Set, change or (newPin null) remove a PIN; changing or removing one needs the current PIN. */
    suspend fun setProfilePin(id: String, newPin: String?, currentPin: String?): ProfileView =
        call("profile_set_pin", buildJsonObject {
            put("id", id)
            put("newPin", newPin?.let { JsonPrimitive(it) } ?: JsonNull)
            put("currentPin", currentPin?.let { JsonPrimitive(it) } ?: JsonNull)
        })
    suspend fun deleteProfile(id: String, pin: String? = null): ProfilesView =
        call("profile_delete", buildJsonObject {
            put("id", id)
            put("pin", pin?.let { JsonPrimitive(it) } ?: JsonNull)
        })
    suspend fun setAskAtLaunch(ask: Boolean): ProfilesView = call("profile_ask_at_launch", buildJsonObject { put("ask", ask) })

    suspend fun diagnosticReport(description: String = ""): DiagnosticReport =
        call("diagnostics_report", buildJsonObject { put("description", description) })
    suspend fun crashReports(): List<CrashReport> = call("diagnostics_crashes")
    suspend fun clearCrashReports() { raw("diagnostics_clear") }

    // ── account sync ──
    suspend fun syncStatus(): SyncStatus = call("sync_status")
    suspend fun syncSetServer(url: String): SyncStatus = call("sync_set_server", buildJsonObject { put("url", url) })
    /** TVs sign in with a code approved on another device. */
    suspend fun syncSignIn(): LoginView = call("sync_sign_in", buildJsonObject { put("method", "device") })
    suspend fun syncCancelSignIn(): SyncStatus = call("sync_cancel_sign_in")
    suspend fun syncNow(): SyncStatus = call("sync_now")
    suspend fun syncSignOut(): SyncStatus = call("sync_sign_out")
    suspend fun syncDevices(): List<SyncDevice> = call("sync_devices")
    suspend fun syncRevokeDevice(id: String) { raw("sync_revoke_device", buildJsonObject { put("id", id) }) }
    suspend fun syncDeleteCloudData(): SyncStatus = call("sync_delete_cloud_data")

    // ── collections & ratings (synced per profile) ──
    suspend fun collectionsList(): List<CollectionView> = call("collections_list")
    suspend fun collectionCreate(name: String): CollectionView =
        call("collection_create", buildJsonObject { put("name", name) })
    suspend fun collectionDelete(id: String): Boolean =
        call("collection_delete", buildJsonObject { put("id", id) })
    suspend fun collectionToggleItem(collectionId: String, mediaType: String, id: String, summary: MediaSummary? = null): Boolean =
        call("collection_toggle_item", buildJsonObject {
            put("collectionId", collectionId)
            put("mediaType", mediaType)
            put("id", id)
            put("summary", summary?.let { CoreJson.encodeToJsonElement(it) } ?: JsonNull)
        })
    suspend fun ratingsList(): List<RatingView> = call("ratings_list")
    suspend fun ratingSet(mediaType: String, id: String, stars: Int?, summary: MediaSummary? = null) {
        raw("rating_set", buildJsonObject {
            put("mediaType", mediaType)
            put("id", id)
            put("stars", stars?.let { JsonPrimitive(it) } ?: JsonNull)
            put("summary", summary?.let { CoreJson.encodeToJsonElement(it) } ?: JsonNull)
        })
    }

    // ── encrypted extension vault ──
    suspend fun vaultStatus(): VaultStatusView = call("vault_status")
    suspend fun vaultGeneratePairingKey(): String = call("vault_generate_pairing_key")
    suspend fun vaultEnable(passphrase: String): VaultStatusView =
        call("vault_enable", buildJsonObject { put("passphrase", passphrase) })
    suspend fun vaultUnlock(passphrase: String): VaultStatusView =
        call("vault_unlock", buildJsonObject { put("passphrase", passphrase) })
    suspend fun vaultDisable(): VaultStatusView = call("vault_disable")
    suspend fun vaultSyncNow(): VaultStatusView = call("vault_sync_now")

    // ── Nimbus Connect ──
    suspend fun connectStatus(): ConnectStatusView = call("connect_status")
    suspend fun connectSetEnabled(enabled: Boolean): ConnectStatusView =
        call("connect_set_enabled", buildJsonObject { put("enabled", enabled) })
    suspend fun connectDevices(): List<ConnectTarget> = call("connect_devices")
    suspend fun connectPairStart(): PairingSessionView = call("connect_pair_start")
    suspend fun connectPairConfirm(deviceId: String, code: String): PairedDeviceView =
        call("connect_pair_confirm", buildJsonObject {
            put("deviceId", deviceId)
            put("code", code)
        })
    suspend fun connectUnpair(deviceId: String) {
        raw("connect_unpair", buildJsonObject { put("deviceId", deviceId) })
    }
    suspend fun connectHandoff(deviceId: String, request: HandoffRequest): RemotePlaybackStatus =
        call("connect_handoff", buildJsonObject {
            put("deviceId", deviceId)
            put("request", CoreJson.encodeToJsonElement(request))
        })
    suspend fun connectSendAction(deviceId: String, action: JsonObject): RemotePlaybackStatus =
        call("connect_send_action", buildJsonObject {
            put("deviceId", deviceId)
            put("action", action)
        })
    suspend fun connectAcceptPendingHandoff(pin: String): RemotePlaybackStatus =
        call("connect_accept_pending_handoff", buildJsonObject { put("pin", pin) })
    suspend fun connectDismissPendingHandoff() {
        raw("connect_dismiss_pending_handoff")
    }
    suspend fun connectClearRemote() {
        raw("connect_clear_remote")
    }

    private fun decodeError(json: String): AppException = try {
        val o = CoreJson.parseToJsonElement(json).jsonObject
        AppException(
            code = o["code"]?.jsonPrimitive?.contentOrNull ?: "invalid",
            message = o["message"]?.jsonPrimitive?.contentOrNull ?: "Something went wrong",
            host = o["host"]?.let { (it as? JsonPrimitive)?.contentOrNull },
        )
    } catch (_: Exception) {
        AppException("invalid", "Something went wrong")
    }

    companion object {
        fun decodeEvent(json: String): CoreEvent? = try {
            val o = CoreJson.parseToJsonElement(json).jsonObject
            when (o.str("kind")) {
                "libraryChanged" -> CoreEvent.LibraryChanged
                "homeChanged" -> CoreEvent.HomeChanged
                "providersChanged" -> CoreEvent.ProvidersChanged
                "settingsChanged" -> CoreEvent.SettingsChanged
                "profileChanged" -> CoreEvent.ProfileChanged
                "syncChanged" -> CoreEvent.SyncChanged
                "connectChanged" -> CoreEvent.ConnectChanged
                "remoteStatus" -> o["status"]?.let {
                    runCatching { CoreJson.decodeFromString<RemotePlaybackStatus>(it.toString()) }.getOrNull()?.let { s -> CoreEvent.RemoteStatus(s) }
                }
                "remoteSearch" -> o.str("query")?.takeIf { it.isNotBlank() }?.let { CoreEvent.RemoteSearch(it) }
                "profileUnlockRequired" -> o.str("profileId")?.let { pid ->
                    CoreEvent.ProfileUnlockRequired(pid, o.str("fromDeviceName") ?: "Another device")
                }
                "notice" -> o.str("message")?.takeIf { it.isNotBlank() }?.let { CoreEvent.Notice(it) }
                "player" -> {
                    val e = o["event"] as? JsonObject ?: return null
                    when (e.str("type")) {
                        "stateChanged" -> CoreEvent.State(e.str("state") ?: "idle")
                        "position" -> CoreEvent.Position(e.long("positionMs"), e.long("durationMs"))
                        "error" -> CoreEvent.Error(e.str("message") ?: "Playback failed")
                        "tracksChanged" -> CoreEvent.TracksChanged
                        "chaptersChanged" -> {
                            val list = e["chapters"]?.let {
                                runCatching { CoreJson.decodeFromString<List<Chapter>>(it.toString()) }.getOrNull()
                            }.orEmpty()
                            CoreEvent.ChaptersChanged(list)
                        }
                        "volumeChanged" -> CoreEvent.VolumeChanged((e["volume"] as? JsonPrimitive)?.doubleOrNull ?: 100.0, (e["muted"] as? JsonPrimitive)?.booleanOrNull ?: false)
                        "subtitleDelayChanged" -> CoreEvent.SubtitleDelayChanged(e.long("delayMs"))
                        "audioDelayChanged" -> CoreEvent.AudioDelayChanged(e.long("delayMs"))
                        "netStats" -> CoreEvent.NetStats(e.long("bytesPerSec"), e.long("bufferedMs"))
                        "swarmStats" -> CoreEvent.SwarmStats(e.long("connectedPeers").toInt(), e.long("seenPeers").toInt(), e.long("bytesPerSec"))
                        "closed" -> CoreEvent.Closed
                        else -> null
                    }
                }
                else -> null
            }
        } catch (_: Exception) {
            null
        }

        private fun JsonObject.str(k: String): String? = (this[k] as? JsonPrimitive)?.contentOrNull
        private fun JsonObject.long(k: String): Long = (this[k] as? JsonPrimitive)?.longOrNull ?: 0L
    }
}
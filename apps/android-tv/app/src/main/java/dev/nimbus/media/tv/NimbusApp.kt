package dev.nimbus.media.tv

import dev.nimbus.media.tv.core.attempt
import android.app.Application
import android.net.ConnectivityManager
import android.net.Network
import android.util.Log
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import coil3.svg.SvgDecoder
import dev.nimbus.media.tv.core.ArtworkGuard
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.CrashReports
import dev.nimbus.media.tv.core.KeystoreSecrets
import dev.nimbus.media.tv.player.AppVisibility
import dev.nimbus.media.tv.player.AudioChainMonitor
import dev.nimbus.media.tv.player.MediaControls
import dev.nimbus.media.tv.player.Players
import dev.nimbus.media.tv.player.TvPlayer
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import java.io.File

sealed interface Startup {
    data object Loading : Startup
    data class Ready(val core: Core, val player: TvPlayer) : Startup
    data class Failed(val message: String) : Startup
}

class NimbusApp : Application(), SingletonImageLoader.Factory {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
    private val _startup = MutableStateFlow<Startup>(Startup.Loading)
    val startup: StateFlow<Startup> = _startup

    /** Set once the core runs. */
    @Volatile var mediaControls: MediaControls? = null
        private set
    @Volatile private var audioChainMonitor: AudioChainMonitor? = null

    override fun onCreate() {
        super.onCreate()
        CrashReports.install(this)
        // Loading the player's libraries, opening the database and loading add-ons all block, so they stay off the main
        // thread.
        scope.launch(Dispatchers.IO) {
            _startup.value = try {
                val player = Players.create(this@NimbusApp)
                val core = Core(File(filesDir, "nimbus").absolutePath, player, KeystoreSecrets(this@NimbusApp), deviceName(), player.engineName)
                player.eventSink = core::reportPlayerEvent
                player.statsSink = core::reportPlayerStats
                // Artwork is fetched by Coil, outside the core, so it gets the approved-host list from here.
                attempt { ArtworkGuard.setApproved(core.network().approvedHosts) }
                attempt { AppVisibility.backgroundAudio = core.settings().backgroundAudio }
                scope.launch { mediaControls = MediaControls(this@NimbusApp, core, scope).also { it.start() } }
                audioChainMonitor?.stop()
                audioChainMonitor = AudioChainMonitor(this@NimbusApp) { caps ->
                    core.setAudioCapabilities(caps)
                }.also { it.start() }
                watchNetwork(core)
                scope.launch(Dispatchers.IO) {
                    core.events.collect {
                        if (it == CoreEvent.SettingsChanged || it == CoreEvent.ProfileChanged) {
                            attempt { AppVisibility.backgroundAudio = core.settings().backgroundAudio }
                        }
                        if (it == CoreEvent.SettingsChanged || it == CoreEvent.ProvidersChanged || it == CoreEvent.ProfileChanged) {
                            attempt { ArtworkGuard.setApproved(core.network().approvedHosts) }
                        }
                    }
                }
                Startup.Ready(core, player)
            } catch (t: Throwable) {
                Log.e("Nimbus", "core failed to start", t)
                Startup.Failed(CrashReports.redact(t.message ?: t.javaClass.simpleName))
            }
        }
    }

    private fun watchNetwork(core: Core) {
        val callback = object : ConnectivityManager.NetworkCallback() {
            override fun onAvailable(network: Network) = report(true)
            override fun onLost(network: Network) = report(false)
            private fun report(online: Boolean) { scope.launch { attempt { core.networkChanged(online) } } }
        }
        attempt { getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(callback) }
            .onFailure { Log.w("Nimbus", "network changes not available", it) }
    }

    /** How this TV appears in the account's device list. */
    private fun deviceName(): String {
        val name = runCatching { android.provider.Settings.Global.getString(contentResolver, "device_name") }.getOrNull()
            ?.trim()
            ?.takeIf { it.isNotEmpty() && !it.equals("null", ignoreCase = true) && !it.equals("unknown", ignoreCase = true) }
            ?: android.os.Build.MODEL?.trim()?.takeIf { it.isNotEmpty() }
            ?: "Android"
        return "Nimbus on $name".take(100)
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            // Coil's default is 25% of the heap; libmpv needs room too on low-memory TV sticks.
            .memoryCache {
                coil3.memory.MemoryCache.Builder()
                    .maxSizePercent(context, 0.15)
                    .build()
            }
            .components {
                add(OkHttpNetworkFetcherFactory(callFactory = { ArtworkGuard.client }))
                add(SvgDecoder.Factory())
            }
            .crossfade(true)
            .build()
}

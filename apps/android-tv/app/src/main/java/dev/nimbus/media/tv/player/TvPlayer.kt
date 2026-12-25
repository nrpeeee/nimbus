package dev.nimbus.media.tv.player

import android.content.Context
import android.os.Build
import android.util.Log
import android.view.Window
import dev.nimbus.ffi.NativePlayer

/** What the app needs from a player: the Rust core's [NativePlayer] plus where to send events. */
interface TvPlayer : NativePlayer {
    /** Set once the core exists (the core needs this player to be built first). */
    var eventSink: ((String) -> Unit)?

    /**
     * Where to send a serialized `PlaybackStats` (see [playbackStatsJson]) about once a second while a video plays. The
     * core keeps the newest and never asks the player, so a player may build it on its own thread.
     */
    var statsSink: ((String) -> Unit)?

    /** What the core and the diagnostic reports call this player: "libmpv" or "Media3 ExoPlayer". */
    val engineName: String

    /** Attach the host activity window so refresh-rate matching can fall back to `preferredDisplayModeId` on API 23–30. */
    fun attachWindow(window: Window?) {}
}

object Players {
    /** Which engine this run is using, for Settings → About: "libmpv" or "Media3". */
    @Volatile var engine: String = "starting"
        private set

    /**
     * libmpv where it can run (Android 8.0+, with its native libraries loadable),
     * Media3 otherwise. The libmpv AAR needs API 26; the app itself supports 24.
     */
    fun create(context: Context): TvPlayer {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && mpvLoads()) {
            engine = "libmpv"
            return MpvNativePlayer(context)
        }
        engine = "Media3"
        return ExoNativePlayer(context)
    }

    private fun mpvLoads(): Boolean = try {
        // libplayer.so is the JNI bridge; it pulls in libmpv and FFmpeg.
        System.loadLibrary("player")
        true
    } catch (t: Throwable) {
        Log.w("Nimbus", "libmpv not available, using Media3", t)
        false
    }
}

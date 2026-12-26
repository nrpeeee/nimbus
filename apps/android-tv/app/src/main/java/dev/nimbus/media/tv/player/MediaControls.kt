package dev.nimbus.media.tv.player

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.drawable.Icon
import android.media.MediaMetadata
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.Build
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import coil3.SingletonImageLoader
import coil3.request.ImageRequest
import coil3.request.SuccessResult
import coil3.request.allowHardware
import coil3.toBitmap
import dev.nimbus.media.tv.MainActivity
import dev.nimbus.media.tv.R
import dev.nimbus.media.tv.core.Core
import dev.nimbus.media.tv.core.CoreEvent
import dev.nimbus.media.tv.core.NowPlayingInfo
import dev.nimbus.media.tv.core.attempt
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlin.math.abs

/**
 * Tells Android what is playing: headset and remote buttons, the lock screen and the assistant control it through this
 * session. With "Background audio" on, [PlaybackService] also keeps the app running with the media notification while its
 * screen is off. Everything here runs on [scope]'s main thread.
 */
class MediaControls(private val app: Context, private val core: Core, private val scope: CoroutineScope) {
    private var state = "idle"
    private var nowPlaying: NowPlayingInfo? = null
    private var positionMs = 0L
    private var durationMs = 0L
    private var positionAt = 0L
    private var art: Pair<String, Bitmap>? = null
    private var artJob: Job? = null
    private var ending: Job? = null

    /** Set by [PlaybackService] while it runs. */
    var service: PlaybackService? = null

    /** The CPU has to stay awake to keep the sound going. */
    val working: Boolean get() = state == "playing" || state == "buffering"

    /** Something is open that the notification can control. */
    val active: Boolean get() = session.isActive

    private val session = MediaSession(app, "Nimbus").apply {
        setCallback(object : MediaSession.Callback() {
            override fun onPlay() = perform(PLAY)
            override fun onPause() = perform(PAUSE)
            override fun onStop() = perform(PAUSE)
            override fun onRewind() = perform(BACK)
            override fun onFastForward() = perform(FORWARD)
            override fun onSeekTo(pos: Long) = send("player_seek", "positionMs", pos)
        })
    }

    fun start() {
        scope.launch {
            core.events.collect { e ->
                when (e) {
                    is CoreEvent.State -> onState(e.state)
                    is CoreEvent.Position -> onPosition(e.positionMs, e.durationMs)
                    CoreEvent.Closed -> onState("idle")
                    else -> {}
                }
            }
        }
    }

    fun perform(action: String) {
        when (action) {
            // Playing unseen is only for those who asked for it.
            PLAY -> if (AppVisibility.mayPlay) send("player_resume")
            PAUSE -> send("player_pause")
            BACK -> send("player_seek_by", "deltaMs", -STEP_MS)
            FORWARD -> send("player_seek_by", "deltaMs", STEP_MS)
            STOP -> send("player_stop")
        }
    }

    private fun send(command: String, key: String? = null, value: Long = 0) {
        scope.launch { attempt { core.raw(command, buildJsonObject { if (key != null) put(key, value) }) } }
    }

    private suspend fun onState(next: String) {
        state = next
        if (next == "playing" || next == "paused" || next == "buffering") {
            ending?.cancel()
            ending = null
            attempt { core.playerState() }.onSuccess { v ->
                nowPlaying = v.nowPlaying
                positionMs = v.snapshot.positionMs
                durationMs = v.snapshot.durationMs
                positionAt = SystemClock.elapsedRealtime()
            }
            session.isActive = true
            publishMetadata()
            publishState()
            showService()
        } else {
            publishState()
            // Between two episodes the player is idle for a moment. Android won't let an app out of sight start the
            // service again, so it is kept until it is clear that nothing follows.
            ending?.cancel()
            ending = scope.launch {
                if (!AppVisibility.visible) delay(NEXT_EPISODE_MS)
                session.isActive = false
                nowPlaying = null
                service?.finish()
            }
        }
    }

    private fun onPosition(position: Long, duration: Long) {
        val expected = positionMs + if (state == "playing") SystemClock.elapsedRealtime() - positionAt else 0
        val jumped = abs(position - expected) > 1500
        val lengthKnown = duration > 0 && duration != durationMs
        if (!jumped && !lengthKnown) return // Android counts on by itself
        positionMs = position
        positionAt = SystemClock.elapsedRealtime()
        if (lengthKnown) {
            durationMs = duration
            if (session.isActive) publishMetadata()
        }
        if (session.isActive) publishState()
    }

    private fun publishState() {
        val s = when (state) {
            "playing" -> PlaybackState.STATE_PLAYING
            "paused" -> PlaybackState.STATE_PAUSED
            "buffering" -> PlaybackState.STATE_BUFFERING
            else -> PlaybackState.STATE_STOPPED
        }
        session.setPlaybackState(
            PlaybackState.Builder()
                .setActions(
                    PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
                        PlaybackState.ACTION_REWIND or PlaybackState.ACTION_FAST_FORWARD or PlaybackState.ACTION_SEEK_TO,
                )
                .setState(s, positionMs, if (state == "playing") 1f else 0f, SystemClock.elapsedRealtime())
                .build(),
        )
        service?.update()
    }

    private fun publishMetadata() {
        val np = nowPlaying ?: return
        val poster = np.summary.poster
        session.setMetadata(
            MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title(np))
                .putString(MediaMetadata.METADATA_KEY_ARTIST, subtitle(np))
                .putLong(MediaMetadata.METADATA_KEY_DURATION, if (durationMs > 0) durationMs else -1)
                .apply { art?.takeIf { it.first == poster }?.let { putBitmap(MediaMetadata.METADATA_KEY_ART, it.second) } }
                .build(),
        )
        if (poster != null && art?.first != poster && artJob?.isActive != true) {
            artJob = scope.launch {
                val request = ImageRequest.Builder(app).data(poster).size(ART_PX).allowHardware(false).build()
                val image = (SingletonImageLoader.get(app).execute(request) as? SuccessResult)?.image ?: return@launch
                art = poster to image.toBitmap()
                publishMetadata()
                service?.update()
            }
        }
    }

    private fun title(np: NowPlayingInfo) = np.videoTitle ?: np.summary.name
    private fun subtitle(np: NowPlayingInfo) = if (np.videoTitle != null) np.summary.name else ""

    /** Android only lets an app start this kind of service while its screen is showing, so it starts with the video. */
    private fun showService() {
        if (service != null || !AppVisibility.backgroundAudio || !AppVisibility.visible) return
        attempt { ContextCompat.startForegroundService(app, Intent(app, PlaybackService::class.java)) }
            .onFailure { Log.w("Nimbus", "background playback not available", it) }
    }

    fun notification(): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            app.getSystemService(NotificationManager::class.java)
                .createNotificationChannel(NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW))
            Notification.Builder(app, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(app)
        }
        val np = nowPlaying
        val open = PendingIntent.getActivity(app, 0, Intent(app, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle(np?.let(::title) ?: "Nimbus")
            .setContentText(np?.let(::subtitle).orEmpty())
            .setLargeIcon(art?.takeIf { it.first == np?.summary?.poster }?.second)
            .setContentIntent(open)
            .setVisibility(Notification.VISIBILITY_PUBLIC)
            .setOngoing(working)
            .setShowWhen(false)
            .addAction(button(android.R.drawable.ic_media_rew, "Back 10 seconds", BACK))
            .addAction(
                if (state == "paused") button(android.R.drawable.ic_media_play, "Play", PLAY)
                else button(android.R.drawable.ic_media_pause, "Pause", PAUSE),
            )
            .addAction(button(android.R.drawable.ic_media_ff, "Forward 10 seconds", FORWARD))
            .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
            .build()
    }

    private fun button(icon: Int, label: String, action: String): Notification.Action {
        val intent = Intent(app, PlaybackService::class.java).setAction(action)
        val pending = PendingIntent.getService(app, 0, intent, PendingIntent.FLAG_IMMUTABLE)
        return Notification.Action.Builder(Icon.createWithResource(app, icon), label, pending).build()
    }

    companion object {
        const val PLAY = "dev.nimbus.PLAY"
        const val PAUSE = "dev.nimbus.PAUSE"
        const val BACK = "dev.nimbus.BACK"
        const val FORWARD = "dev.nimbus.FORWARD"
        const val STOP = "dev.nimbus.STOP"
        internal const val CHANNEL = "playback"
        private const val STEP_MS = 10_000L
        private const val NEXT_EPISODE_MS = 60_000L
        private const val ART_PX = 512
    }
}

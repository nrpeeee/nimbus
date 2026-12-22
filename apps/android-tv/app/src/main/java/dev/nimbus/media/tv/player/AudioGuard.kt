package dev.nimbus.media.tv.player

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import androidx.annotation.RequiresApi
import androidx.core.content.ContextCompat

/**
 * What Android expects of something that plays sound: hold audio focus while playing, pause when another app takes it
 * (and carry on when it is handed back), and pause when headphones are unplugged. Media3 does this itself; this is for
 * libmpv. Everything runs on [handler]'s thread.
 */
@RequiresApi(Build.VERSION_CODES.O)
class AudioGuard(
    private val context: Context,
    private val handler: Handler,
    private val pause: () -> Unit,
    private val resume: () -> Unit,
) {
    private val audio = context.getSystemService(Context.AUDIO_SERVICE) as AudioManager
    private var held = false
    private var listening = false
    /** Paused by a short interruption, so to be resumed after it. */
    private var interrupted = false

    private val request = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
        .setAudioAttributes(
            AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MOVIE).build(),
        )
        .setOnAudioFocusChangeListener(::onFocusChange, handler)
        .build()

    private val unplugged = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            interrupted = false
            pause()
        }
    }

    /** Call when playback starts. Pauses again if the sound isn't ours to take (during a phone call, say). */
    fun playing() {
        interrupted = false
        if (!listening) {
            ContextCompat.registerReceiver(
                context, unplugged, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY), null, handler,
                ContextCompat.RECEIVER_NOT_EXPORTED,
            )
            listening = true
        }
        if (held) return
        held = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        if (!held) pause()
    }

    /** The user (or the app) chose to play or pause, so an interruption no longer decides. */
    fun userChose() {
        interrupted = false
    }

    fun release() {
        interrupted = false
        if (listening) context.unregisterReceiver(unplugged)
        listening = false
        if (held) audio.abandonAudioFocusRequest(request)
        held = false
    }

    internal fun onFocusChange(change: Int) {
        when (change) {
            AudioManager.AUDIOFOCUS_LOSS -> {
                held = false
                interrupted = false
                pause()
            }
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                held = false
                interrupted = true
                pause()
            }
            AudioManager.AUDIOFOCUS_GAIN -> {
                held = true
                if (interrupted && AppVisibility.visible) resume()
                interrupted = false
            }
            // AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK: Android lowers the volume itself.
        }
    }
}

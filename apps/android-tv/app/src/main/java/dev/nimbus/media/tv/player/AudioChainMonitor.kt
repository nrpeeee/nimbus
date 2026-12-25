package dev.nimbus.media.tv.player

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.os.Build
import android.util.Log
import androidx.core.content.ContextCompat
import dev.nimbus.media.tv.core.AudioChainCapabilities

/**
 * Monitors connected HDMI / digital audio outputs and reports sink capabilities
 * (`maxChannels`, E-AC-3 Atmos, TrueHD, DTS-HD) to the Rust core on startup and
 * on `AudioManager.ACTION_HDMI_AUDIO_PLUG` hotplug events.
 */
class AudioChainMonitor(
    context: Context,
    private val onCapabilities: (AudioChainCapabilities) -> Unit,
) {
    private val app = context.applicationContext
    private val audioManager = app.getSystemService(Context.AUDIO_SERVICE) as? AudioManager
    private var registered = false

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action != AudioManager.ACTION_HDMI_AUDIO_PLUG) return
            val caps = query(intent)
            Log.d(TAG, "HDMI audio plug update: $caps")
            onCapabilities(caps)
        }
    }

    fun start() {
        val initial = query(null)
        Log.d(TAG, "Initial audio chain capabilities: $initial")
        onCapabilities(initial)
        if (registered) return
        val filter = IntentFilter(AudioManager.ACTION_HDMI_AUDIO_PLUG)
        runCatching {
            val sticky = ContextCompat.registerReceiver(app, receiver, filter, ContextCompat.RECEIVER_EXPORTED)
            registered = true
            if (sticky != null) {
                val fromSticky = query(sticky)
                Log.d(TAG, "Sticky HDMI audio plug capabilities: $fromSticky")
                onCapabilities(fromSticky)
            }
        }.onFailure { Log.w(TAG, "Could not register HDMI audio plug receiver", it) }
    }

    fun stop() {
        if (!registered) return
        runCatching { app.unregisterReceiver(receiver) }
        registered = false
    }

    private fun query(plugIntent: Intent?): AudioChainCapabilities {
        var maxChannels = 2
        var eac3Atmos = false
        var truehd = false
        var dtsHd = false

        val encodings = HashSet<Int>()
        val devices = runCatching { audioManager?.getDevices(AudioManager.GET_DEVICES_OUTPUTS) }.getOrNull().orEmpty()
        for (dev in devices) {
            if (!isDigitalHomeTheaterOutput(dev.type)) continue
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                for (profile in dev.audioProfiles) {
                    if (profile.format != AudioFormat.ENCODING_INVALID) {
                        encodings.add(profile.format)
                    }
                    for (mask in profile.channelMasks) {
                        val count = channelCountFromMask(mask)
                        if (count > maxChannels) maxChannels = count
                    }
                }
            }
            for (enc in dev.encodings) {
                encodings.add(enc)
            }
            for (count in dev.channelCounts) {
                if (count > maxChannels) maxChannels = count
            }
        }

        if (plugIntent != null) {
            val plugged = plugIntent.getIntExtra(AudioManager.EXTRA_AUDIO_PLUG_STATE, 0) == 1
            if (plugged) {
                plugIntent.getIntArrayExtra(AudioManager.EXTRA_ENCODINGS)?.forEach(encodings::add)
                val plugMax = plugIntent.getIntExtra(AudioManager.EXTRA_MAX_CHANNEL_COUNT, 0)
                if (plugMax > maxChannels) maxChannels = plugMax
            }
        }

        val caps = fromEncodings(encodings, maxChannels)
        eac3Atmos = caps.supportsEac3Atmos
        truehd = caps.supportsTruehd
        dtsHd = caps.supportsDtsHd
        return AudioChainCapabilities(
            maxChannels = caps.maxChannels,
            supportsEac3Atmos = eac3Atmos,
            supportsTruehd = truehd,
            supportsDtsHd = dtsHd,
        )
    }

    companion object {
        private const val TAG = "NimbusAudioChain"

        private fun isDigitalHomeTheaterOutput(type: Int): Boolean = when (type) {
            AudioDeviceInfo.TYPE_HDMI,
            AudioDeviceInfo.TYPE_HDMI_ARC,
            AudioDeviceInfo.TYPE_LINE_DIGITAL,
            -> true
            else -> Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && type == AudioDeviceInfo.TYPE_HDMI_EARC
        }

        private fun channelCountFromMask(mask: Int): Int =
            // Channel position masks use bits above bit 1; count set bits cleanly.
            Integer.bitCount(mask).coerceAtLeast(0)

        /**
         * Pure conversion from Android `AudioFormat.ENCODING_*` constants and channel count
         * into the cross-platform [AudioChainCapabilities] record.
         */
        fun fromEncodings(encodings: Set<Int>, rawMaxChannels: Int): AudioChainCapabilities {
            val supportsEac3 = AudioFormat.ENCODING_E_AC3 in encodings
            val supportsEac3Joc = AudioFormat.ENCODING_E_AC3_JOC in encodings
            val supportsAc3 = AudioFormat.ENCODING_AC3 in encodings
            val supportsTruehd = AudioFormat.ENCODING_DOLBY_TRUEHD in encodings
            val supportsDts = AudioFormat.ENCODING_DTS in encodings
            val supportsDtsHd = AudioFormat.ENCODING_DTS_HD in encodings
            var maxChannels = rawMaxChannels.coerceIn(1, 16)
            if (maxChannels < 6 && (supportsAc3 || supportsEac3 || supportsDts || supportsEac3Joc)) {
                maxChannels = 6
            }
            if (maxChannels < 8 && (supportsTruehd || supportsDtsHd)) {
                maxChannels = 8
            }
            return AudioChainCapabilities(
                maxChannels = maxChannels,
                supportsEac3Atmos = supportsEac3Joc,
                supportsTruehd = supportsTruehd,
                supportsDtsHd = supportsDtsHd,
            )
        }
    }
}

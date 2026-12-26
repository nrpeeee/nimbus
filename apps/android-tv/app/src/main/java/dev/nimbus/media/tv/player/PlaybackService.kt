package dev.nimbus.media.tv.player

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import androidx.core.app.ServiceCompat
import dev.nimbus.media.tv.NimbusApp
import dev.nimbus.media.tv.R

/** Keeps a video's sound going while the app is out of sight, with the notification Android asks for in return. */
class PlaybackService : Service() {
    private val controls get() = (application as NimbusApp).mediaControls
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        val c = controls
        if (c == null) {
            // Android 12+ throws ForegroundServiceDidNotStartInTimeException if startForegroundService()
            // is followed by stopSelf() without first calling startForeground() with a valid notification.
            ServiceCompat.startForeground(
                this,
                NOTIFICATION,
                minimalNotification(),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK,
            )
            ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
            stopSelf()
            return START_NOT_STICKY
        }
        c.service = this
        // Required within seconds of every start, whatever happens next.
        ServiceCompat.startForeground(this, NOTIFICATION, c.notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
        intent?.action?.let(c::perform)
        if (c.active) update() else finish()
        return START_NOT_STICKY
    }

    private fun minimalNotification(): Notification {
        val builder = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            getSystemService(NotificationManager::class.java)
                .createNotificationChannel(
                    NotificationChannel(MediaControls.CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW),
                )
            Notification.Builder(this, MediaControls.CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return builder
            .setSmallIcon(R.drawable.ic_notification)
            .setContentTitle("Nimbus")
            .setOngoing(false)
            .setShowWhen(false)
            .build()
    }

    fun update() {
        val c = controls ?: return
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION, c.notification())
        if (c.working) {
            val lock = wakeLock ?: getSystemService(PowerManager::class.java)
                .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "nimbus:playback").also { it.setReferenceCounted(false); wakeLock = it }
            lock.acquire(WAKE_MS)
        } else {
            wakeLock?.release()
        }
    }

    fun finish() {
        controls?.service = null
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    /** Swiped out of the recent apps: the user is done with it. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        AppVisibility.listening = false
        controls?.perform(MediaControls.STOP)
        finish()
    }

    override fun onDestroy() {
        if (controls?.service === this) controls?.service = null
        wakeLock?.release()
        super.onDestroy()
    }

    private companion object {
        const val NOTIFICATION = 1
        /** A limit in case playback ends without a word; longer than any film. */
        const val WAKE_MS = 6 * 60 * 60 * 1000L
    }
}

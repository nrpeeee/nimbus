package dev.nimbus.media.tv.player

import android.app.NotificationManager
import android.content.Intent
import androidx.test.ext.junit.runners.AndroidJUnit4
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config

@RunWith(AndroidJUnit4::class)
@Config(sdk = [35])
class PlaybackServiceTest {
    @After
    fun reset() {
        AppVisibility.visible = true
        AppVisibility.listening = false
    }

    /**
     * When started before async MediaControls init completes (or from a leftover notification button),
     * PlaybackService must call startForeground(...) before stopSelf() so Android 12+ never throws
     * ForegroundServiceDidNotStartInTimeException.
     */
    @Test
    fun does_not_stay_when_nothing_is_open() {
        val controller = Robolectric.buildService(PlaybackService::class.java, Intent().setAction(MediaControls.PLAY)).create().startCommand(0, 1)
        val service = controller.get()
        val shadow = shadowOf(service)
        // minimalNotification() created the playback channel and startForeground/stopForeground ran before stopSelf().
        assertNotNull(service.getSystemService(NotificationManager::class.java).getNotificationChannel(MediaControls.CHANNEL))
        assertTrue(shadow.isForegroundStopped)
        assertTrue(shadow.isStoppedBySelf)
        controller.destroy()
    }

    @Test
    fun plays_unseen_only_for_someone_listening() {
        AppVisibility.visible = false
        assertFalse(AppVisibility.mayPlay)
        AppVisibility.listening = true
        assertTrue(AppVisibility.mayPlay)
        assertEquals(false, AppVisibility.visible)
    }
}

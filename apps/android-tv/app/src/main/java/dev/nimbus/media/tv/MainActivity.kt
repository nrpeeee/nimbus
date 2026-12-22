package dev.nimbus.media.tv

import dev.nimbus.media.tv.core.attempt
import android.app.PictureInPictureParams
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.util.Rational
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.tv.material3.MaterialTheme
import androidx.tv.material3.Text
import dev.nimbus.media.tv.core.Settings
import dev.nimbus.media.tv.player.AppVisibility
import dev.nimbus.media.tv.ui.NimbusRoot
import dev.nimbus.media.tv.ui.components.Spinner
import dev.nimbus.media.tv.ui.theme.Neon
import dev.nimbus.media.tv.ui.theme.NimbusTheme
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val app get() = application as NimbusApp
    private var phone = false
    private var playbackActive = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        // Phones: hardware volume keys should change playback volume, not the ringtone.
        volumeControlStream = android.media.AudioManager.STREAM_MUSIC
        // Phones and tablets get the touch screens; TVs keep the remote-driven ones. `--ez phone true` forces the
        // touch version on any device (for testing it on a TV emulator); ignored in release builds, since
        // the activity is exported and another app could otherwise force it.
        val onTv = (getSystemService(UI_MODE_SERVICE) as? android.app.UiModeManager)?.currentModeType ==
            android.content.res.Configuration.UI_MODE_TYPE_TELEVISION
        val debuggable = (applicationInfo.flags and android.content.pm.ApplicationInfo.FLAG_DEBUGGABLE) != 0
        phone = !onTv || (debuggable && intent.getBooleanExtra("phone", false))
        if (!phone) requestedOrientation = android.content.pm.ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        setContent {
            val startup by app.startup.collectAsStateWithLifecycle()
            var theme by remember { mutableStateOf("dark") }
            val dark = when (theme) {
                "light" -> false
                "system" -> (resources.configuration.uiMode and android.content.res.Configuration.UI_MODE_NIGHT_MASK) !=
                    android.content.res.Configuration.UI_MODE_NIGHT_NO
                else -> true
            }
            NimbusTheme(dark = dark, phone = phone) {
                Box(Modifier.fillMaxSize().background(Neon.c.bg)) {
                    when (val s = startup) {
                        Startup.Loading -> Centered { Spinner() }
                        is Startup.Failed -> Centered {
                            Text("Nimbus couldn't start", style = MaterialTheme.typography.headlineMedium)
                            Text(s.message, color = Neon.c.muted)
                        }
                        is Startup.Ready -> {
                            LaunchedEffect(s.core) {
                                attempt { s.core.settings() }.onSuccess { theme = it.theme }
                                // Settings can also change on another device (sync) or with a profile switch.
                                s.core.events.collect { e ->
                                    if (e == dev.nimbus.media.tv.core.CoreEvent.SettingsChanged ||
                                        e == dev.nimbus.media.tv.core.CoreEvent.ProfileChanged
                                    ) {
                                        attempt { s.core.settings() }.onSuccess { theme = it.theme }
                                    }
                                }
                            }
                            if (phone) {
                                dev.nimbus.media.tv.ui.phone.PhoneRoot(
                                    s.core, s.player,
                                    onSettingsChanged = { st: Settings -> theme = st.theme },
                                    onPlaybackActive = { playbackActive = it },
                                )
                            } else {
                                NimbusRoot(s.core, s.player, onSettingsChanged = { st: Settings -> theme = st.theme })
                            }
                        }
                    }
                }
            }
        }
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        // The phone player keeps playing in a small window when the user goes Home.
        if (!phone || !playbackActive || Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        if (isInPictureInPictureMode) return
        attempt {
            enterPictureInPictureMode(
                PictureInPictureParams.Builder()
                    .setAspectRatio(Rational(16, 9))
                    .build(),
            )
        }.onFailure { Log.w("Nimbus", "picture-in-picture not available", it) }
    }

    override fun onStart() {
        super.onStart()
        AppVisibility.visible = true
    }

    override fun onStop() {
        super.onStop()
        // The activity is only being rebuilt.
        if (isChangingConfigurations) return
        // Going into picture-in-picture doesn't stop the activity, but closing that window does.
        AppVisibility.visible = false
        // Leaving the app (Home button, input switch, screen off) pauses playback;
        // progress is saved by the core when it sees the pause.
        (app.startup.value as? Startup.Ready)?.let { r ->
            app.scope.launch { attempt { r.core.raw("player_pause") } }
        }
    }
}

@Composable
private fun Centered(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(48.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp, Alignment.CenterVertically),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) { content() }
}

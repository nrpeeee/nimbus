package dev.nimbus.media.tv.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.ui.Modifier
import androidx.activity.ComponentActivity
import androidx.compose.ui.input.key.Key
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.assertIsSelected
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performKeyInput
import androidx.compose.ui.test.performScrollToIndex
import androidx.compose.ui.test.pressKey
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ApplicationProvider
import androidx.test.ext.junit.runners.AndroidJUnit4
import com.github.takahirom.roborazzi.captureRoboImage
import dev.nimbus.media.tv.NimbusApp
import dev.nimbus.media.tv.Startup
import dev.nimbus.media.tv.core.PlayableRef
import dev.nimbus.media.tv.ui.phone.PhoneRoot
import dev.nimbus.media.tv.ui.screens.clearLoadCache
import dev.nimbus.media.tv.ui.theme.Neon
import dev.nimbus.media.tv.ui.theme.NimbusTheme
import kotlinx.coroutines.runBlocking
import org.junit.After
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import org.robolectric.shadows.ShadowLooper
import java.io.File

private const val PHONE = "w411dp-h891dp-port-night-xhdpi"

/**
 * Renders the real screens (real Rust core, real mock provider, Coil loading
 * its posters) at Android TV size and saves PNGs to app/build/screens/.
 * Skipped unless the host core has been built (see CoreBindingTest).
 */
@RunWith(AndroidJUnit4::class)
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@Config(qualifiers = "w960dp-h540dp-land-television-night-xhdpi", sdk = [35])
@OptIn(androidx.compose.ui.test.ExperimentalTestApi::class)
class ScreenshotTest {
    @get:Rule val compose = createAndroidComposeRule<ComponentActivity>()

    private val target = File(System.getProperty("nimbus.target") ?: "")
    private var mock: Process? = null
    private lateinit var base: String
    private lateinit var ready: Startup.Ready

    @Before
    fun setUp() {
        clearLoadCache() // another test's screens, from another library
        val windows = System.getProperty("os.name").startsWith("Windows")
        val provider = File(target, if (windows) "nimbus-mock-provider.exe" else "nimbus-mock-provider")
        assumeTrue(File(target, System.mapLibraryName("nimbus_ffi")).exists() && provider.exists())
        val p = ProcessBuilder(provider.absolutePath, "--port", "0").redirectErrorStream(true).start()
        mock = p
        val reader = p.inputStream.bufferedReader()
        base = generateSequence { reader.readLine() }.first { it.contains("mock provider on") }.substringAfter("on ").trim()

        val app = ApplicationProvider.getApplicationContext<NimbusApp>()
        val deadline = System.currentTimeMillis() + 15_000
        while (app.startup.value !is Startup.Ready) {
            check(app.startup.value !is Startup.Failed) { "core failed: ${app.startup.value}" }
            check(System.currentTimeMillis() < deadline) { "core didn't start" }
            ShadowLooper.idleMainLooper()
            Thread.sleep(20)
        }
        ready = app.startup.value as Startup.Ready
        runBlocking {
            val core = ready.core
            core.approveHost(base.removePrefix("http://"))
            core.install("$base/stremio/manifest.json")
        }
    }

    @After
    fun tearDown() {
        mock?.destroy()
    }

    private fun settle() {
        repeat(25) {
            compose.mainClock.advanceTimeBy(100)
            ShadowLooper.idleMainLooper()
            Thread.sleep(60)
        }
        compose.waitForIdle()
    }

    private fun shot(name: String) = compose.onRoot().captureRoboImage(File(screens, "$name.png").path)

    private fun key(k: Key) {
        compose.onRoot().performKeyInput { pressKey(k) }
        settle()
    }

    /** D-pad into a title and back: focus returns to the card you came from. */
    @Test
    fun dpadRoundTrip() {
        compose.setContent {
            NimbusTheme(dark = true) {
                Box(Modifier.fillMaxSize().background(Neon.c.bg)) { NimbusRoot(ready.core, ready.player, {}) }
            }
        }
        settle()
        key(Key.DirectionRight) // Signal Garden -> The Long Static
        key(Key.DirectionDown) // -> first series
        key(Key.DirectionCenter)
        compose.onNodeWithText("Add to Library").assertExists()
        shot("08-details-from-dpad")
        compose.runOnUiThread { compose.activity.onBackPressedDispatcher.onBackPressed() }
        settle()
        compose.onNodeWithText("Featured series").assertExists()
        shot("09-back-home-focus")
    }

    private fun show(name: String, vararg stack: Screen, phone: Boolean = false, highContrast: Boolean = false) {
        compose.setContent {
            NimbusTheme(dark = true, phone = phone, highContrast = highContrast) {
                Box(Modifier.fillMaxSize().background(Neon.c.bg)) {
                    if (phone) PhoneRoot(ready.core, ready.player, {}, start = stack.toList())
                    else NimbusRoot(ready.core, ready.player, {}, stack.toList())
                }
            }
        }
        // Let the core answer and Coil fetch/decode posters from the mock.
        repeat(40) {
            compose.mainClock.advanceTimeBy(100)
            ShadowLooper.idleMainLooper()
            Thread.sleep(75)
        }
        compose.waitForIdle()
        compose.onRoot().captureRoboImage(File(screens, "$name.png").path)
    }

    private val screens = File("build/screens").apply { mkdirs() }

    @Test fun home() = show("01-home", Screen.Top.Home)

    @Test fun details() = show("02-details", Screen.Top.Home, Screen.Details("series", "nmock:101", null))

    @Test fun sources() = show(
        "03-sources",
        Screen.Top.Home,
        Screen.Sources(PlayableRef("movie", "nmock:1"), "Signal Garden", false, allowQuickPlay = false),
    )

    @Test fun library() {
        runBlocking { ready.core.setFavorite("movie", "nmock:1", true) }
        show("04-library", Screen.Top.Library)
    }

    @Test fun addons() = show("05-addons", Screen.Top.Addons)

    @Test fun settings() = show("06-settings", Screen.Top.Settings)

    @Test fun search() {
        remember("signal", "harbor lights")
        show("07-search", Screen.Top.Search)
    }

    private fun remember(vararg searches: String) = runBlocking { searches.forEach { ready.core.addSearch(it) } }

    @Test fun highContrast() = show("14-high-contrast", Screen.Top.Home, highContrast = true)

    @Test fun discover() = show("11-discover", Screen.Discover)

    /** "See all" on the last Home row opens that catalog, not the first one. */
    @Test fun seeAll() {
        val row = runBlocking { ready.core.home() }.rows.last { it.items.isNotEmpty() }
        show("11b-see-all", Screen.Top.Home, Screen.Catalog(row.providerId, row.catalogId, row.mediaType))
        compose.onNodeWithText("${row.title} · ${row.providerName}").assertIsSelected()
    }

    @Test @Config(qualifiers = PHONE) fun phoneHome() = show("20-phone-home", Screen.Top.Home, phone = true)

    @Test @Config(qualifiers = PHONE) fun phoneSearch() {
        remember("signal", "harbor lights")
        show("21-phone-search", Screen.Top.Search, phone = true)
    }

    @Test @Config(qualifiers = PHONE) fun phoneAddons() = show("22-phone-addons", Screen.Top.Addons, phone = true)

    @Test @Config(qualifiers = PHONE) fun phoneSettings() = show("23-phone-settings", Screen.Top.Settings, phone = true, highContrast = true)

    /** The phone's Discover tab: type, catalog and genre filters over a grid; picking a type narrows the catalogs. */
    @Test @Config(qualifiers = PHONE) fun phoneDiscover() {
        show("24-phone-discover", Screen.Discover, phone = true)
        compose.onNodeWithText("Movies").assertExists()
        compose.onNodeWithText("Series").performClick()
        settle()
        compose.onNodeWithText("Series").assertIsSelected()
        compose.onNodeWithText("Featured series", substring = true).assertIsSelected()
        compose.onNodeWithText("Featured ·", substring = true).assertDoesNotExist()
        shot("24b-phone-discover-series")
    }

    /** "See all" on a phone Home row opens Discover at that catalog, with a way back. */
    @Test @Config(qualifiers = PHONE) fun phoneSeeAll() {
        val row = runBlocking { ready.core.home() }.rows.last { it.items.isNotEmpty() }
        show("25-phone-see-all", Screen.Top.Home, Screen.Catalog(row.providerId, row.catalogId, row.mediaType), phone = true)
        compose.onNodeWithText("${row.title} · ${row.providerName}").assertIsSelected()
        compose.onNodeWithContentDescription("Back").assertExists()
    }

    /** Phone Extensions opens Backup & restore, which copies the backup to the clipboard and restores from it. */
    @Test @Config(qualifiers = PHONE) fun phoneAddonBackup() {
        show("26-phone-addon-backup-entry", Screen.Top.Addons, phone = true)
        compose.onNodeWithText("Backup & restore").performClick()
        settle()
        compose.onNodeWithText("Copy backup").assertExists()
        compose.onNodeWithText("Share").assertExists()
        compose.onNodeWithText("Paste").assertExists()
        compose.onNodeWithText("Restore backup").assertExists()
        compose.onNodeWithContentDescription("Back").assertExists()
        shot("26-phone-addon-backup")
        compose.onNodeWithText("Copy backup").performClick()
        settle()
        compose.onNodeWithText("Paste").performClick()
        settle()
        compose.onNodeWithText("Restore backup").performClick()
        settle()
        compose.onNodeWithText("Restored", substring = true).assertExists()
    }

    @Test fun homeEditor() = show("12-home-editor", Screen.Top.Home, Screen.HomeEditor)

    @Test fun addonBackup() = show("13-addon-backup", Screen.Top.Addons, Screen.AddonBackup)

    /** Needs a running sync server (docs/SYNC.md, "Trying it locally"): NIMBUS_SYNC_URL=http://127.0.0.1:8787 */
    @Test
    fun syncSignInCode() {
        val url = System.getenv("NIMBUS_SYNC_URL")
        assumeTrue("NIMBUS_SYNC_URL not set", !url.isNullOrBlank())
        runBlocking {
            ready.core.syncSetServer(url!!)
            ready.core.syncSignIn()
        }
        compose.setContent {
            NimbusTheme(dark = true) {
                Box(Modifier.fillMaxSize().background(Neon.c.bg)) { NimbusRoot(ready.core, ready.player, {}, listOf(Screen.Top.Settings)) }
            }
        }
        settle()
        compose.onNode(androidx.compose.ui.test.hasScrollToIndexAction()).performScrollToIndex(10)
        settle()
        shot("10-sync-code")
        runBlocking { ready.core.syncCancelSignIn() }
    }
}

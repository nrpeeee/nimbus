package dev.nimbus.media.tv.core

import dev.nimbus.ffi.AddonSubtitleFile
import dev.nimbus.ffi.NativePlayer
import dev.nimbus.ffi.NativeSecrets
import dev.nimbus.ffi.PlayerProperty
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.flow.first
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Assume.assumeTrue
import org.junit.Before
import org.junit.Test
import java.io.File
import java.nio.file.Files
import java.util.Collections

/**
 * Drives the generated Kotlin bindings and the typed [Core] wrapper against a
 * host build of the Rust core and the mock provider, with a fake player in
 * place of ExoPlayer. Skipped unless `cargo build -p nimbus-ffi -p
 * nimbus-test-fixtures` has been run.
 */
class CoreBindingTest {
    private val target = File(System.getProperty("nimbus.target") ?: "")
    private var mock: Process? = null
    private lateinit var base: String

    private class FakePlayer : NativePlayer {
        val calls: MutableList<String> = Collections.synchronizedList(mutableListOf())
        override fun prepare(sourceJson: String) { calls += "prepare $sourceJson" }
        override fun play() { calls += "play" }
        override fun pause() { calls += "pause" }
        override fun seek(positionMs: Long) { calls += "seek $positionMs" }
        override fun selectAudioTrack(trackId: Long) { calls += "audio $trackId" }
        override fun selectSubtitleTrack(trackId: Long?) { calls += "sub $trackId" }
        override fun setSubtitleDelay(delayMs: Long) {}
        override fun setVolume(volume: Double) {}
        override fun setMuted(muted: Boolean) {}
        override fun setAudioDelay(delayMs: Long) {}
        override fun setProperties(properties: List<PlayerProperty>) {}
        override fun addSubtitleFile(path: String) { calls += "sub_file $path" }
        override fun addsSubtitlesWhilePlaying() = false
        override fun addSubtitle(subtitle: AddonSubtitleFile) {}
        override fun stop() { calls += "stop" }
    }

    @Before
    fun startMock() {
        val lib = File(target, System.mapLibraryName("nimbus_ffi"))
        val bin = File(target, if (System.getProperty("os.name").startsWith("Windows")) "nimbus-mock-provider.exe" else "nimbus-mock-provider")
        assumeTrue("host build of the core not found in $target", lib.exists() && bin.exists())
        val p = ProcessBuilder(bin.absolutePath, "--port", "0").redirectErrorStream(true).start()
        mock = p
        val reader = p.inputStream.bufferedReader()
        val line = generateSequence { reader.readLine() }.first { it.contains("mock provider on") }
        base = line.substringAfter("on ").trim()
    }

    @After
    fun stopMock() {
        mock?.destroy()
    }

    @Test
    fun typedCoreRoundTrip() = runBlocking {
        val dir = Files.createTempDirectory("nimbus-core").toFile()
        val player = FakePlayer()
        val secrets = object : NativeSecrets {
            val m = java.util.concurrent.ConcurrentHashMap<String, String>()
            override fun get(key: String): String? = m[key]
            override fun set(key: String, value: String): Boolean { m[key] = value; return true }
            override fun delete(key: String) { m.remove(key) }
        }
        val core = Core(dir.absolutePath, player, secrets, "JVM test", engine = "libmpv")
        val sync = core.syncStatus()
        assertTrue(sync.available && !sync.signedIn)
        assertEquals("JVM test", sync.deviceName)

        // Loopback add-ons need approval first, and the error carries the host.
        val manifest = "$base/stremio/manifest.json"
        val err = runCatching { core.preview(manifest) }.exceptionOrNull() as AppException
        assertEquals("localNeedsApproval", err.code)
        core.approveHost(err.host!!)
        val preview = core.preview(manifest)
        assertEquals("stremio", preview.manifest.protocol)
        core.install(manifest)
        assertEquals(1, core.providers().size)

        val home = core.home()
        assertEquals(3, home.rows.size)
        assertTrue(home.rows.any { r -> r.mediaType == "tv" && r.items.all { it.wide } })

        val search = core.search("signal")
        assertTrue(search.flatMap { it.items }.any { it.name == "Signal Garden" })

        val series = home.rows.first { it.mediaType == "series" }.items.first()
        val details = core.details(series.mediaType, series.id, series.providerId)
        assertTrue(details.details.videos.isNotEmpty())
        val ep = details.details.videos.first()

        val streams = core.streams(PlayableRef(series.mediaType, series.id, ep.id))
        val pick = streams.streams.first { it.playable }
        core.play(pick.id, fromStart = false)
        val prepared = player.calls.first { it.startsWith("prepare ") }.removePrefix("prepare ")
        val src = CoreJson.decodeFromString<MediaSourceJson>(prepared)
        assertTrue("expected loopback policy proxy URL, got ${src.url}", src.url.startsWith("http://127.0.0.1:") && src.url.contains("/s/"))
        assertTrue(src.subtitles.isNotEmpty())

        // What the Android player reports flows back out as typed events.
        val waiting = async(start = CoroutineStart.UNDISPATCHED) { withTimeout(5000) { core.events.first { it is CoreEvent.Position } } }
        core.reportPlayerEvent("""{"type":"position","positionMs":61000,"durationMs":90000}""")
        val ev = waiting.await() as CoreEvent.Position
        assertEquals(61000L, ev.positionMs)
        core.reportPlayerEvent("""{"type":"stateChanged","state":"paused"}""")
        val view = core.playerState()
        assertEquals(61000L, view.snapshot.positionMs)
        assertEquals(series.id, view.nowPlaying?.summary?.id)
        assertTrue(view.nowPlaying?.nextVideo != null)

        val s = core.settings()
        core.saveSettings(s.copy(preferredResolution = "720p", subtitleLanguages = listOf("en")))
        assertEquals("720p", core.settings().preferredResolution)

        // Local VobSub (.idx + .sub) and text subtitle files flow through the core to the native player.
        val idxBytes = "# VobSub index file, v7 (do not modify this line!)\nsize: 720x480\n".toByteArray()
        val subBytes = byteArrayOf(0x00, 0x00, 0x01, 0xBA.toByte(), 0x44, 0x00, 0x04, 0x00)
        core.addVobSub("Film (2024).idx", idxBytes, "Film (2024).sub", subBytes)
        val addedIdxPath = player.calls.last { it.startsWith("sub_file ") }.removePrefix("sub_file ")
        assertTrue("expected .idx path, got $addedIdxPath", addedIdxPath.endsWith(".idx"))
        val idxFile = File(addedIdxPath)
        val subFile = File(idxFile.parentFile, "${idxFile.nameWithoutExtension}.sub")
        assertTrue("expected sibling .sub file next to .idx", subFile.isFile)
        assertEquals(idxBytes.toList(), idxFile.readBytes().toList())
        assertEquals(subBytes.toList(), subFile.readBytes().toList())

        val badVobSub = runCatching { core.addVobSub("bad.idx", "nope".toByteArray(), "bad.sub", subBytes) }.exceptionOrNull()
        assertTrue(badVobSub is AppException)

        core.addSubtitleFile("Film.en.srt", "1\n00:00:01,000 --> 00:00:02,000\nHello\n".toByteArray())
        assertTrue(player.calls.last { it.startsWith("sub_file ") }.endsWith(".srt"))

        // The player names its engine, and pushes how the video is coping; the core reads those without asking it.
        assertEquals("libmpv", CoreJson.parseToJsonElement(core.raw("player_engine")).jsonObject["detail"]?.jsonPrimitive?.content)
        core.reportPlayerStats("""{"engine":"libmpv","hwdec":"mediacodec","videoCodec":"hevc","width":3840,"height":2160,"droppedFrames":2}""")
        assertTrue(core.diagnosticReport().text.contains("hevc"))

        // Switching source mid-playback opens the other one where the first left off.
        core.play(pick.id, fromStart = false, startMs = 61_000L)
        val swapped = CoreJson.decodeFromString<MediaSourceJson>(player.calls.last { it.startsWith("prepare ") }.removePrefix("prepare "))
        assertEquals(61_000L, swapped.startMs)

        core.stop()
        assertTrue(player.calls.contains("stop"))
        core.shutdown()
        dir.deleteRecursively()
        Unit
    }
}

class CoreEventDecodingTest {
    @Test
    fun decodesCoreEvents() {
        assertEquals(CoreEvent.State("playing"), Core.decodeEvent("""{"kind":"player","event":{"type":"stateChanged","state":"playing"}}"""))
        assertEquals(CoreEvent.LibraryChanged, Core.decodeEvent("""{"kind":"libraryChanged"}"""))
        assertEquals(null, Core.decodeEvent("not json"))
        assertEquals(CoreEvent.SyncChanged, Core.decodeEvent("""{"kind":"syncChanged"}"""))
        assertEquals(CoreEvent.SettingsChanged, Core.decodeEvent("""{"kind":"settingsChanged"}"""))
        assertEquals(CoreEvent.ProfileChanged, Core.decodeEvent("""{"kind":"profileChanged"}"""))
    }

    @Test
    fun decodesProfiles() {
        val v = CoreJson.decodeFromString<ProfilesView>(
            """{"profiles":[{"id":"default","name":"Main","color":"#53D9FF","hasPin":false,"isDefault":true},{"id":"a1b2c3d4","name":"Kid","color":"#FF8FA3","hasPin":true,"isDefault":false}],"activeId":"default","needsChoice":true,"askAtLaunch":true}""",
        )
        assertEquals(2, v.profiles.size)
        assertTrue(v.needsChoice)
        assertTrue(v.profiles[1].hasPin && !v.profiles[1].isDefault)
    }
}

class CrashRedactionTest {
    @Test
    fun stackTracesLoseUrlsAndTokens() {
        val raw = "java.io.IOException: GET https://addon.example/eyJ0b2tlbiI6InNlY3JldCJ9/x.json?api_key=abc123 failed " +
            "Authorization: Bearer eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ1In0.c2lnbmF0dXJl refresh_token=rt-12345"
        val r = CrashReports.redact(raw)
        for (secret in listOf("eyJ0b2tlbi", "abc123", "c2lnbmF0dXJl", "rt-12345")) assertTrue("$secret leaked: $r", !r.contains(secret))
        assertTrue(r.contains("https://addon.example/"))
    }
}

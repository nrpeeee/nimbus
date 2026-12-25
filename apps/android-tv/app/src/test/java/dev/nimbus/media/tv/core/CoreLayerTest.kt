package dev.nimbus.media.tv.core

import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress

class CoreLayerTest {

    @Test
    fun artworkGuardBlocksPrivateIpv6MappingsAndMetadata() {
        ArtworkGuard.setApproved(emptyList())

        // Public IPv4 & IPv6 allowed
        assertTrue(ArtworkGuard.allowed("image.tmdb.org", InetAddress.getByName("104.16.61.155")))
        assertTrue(ArtworkGuard.allowed("image.tmdb.org", InetAddress.getByName("2606:4700::6810:3d9b")))

        // Cloud metadata (IPv4, IPv4-mapped IPv6 hex, NAT64, AWS IPv6) always blocked
        val metadataAddrs = listOf(
            "169.254.169.254",
            "::ffff:169.254.169.254",
            "::ffff:a9fe:a9fe",
            "64:ff9b::169.254.169.254",
            "fd00:ec2::254",
        )
        for (ip in metadataAddrs) {
            assertFalse("expected metadata blocked: $ip", ArtworkGuard.allowed("169.254.169.254", InetAddress.getByName(ip)))
        }

        // Loopback, RFC1918, CGNAT, 6to4, and IPv4-mapped hex forms blocked by default
        val privateAddrs = listOf(
            "127.0.0.1",
            "::1",
            "::ffff:7f00:1",
            "10.0.0.5",
            "172.16.10.1",
            "192.168.1.50",
            "100.64.0.1",
            "::ffff:c0a8:132",
            "64:ff9b::10.0.0.1",
            "2002:7f00:1::",
        )
        for (ip in privateAddrs) {
            assertFalse("expected private blocked: $ip", ArtworkGuard.allowed("local.test", InetAddress.getByName(ip)))
        }

        // Explicit host approval allows LAN host (including trailing dot / port normalization), still blocks metadata
        ArtworkGuard.setApproved(listOf("Nas.Local.:8096"))
        assertTrue(ArtworkGuard.allowed("nas.local.", InetAddress.getByName("192.168.1.50")))
        assertFalse(ArtworkGuard.allowed("nas.local", InetAddress.getByName("::ffff:a9fe:a9fe")))
        ArtworkGuard.setApproved(listOf("fd.local"))
        assertFalse(ArtworkGuard.allowed("fd.local", InetAddress.getByName("fd00:ec2::254")))
        ArtworkGuard.setApproved(emptyList())
    }

    @Test
    fun approvingAnIpv6HostCoversThatAddressOnly() {
        val chosen = InetAddress.getByName("fd12:3456::1")
        val neighbour = InetAddress.getByName("fd12:ffff::2")
        for (entry in listOf("[fd12:3456::1]", "[FD12:3456:0:0::1]:8096", "fd12:3456::1")) {
            ArtworkGuard.setApproved(listOf(entry))
            assertTrue(entry, ArtworkGuard.allowed("[fd12:3456::1]", chosen))
            assertFalse(entry, ArtworkGuard.allowed("[fd12:ffff::2]", neighbour))
        }
        ArtworkGuard.setApproved(emptyList())
    }

    @Test
    fun coreDecodeEventHandlesValidAndMalformedPayloads() {
        assertEquals(CoreEvent.LibraryChanged, Core.decodeEvent("""{"kind":"libraryChanged"}"""))
        assertEquals(
            CoreEvent.Position(12_000L, 90_000L),
            Core.decodeEvent("""{"kind":"player","event":{"type":"position","positionMs":12000,"durationMs":90000}}"""),
        )
        assertEquals(
            CoreEvent.SwarmStats(18, 64, 4_500_000L),
            Core.decodeEvent("""{"kind":"player","event":{"type":"swarmStats","connectedPeers":18,"seenPeers":64,"bytesPerSec":4500000}}"""),
        )
        val q = CoreJson.decodeFromString<QualityInfo>("""{"resolution":"1080p","seeders":142,"cacheStatus":"cached"}""")
        assertEquals(142, q.seeders)
        assertEquals("cached", q.cacheStatus)
        assertEquals(
            CoreEvent.Notice("Switched to software decoding"),
            Core.decodeEvent("""{"kind":"notice","message":"Switched to software decoding"}"""),
        )

        // Malformed or blank payloads return null instead of throwing NPE / SerializationException
        assertNull(Core.decodeEvent("""{"kind":"notice","message":"   "}"""))
        assertNull(Core.decodeEvent("""{"kind":"player"}"""))
        assertNull(Core.decodeEvent("""{"kind":"player","event":null}"""))
        assertNull(Core.decodeEvent("""{"kind":"player","event":"not-an-object"}"""))
        assertNull(Core.decodeEvent("not json"))
    }

    @Test
    fun playerEventsCarryTheSessionOfTheirSource() {
        val source = CoreJson.decodeFromString<MediaSourceJson>("""{"url":"https://cdn.test/a.mp4","session":7}""")
        val event = buildJsonObject { put("type", "position"); put("positionMs", 1) }
        assertEquals("""{"type":"position","positionMs":1,"session":7}""", source.tag(event).toString())
    }

    @Test
    fun crashReportsRedactsUrlsTokensHeadersAndHomePaths() {
        val raw = """
            Failed GET https://user:pass@addon.example.com:8443/stream/movie.mkv?token=secret123
            Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload123.sig456
            refresh_token="supersecretvalue"
            at /Users/Jane Doe/StudioProjects/nimbus/Core.kt:42
            at C:\Users\Jane Doe\AppData\Local\nimbus\crash.txt
        """.trimIndent()

        val redacted = CrashReports.redact(raw)

        assertFalse(redacted.contains("user:pass"))
        assertFalse(redacted.contains("secret123"))
        assertFalse(redacted.contains("eyJhbGci"))
        assertFalse(redacted.contains("supersecretvalue"))
        assertFalse(redacted.contains("Jane Doe"))
        assertTrue(redacted.contains("https://addon.example.com:8443/…"))
        assertFalse(redacted.contains("payload123"))
        assertTrue(redacted.contains("<redacted>"))
        assertTrue(redacted.contains("~"))
    }
}
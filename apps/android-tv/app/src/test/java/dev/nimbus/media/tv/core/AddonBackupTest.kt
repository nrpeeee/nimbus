package dev.nimbus.media.tv.core

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class AddonBackupTest {
    private fun provider(url: String, enabled: Boolean = true) = ProviderInfo(
        manifest = ProviderManifest(
            id = url.hashCode().toString(),
            version = "1",
            name = "Test",
            protocol = "stremio",
        ),
        manifestUrl = url,
        enabled = enabled,
    )

    @Test
    fun roundTripsTheDesktopFormat() {
        val providers = listOf(provider("https://a.example/manifest.json"), provider("https://b.example/manifest.json", false))
        val backup = AddonBackup.build(providers)
        assertTrue(backup.contains("nimbus-addons"))
        val entries = AddonBackup.parse(backup).getOrThrow()
        assertEquals(2, entries.size)
        assertEquals(providers[0].manifestUrl, entries[0].url)
        assertTrue(entries[0].enabled)
        assertEquals(false, entries[1].enabled)
    }

    @Test
    fun acceptsPlainLinesAndDropsDuplicates() {
        val entries = AddonBackup.parse("https://a.example/manifest.json\nhttps://a.example/manifest.json\nstremio://b.example/manifest.json").getOrThrow()
        assertEquals(listOf("https://a.example/manifest.json", "stremio://b.example/manifest.json"), entries.map { it.url })
    }

    @Test
    fun rejectsMalformedOrEmptyBackups() {
        assertTrue(AddonBackup.parse("").isFailure)
        assertTrue(AddonBackup.parse("{").isFailure)
        assertTrue(AddonBackup.parse("{\"format\":\"other\",\"addons\":[]}").isFailure)
        assertTrue(AddonBackup.parse("not a url").isFailure)
    }
}
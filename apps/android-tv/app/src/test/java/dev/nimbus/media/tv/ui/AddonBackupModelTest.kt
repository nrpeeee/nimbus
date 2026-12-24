package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.ui.screens.backupCountLabel
import dev.nimbus.media.tv.ui.screens.formatRestoreMessage
import dev.nimbus.media.tv.ui.screens.hostOf
import dev.nimbus.media.tv.ui.screens.normalizeManifestUrl
import org.junit.Assert.assertEquals
import org.junit.Test

class AddonBackupModelTest {
    @Test
    fun backupCountLabelHandlesSingularPluralAndEmpty() {
        assertEquals("No extensions are installed yet.", backupCountLabel(0))
        assertEquals("1 extension, in priority order.", backupCountLabel(1))
        assertEquals("3 extensions, in priority order.", backupCountLabel(3))
    }

    @Test
    fun formatRestoreMessageSummarizesSuccessEmptyAndPartialFailure() {
        assertEquals("That backup has no extensions.", formatRestoreMessage(0, 0, emptyList()))
        assertEquals("Restored 1 extension.", formatRestoreMessage(1, 1, emptyList()))
        assertEquals("Restored 3 extensions.", formatRestoreMessage(3, 3, emptyList()))
        assertEquals(
            "Restored 2; 1 failed. bad.test: offline",
            formatRestoreMessage(3, 2, listOf("bad.test: offline")),
        )
    }

    @Test
    fun hostOfHandlesHttpHttpsStremioAndMalformedUrls() {
        assertEquals("addon.example", hostOf("https://addon.example/manifest.json"))
        assertEquals("addon.example", hostOf("stremio://addon.example/manifest.json"))
        assertEquals("addon.example", hostOf("STREMIO://addon.example/manifest.json"))
        assertEquals("Extension", hostOf("not a url"))
    }

    @Test
    fun normalizeManifestUrlIgnoresSchemeCaseAndWhitespace() {
        assertEquals(
            normalizeManifestUrl("  https://Addon.Example/manifest.json "),
            normalizeManifestUrl("stremio://addon.example/manifest.json"),
        )
        assertEquals(
            normalizeManifestUrl("http://127.0.0.1:7000/manifest.json"),
            normalizeManifestUrl("stremio://127.0.0.1:7000/manifest.json"),
        )
    }
}

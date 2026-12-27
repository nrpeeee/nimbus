package dev.nimbus.media.tv.ui

import dev.nimbus.media.tv.ui.screens.vaultPassphraseAllowed
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class VaultPassphraseTest {
    @Test
    fun newVaultsNeedTwelveCharacters() {
        assertFalse(vaultPassphraseAllowed(false, "  elevenchars  "))
        assertTrue(vaultPassphraseAllowed(false, "twelve-chars"))
        assertTrue(vaultPassphraseAllowed(true, "short"))
        assertFalse(vaultPassphraseAllowed(true, "  "))
    }
}

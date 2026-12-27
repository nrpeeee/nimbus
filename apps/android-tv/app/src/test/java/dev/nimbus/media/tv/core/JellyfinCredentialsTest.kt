package dev.nimbus.media.tv.core

import kotlinx.serialization.encodeToString
import org.junit.Assert.assertTrue
import org.junit.Test

class JellyfinCredentialsTest {
    @Test
    fun anUnencryptedAddressIsOnlyUsedWhenAgreedTo() {
        val asked = JellyfinCredentials("http://jellyfin.example.com", username = "alice", password = "secret")
        assertTrue(CoreJson.encodeToString(asked).contains(""""allowUnencrypted":false"""))
        assertTrue(CoreJson.encodeToString(asked.copy(allowUnencrypted = true)).contains(""""allowUnencrypted":true"""))
    }
}

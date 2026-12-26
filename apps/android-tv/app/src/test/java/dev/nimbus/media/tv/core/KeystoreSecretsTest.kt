package dev.nimbus.media.tv.core

import android.content.Context
import android.security.keystore.KeyPermanentlyInvalidatedException
import androidx.test.core.app.ApplicationProvider
import dev.nimbus.ffi.SecretsException
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import java.security.GeneralSecurityException
import java.security.ProviderException
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey

@RunWith(RobolectricTestRunner::class)
@Config(sdk = [34])
class KeystoreSecretsTest {
    private class FakeKeys : KeystoreSecrets.Keys {
        var key: SecretKey? = null
        var failure: Exception? = null
        var created = 0

        override fun existing(): SecretKey? {
            failure?.let { throw it }
            return key
        }

        override fun create(): SecretKey {
            created++
            return KeyGenerator.getInstance("AES").apply { init(256) }.generateKey().also { key = it }
        }
    }

    private val prefs = ApplicationProvider.getApplicationContext<Context>().getSharedPreferences("secrets-test", Context.MODE_PRIVATE)
    private val keys = FakeKeys()
    private val secrets = KeystoreSecrets(prefs, keys)

    @Test
    fun aPassingKeystoreFailureKeepsTheSecretAndItsKey() {
        assertTrue(secrets.set("k", "token"))
        keys.failure = ProviderException("keystore daemon restarting")
        assertThrows(SecretsException::class.java) { secrets.get("k") }
        keys.failure = null
        assertEquals("token", secrets.get("k"))
        assertEquals(1, keys.created)
    }

    @Test
    fun transientGeneralSecurityExceptionOnNewKeyDoesNotRegenerateSharedAliasOrWipeOtherSecrets() {
        assertTrue(secrets.set("sync.refresh", "sync-token-1"))
        assertEquals(1, keys.created)

        // Writing a DIFFERENT key while prefs already holds sync.refresh must NOT replace the shared alias.
        keys.failure = GeneralSecurityException("transient keystore glitch")
        assertFalse(secrets.set("provider.secret.jellyfin", "jf-token-2"))
        assertEquals(1, keys.created)

        keys.failure = null
        assertEquals("sync-token-1", secrets.get("sync.refresh"))
        assertNull(secrets.get("provider.secret.jellyfin"))
    }

    @Test
    fun deleteCommitsSynchronously() {
        assertTrue(secrets.set("k", "token"))
        secrets.delete("k")
        assertFalse(prefs.contains("k"))
        assertNull(secrets.get("k"))
    }

    @Test
    fun aSecretThatCanNeverBeReadIsDropped() {
        assertTrue(secrets.set("k", "token"))
        keys.failure = KeyPermanentlyInvalidatedException()
        assertNull(secrets.get("k"))
        assertTrue(!prefs.contains("k"))

        keys.failure = null
        assertTrue(secrets.set("k", "token"))
        keys.key = null // restored to another device
        assertNull(secrets.get("k"))

        assertTrue(secrets.set("k", "token"))
        keys.create() // a different key
        assertNull(secrets.get("k"))
    }
}

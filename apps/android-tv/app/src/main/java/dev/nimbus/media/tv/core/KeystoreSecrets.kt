package dev.nimbus.media.tv.core

import android.content.Context
import android.content.SharedPreferences
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyPermanentlyInvalidatedException
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import dev.nimbus.ffi.NativeSecrets
import dev.nimbus.ffi.SecretsException
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.KeyStoreException
import javax.crypto.AEADBadTagException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Secrets (the sync refresh token) encrypted with an AES-256-GCM key that
 * lives in the Android Keystore and never leaves it; only the ciphertext is
 * written to the app's private preferences. Uninstalling the app removes both.
 *
 * The keystore can fail for a moment (busy after boot, a system service
 * restarting). A secret is only given up when it can never be read again.
 */
class KeystoreSecrets internal constructor(private val prefs: SharedPreferences, private val keys: Keys) : NativeSecrets {
    constructor(context: Context) : this(context.getSharedPreferences("nimbus-secrets", Context.MODE_PRIVATE), AndroidKeys)

    internal interface Keys {
        /** The stored key, or null if there is none. Throws if the keystore can't say. */
        fun existing(): SecretKey?

        /** A new key, replacing any old one. */
        fun create(): SecretKey
    }

    private object AndroidKeys : Keys {
        override fun existing(): SecretKey? {
            val ks = KeyStore.getInstance(KEYSTORE).apply { load(null) }
            if (!ks.containsAlias(ALIAS)) return null
            return ks.getKey(ALIAS, null) as? SecretKey ?: throw KeyStoreException("the key can't be loaded")
        }

        override fun create(): SecretKey {
            val gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, KEYSTORE)
            gen.init(
                KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build(),
            )
            return gen.generateKey()
        }
    }

    @Synchronized
    override fun get(key: String): String? {
        val stored = prefs.getString(key, null) ?: return null
        val bytes = runCatching { Base64.decode(stored, Base64.NO_WRAP) }.getOrNull()
        if (bytes == null || bytes.size <= IV_LEN) return forget(key, "damaged")
        return try {
            // No key: e.g. restored from a backup to another device.
            val secretKey = keys.existing() ?: return forget(key, "its key is gone")
            val cipher = Cipher.getInstance(TRANSFORM)
            cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(128, bytes, 0, IV_LEN))
            String(cipher.doFinal(bytes, IV_LEN, bytes.size - IV_LEN), Charsets.UTF_8)
        } catch (_: KeyPermanentlyInvalidatedException) {
            forget(key, "its key was invalidated")
        } catch (_: AEADBadTagException) {
            forget(key, "it was encrypted with another key")
        } catch (e: Exception) {
            Log.w("Nimbus", "the keystore can't be read just now", e)
            throw SecretsException.Unavailable(e.javaClass.simpleName)
        }
    }

    private fun forget(key: String, why: String): String? {
        Log.w("Nimbus", "stored secret unreadable: $why")
        prefs.edit().remove(key).commit()
        return null
    }

    @Synchronized
    override fun set(key: String, value: String): Boolean = try {
        val cipher = Cipher.getInstance(TRANSFORM)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, keys.existing() ?: keys.create())
        } catch (e: GeneralSecurityException) {
            // Replacing the shared alias invalidates every other secret in prefs, so only regenerate on a
            // non-invalidation error when no secrets are stored yet.
            if (e !is KeyPermanentlyInvalidatedException && prefs.all.isNotEmpty()) throw e
            cipher.init(Cipher.ENCRYPT_MODE, keys.create())
        }
        val out = cipher.iv + cipher.doFinal(value.toByteArray(Charsets.UTF_8))
        prefs.edit().putString(key, Base64.encodeToString(out, Base64.NO_WRAP)).commit()
    } catch (e: Exception) {
        Log.e("Nimbus", "could not store secret", e)
        false
    }

    @Synchronized
    override fun delete(key: String) {
        prefs.edit().remove(key).commit()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "nimbus-sync"
        const val TRANSFORM = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
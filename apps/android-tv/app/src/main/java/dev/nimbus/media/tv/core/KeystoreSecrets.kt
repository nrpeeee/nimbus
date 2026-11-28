package dev.nimbus.media.tv.core

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import android.util.Log
import dev.nimbus.ffi.NativeSecrets
import java.security.GeneralSecurityException
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Secrets (the sync refresh token) encrypted with an AES-256-GCM key that
 * lives in the Android Keystore and never leaves it; only the ciphertext is
 * written to the app's private preferences. Uninstalling the app removes both.
 */
class KeystoreSecrets(context: Context) : NativeSecrets {
    private val prefs = context.getSharedPreferences("nimbus-secrets", Context.MODE_PRIVATE)

    private fun loadKeyStore(): KeyStore = KeyStore.getInstance(KEYSTORE).apply { load(null) }

    private fun generateKey(): SecretKey {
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

    private fun key(resetIfCorrupt: Boolean = false): SecretKey {
        val ks = loadKeyStore()
        if (!resetIfCorrupt) {
            (runCatching { ks.getKey(ALIAS, null) }.getOrNull() as? SecretKey)?.let { return it }
        }
        runCatching { if (ks.containsAlias(ALIAS)) ks.deleteEntry(ALIAS) }
        return generateKey()
    }

    @Synchronized
    override fun get(key: String): String? {
        val stored = prefs.getString(key, null) ?: return null
        return try {
            val bytes = Base64.decode(stored, Base64.NO_WRAP)
            if (bytes.size <= IV_LEN) throw GeneralSecurityException("ciphertext too short")
            val cipher = Cipher.getInstance(TRANSFORM)
            cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, bytes, 0, IV_LEN))
            String(cipher.doFinal(bytes, IV_LEN, bytes.size - IV_LEN), Charsets.UTF_8)
        } catch (e: Exception) {
            // Key lost or invalidated (e.g. restored from a backup to another device): treat as signed out.
            Log.w("Nimbus", "stored secret unreadable", e)
            prefs.edit().remove(key).apply()
            null
        }
    }

    @Synchronized
    override fun set(key: String, value: String): Boolean = try {
        val cipher = Cipher.getInstance(TRANSFORM)
        try {
            cipher.init(Cipher.ENCRYPT_MODE, key())
        } catch (_: GeneralSecurityException) {
            // Regenerate the keystore entry if a prior key was permanently invalidated.
            cipher.init(Cipher.ENCRYPT_MODE, key(resetIfCorrupt = true))
        }
        val out = cipher.iv + cipher.doFinal(value.toByteArray(Charsets.UTF_8))
        prefs.edit().putString(key, Base64.encodeToString(out, Base64.NO_WRAP)).commit()
    } catch (e: Exception) {
        Log.e("Nimbus", "could not store secret", e)
        false
    }

    @Synchronized
    override fun delete(key: String) {
        prefs.edit().remove(key).apply()
    }

    private companion object {
        const val KEYSTORE = "AndroidKeyStore"
        const val ALIAS = "nimbus-sync"
        const val TRANSFORM = "AES/GCM/NoPadding"
        const val IV_LEN = 12
    }
}
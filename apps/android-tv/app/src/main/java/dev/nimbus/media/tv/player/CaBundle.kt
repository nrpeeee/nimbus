package dev.nimbus.media.tv.player

import android.content.Context
import android.util.Base64
import java.io.File
import java.security.KeyStore
import java.security.cert.X509Certificate

/**
 * libmpv's TLS (mbedTLS) can't read Android's certificate store, so it needs a
 * single PEM file. This writes one from the device's own *system* trust store
 * (the same roots the rest of the app trusts; user-installed CAs are left out).
 * It's rebuilt weekly so OS updates to the roots are picked up.
 */
object CaBundle {
    private const val MAX_AGE_MS = 7L * 24 * 60 * 60 * 1000

    @Synchronized
    fun file(context: Context): File? = try {
        val dir = context.filesDir
        val out = File(dir, "cacert.pem")
        if (out.isFile && out.length() > 0 && System.currentTimeMillis() - out.lastModified() < MAX_AGE_MS) {
            out
        } else {
            val ks = KeyStore.getInstance("AndroidCAStore").apply { load(null) }
            val pem = StringBuilder()
            for (alias in ks.aliases()) {
                if (!alias.startsWith("system:")) continue
                val cert = ks.getCertificate(alias) as? X509Certificate ?: continue
                pem.append("-----BEGIN CERTIFICATE-----\n")
                Base64.encodeToString(cert.encoded, Base64.NO_WRAP).chunked(64).forEach { pem.append(it).append('\n') }
                pem.append("-----END CERTIFICATE-----\n")
            }
            if (pem.isEmpty()) {
                null
            } else {
                val tmp = File.createTempFile("cacert-", ".tmp", dir)
                try {
                    tmp.writeText(pem.toString())
                    if (!tmp.renameTo(out)) out.writeText(pem.toString())
                } finally {
                    tmp.delete()
                }
                out.takeIf { it.isFile && it.length() > 0 }
            }
        }
    } catch (_: Exception) {
        null
    }
}

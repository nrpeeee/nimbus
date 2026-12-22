package dev.nimbus.media.tv.core

import okhttp3.Dns
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Response
import java.io.IOException
import java.net.Inet4Address
import java.net.InetAddress
import java.net.UnknownHostException

/**
 * The network policy for artwork. Posters, logos and backdrops are fetched by Coil, not by the core's
 * `SafeHttpClient`, so an add-on could otherwise point them at the TV's own loopback, the home network, or a cloud
 * metadata address. This client refuses those unless the user approved that host (the same list the core uses);
 * metadata addresses are refused even then. Redirects are followed by OkHttp, and every hop passes through here.
 */
object ArtworkGuard {
    /** Hosts the user approved for local-network add-ons, lowercase, without ports. Updated from the core. */
    @Volatile
    var approvedHosts: Set<String> = emptySet()

    fun normalizeHost(raw: String): String {
        val s = raw.trim().lowercase()
        // A port follows the brackets, or the only colon; any other colon is part of an IPv6 address.
        val host = when {
            s.startsWith("[") -> s.removePrefix("[").substringBefore("]")
            s.count { it == ':' } == 1 -> s.substringBefore(":")
            else -> s
        }.trimEnd('.')
        // One address has many spellings, so compare the address it stands for. Parsing a literal needs no lookup.
        if (!IPV6.matches(host)) return host
        return runCatching { InetAddress.getByName(host).hostAddress }.getOrNull() ?: host
    }

    private val IPV6 = Regex("""[0-9a-f.]*:[0-9a-f.]*:[0-9a-f:.]*""")

    fun setApproved(entries: List<String>) {
        approvedHosts = entries.map(::normalizeHost).filter { it.isNotEmpty() }.toSet()
    }

    val client: OkHttpClient by lazy {
        OkHttpClient.Builder()
            .dns(GuardedDns)
            // A network interceptor runs for every redirect hop, and sees hosts that are IP literals (which skip DNS).
            .addNetworkInterceptor(LiteralHostCheck)
            .build()
    }

    /** Extract embedded IPv4 bytes from IPv4-mapped (`::ffff:0:0/96`), IPv4-compatible (`::/96`), or NAT64 (`64:ff9b::/96`) IPv6 addresses. */
    private fun embeddedIpv4(b: ByteArray): ByteArray? {
        if (b.size != 16) return null
        val isV4Mapped = b.slice(0..9).all { it == 0.toByte() } && b[10] == 0xff.toByte() && b[11] == 0xff.toByte()
        val isV4Compat = b.slice(0..11).all { it == 0.toByte() } && !(b[12] == 0.toByte() && b[13] == 0.toByte() && b[14] == 0.toByte() && (b[15] == 0.toByte() || b[15] == 1.toByte()))
        val isNat64 = b[0] == 0x00.toByte() && b[1] == 0x64.toByte() && b[2] == 0xff.toByte() && b[3] == 0x9b.toByte() && b.slice(4..11).all { it == 0.toByte() }
        return if (isV4Mapped || isV4Compat || isNat64) b.copyOfRange(12, 16) else null
    }

    private fun isMetadata(a: InetAddress): Boolean {
        val b = a.address
        val v4 = if (a is Inet4Address) b else embeddedIpv4(b)
        if (v4 != null) {
            return v4[0] == 169.toByte() && v4[1] == 254.toByte() && v4[2] == 169.toByte() && v4[3] == 254.toByte()
        }
        // fd00:ec2::254, the IPv6 form of the same service
        return b.size == 16 && b[0] == 0xfd.toByte() && b[1] == 0x00.toByte() && b[2] == 0x0e.toByte() && b[3] == 0xc2.toByte() &&
            b.slice(4..13).all { it == 0.toByte() } && b[14] == 0x02.toByte() && b[15] == 0x54.toByte()
    }

    private fun isPublic(a: InetAddress): Boolean {
        if (a.isAnyLocalAddress || a.isLoopbackAddress || a.isLinkLocalAddress || a.isSiteLocalAddress || a.isMulticastAddress) return false
        val b = a.address
        val v4 = if (a is Inet4Address) b else embeddedIpv4(b)
        if (v4 != null) {
            val first = v4[0].toInt() and 0xFF
            val second = v4[1].toInt() and 0xFF
            // 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10 (CGNAT), 127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 224.0.0.0/4+
            if (first == 0 || first == 10 || first == 127 || first >= 224) return false
            if (first == 100 && (second and 0xC0) == 0x40) return false
            if (first == 169 && second == 254) return false
            if (first == 172 && (second and 0xF0) == 0x10) return false
            if (first == 192 && second == 168) return false
            return true
        }
        // fc00::/7 (unique local) and 2002::/16 (6to4 tunneling)
        if (b.size == 16 && ((b[0].toInt() and 0xFE) == 0xFC || (b[0] == 0x20.toByte() && b[1] == 0x02.toByte()))) return false
        return true
    }

    internal fun allowed(host: String, a: InetAddress): Boolean =
        !isMetadata(a) && (isPublic(a) || normalizeHost(host) in approvedHosts)

    private object GuardedDns : Dns {
        override fun lookup(hostname: String): List<InetAddress> {
            val ok = Dns.SYSTEM.lookup(hostname).filter { allowed(hostname, it) }
            if (ok.isEmpty()) throw UnknownHostException("artwork host not allowed: $hostname")
            return ok
        }
    }

    private object LiteralHostCheck : Interceptor {
        private val literal = Regex("""^(\d{1,3}(\.\d{1,3}){3}|\[?[0-9a-fA-F:]*:[0-9a-fA-F:.]*]?)$""")

        override fun intercept(chain: Interceptor.Chain): Response {
            val host = chain.request().url.host
            if (literal.matches(host)) {
                // A literal address needs no lookup, so this can't touch the network.
                val addr = runCatching { InetAddress.getByName(host.removePrefix("[").removeSuffix("]")) }.getOrNull()
                if (addr == null || !allowed(host, addr)) throw IOException("artwork host not allowed: $host")
            }
            return chain.proceed(chain.request())
        }
    }
}
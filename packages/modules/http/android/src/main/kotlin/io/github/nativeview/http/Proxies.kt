package io.github.nativeview.http

import io.github.nativeview.hybrid.HttpProxyConfig
import okhttp3.Credentials
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Interceptor
import okhttp3.OkHttpClient
import okhttp3.Response
import java.io.IOException
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ProxySelector
import java.net.SocketAddress
import java.net.URI
import java.net.UnknownHostException

/** The address of an HTTP proxy; `null` for SOCKS and direct connections. */
internal val Proxy.httpAddress: InetSocketAddress?
    get() = if (type() == Proxy.Type.HTTP) address() as? InetSocketAddress else null

/** Routes a session as its proxy setting says. Loopback hosts are never proxied. */
internal class Proxies private constructor(private val selector: ProxySelector?, val credential: Credential?) {
    fun configure(client: OkHttpClient.Builder) {
        if (selector == null) client.proxy(Proxy.NO_PROXY) else client.proxySelector(selector)
        client.addNetworkInterceptor(::authorizeForwarding)
    }

    /**
     * `Proxy-Authorization` concerns a proxy that forwards the request and nobody else. Only here is
     * the route known: the system may name several proxies, and a tunnel authenticates on its own.
     */
    private fun authorizeForwarding(chain: Interceptor.Chain): Response {
        val request = chain.request()
        val forwarded = !request.url.isHttps && chain.connection()?.route()?.proxy?.httpAddress != null
        val value = when {
            !forwarded -> null
            else -> request.header(HEADER) ?: credential?.let { Credentials.basic(it.username, it.password) }
        }
        val routed = request.newBuilder().removeHeader(HEADER)
        value?.let { routed.header(HEADER, it) }
        return chain.proceed(routed.build())
    }

    private abstract class Selector : ProxySelector() {
        abstract fun choose(uri: URI, host: String): List<Proxy>

        final override fun select(uri: URI): List<Proxy> {
            val host = uri.host.orEmpty().removeSurrounding("[", "]").trimEnd('.').lowercase()
            val local = RequestRules.isLoopback(host) || host.endsWith(".localhost")
            return if (local) DIRECT else choose(uri, host)
        }

        override fun connectFailed(uri: URI, address: SocketAddress, error: IOException) = Unit
    }

    /** Asks for the default each time, because Android replaces it when the network's settings change. */
    private object System : Selector() {
        override fun choose(uri: URI, host: String): List<Proxy> = getDefault()?.select(uri) ?: DIRECT

        override fun connectFailed(uri: URI, address: SocketAddress, error: IOException) {
            getDefault()?.connectFailed(uri, address, error)
        }
    }

    private class Manual(private val proxy: Proxy, private val bypass: List<BypassRule>) : Selector() {
        override fun choose(uri: URI, host: String): List<Proxy> {
            val port = if (uri.port != -1) uri.port else if (uri.scheme.equals("https", true)) 443 else 80
            return if (bypass.any { it.matches(host, port) }) DIRECT else listOf(proxy)
        }
    }

    companion object {
        private const val HEADER = "Proxy-Authorization"
        private val DIRECT = listOf(Proxy.NO_PROXY)
        private val explicitPort = Regex(""":\d+$""")

        fun of(config: HttpProxyConfig): Proxies = when (config) {
            HttpProxyConfig.System -> Proxies(System, null)
            HttpProxyConfig.Direct -> Proxies(null, null)
            is HttpProxyConfig.Manual -> manual(config)
        }

        /** Takes `http://`, `socks5://`, or a bare `host:port`, with optional userinfo. */
        private fun manual(config: HttpProxyConfig.Manual): Proxies {
            val raw = config.url.trim()
            val scheme = raw.substringBefore("://", "http")
            val type = when (scheme.lowercase()) {
                "http" -> Proxy.Type.HTTP
                "socks", "socks5", "socks5h" -> Proxy.Type.SOCKS
                else -> throw unsupported("proxy scheme '$scheme' is not supported")
            }
            val authority = raw.substringAfter("://").substringBefore('/').substringBefore('?').substringBefore('#')
            val url = "http://$authority".toHttpUrlOrNull() ?: throw invalid("invalid proxy URL")
            val credential = config.username?.let { Credential(it, config.password.orEmpty()) }
                ?: Credential(url.username, url.password).takeIf { '@' in authority }
            if (credential == null && config.password != null) throw invalid("a proxy password needs a username")
            if (credential != null) {
                // Java only takes SOCKS credentials from a process-wide authenticator.
                if (type == Proxy.Type.SOCKS) throw unsupported("SOCKS proxies with credentials are not supported")
                if (':' in credential.username) throw invalid("a proxy username must not contain ':'")
            }
            val port = if (type == Proxy.Type.SOCKS && !explicitPort.containsMatchIn(authority)) 1080 else url.port
            val proxy = Proxy(type, InetSocketAddress.createUnresolved(url.host, port))
            return Proxies(Manual(proxy, config.bypassHosts.mapNotNull(BypassRule::parse)), credential)
        }
    }
}

/** One entry of `bypass_hosts`, with the meaning `no_proxy` gives it. */
internal sealed interface BypassRule {
    fun matches(host: String, port: Int): Boolean

    private data object All : BypassRule {
        override fun matches(host: String, port: Int) = true
    }

    /** The addresses that share the first [prefix] bits with [address]. */
    private class Network(private val address: ByteArray, private val prefix: Int, private val port: Int?) : BypassRule {
        override fun matches(host: String, port: Int): Boolean {
            val other = address(host) ?: return false
            return other.size == address.size && (this.port ?: port) == port &&
                (0 until minOf(prefix, address.size * 8)).all { bit(other, it) == bit(address, it) }
        }

        private fun bit(bytes: ByteArray, index: Int) = bytes[index / 8].toInt() shr (7 - index % 8) and 1
    }

    /** A domain and everything below it. */
    private class Domain(private val name: String, private val port: Int?) : BypassRule {
        override fun matches(host: String, port: Int) =
            (this.port ?: port) == port && (host == name || host.endsWith(".$name"))
    }

    companion object {
        private val ipv4 = Regex("""\d{1,3}(\.\d{1,3}){3}""")
        private val ipv6 = Regex("""[0-9a-fA-F]*:[0-9a-fA-F]*:[0-9a-fA-F:.]*""")

        /** `null` for an entry that can never match. */
        fun parse(raw: String): BypassRule? {
            val entry = raw.trim().lowercase()
            if (entry == "*") return All
            address(entry)?.let { return Network(it, Int.MAX_VALUE, null) }
            val prefix = entry.substringAfter('/', "").toIntOrNull()?.takeIf { it >= 0 }
            if (prefix != null) return address(entry.substringBefore('/'))?.let { Network(it, prefix, null) }
            val name = entry.substringBeforeLast(':')
            val port = entry.substringAfterLast(':', "").takeIf { ':' in entry }?.let { it.toIntOrNull() ?: return null }
            address(name)?.let { return Network(it, Int.MAX_VALUE, port) }
            return name.trimStart('*').trim('.').takeIf { it.isNotEmpty() }?.let { Domain(it, port) }
        }

        /** The bytes of an address literal. Anything else is refused, because Java would look it up. */
        private fun address(text: String): ByteArray? {
            val literal = text.removeSurrounding("[", "]")
            if (!ipv4.matches(literal) && !ipv6.matches(literal)) return null
            return try {
                InetAddress.getByName(literal).address
            } catch (_: UnknownHostException) {
                null
            }
        }
    }
}

package io.github.nativeview.http

import io.github.nativeview.hybrid.HttpProxyConfig
import okhttp3.OkHttpClient
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Proxy
import java.net.ProxySelector
import java.net.SocketAddress
import java.net.URI
import java.net.URISyntaxException

/** Routes a session as its proxy setting says. */
internal class Proxies private constructor(private val selector: ProxySelector?, val credential: Credential?) {
    fun configure(client: OkHttpClient.Builder) {
        if (selector == null) client.proxy(Proxy.NO_PROXY) else client.proxySelector(selector)
    }

    /** True when `http://` requests to [host] pass a proxy whose credential is known up front. */
    fun authorizes(host: String) = credential != null && (selector as? Manual)?.bypasses(host) == false

    private class Manual(private val proxy: Proxy, private val bypass: List<String>) : ProxySelector() {
        override fun select(uri: URI): List<Proxy> =
            listOf(if (bypasses(uri.host.orEmpty())) Proxy.NO_PROXY else proxy)

        override fun connectFailed(uri: URI, address: SocketAddress, error: IOException) = Unit

        fun bypasses(host: String): Boolean {
            val name = host.removeSurrounding("[", "]").lowercase()
            return bypass.any { pattern ->
                if (pattern.startsWith('.')) name.endsWith(pattern) || name == pattern.drop(1) else name == pattern
            }
        }
    }

    companion object {
        fun of(config: HttpProxyConfig): Proxies = when (config) {
            HttpProxyConfig.System -> Proxies(ProxySelector.getDefault() ?: Direct, null)
            HttpProxyConfig.Direct -> Proxies(null, null)
            is HttpProxyConfig.Manual -> manual(config)
        }

        private fun manual(config: HttpProxyConfig.Manual): Proxies {
            val uri = try {
                URI(config.url.trim())
            } catch (e: URISyntaxException) {
                throw invalid("invalid proxy URL: ${e.message}")
            }
            val host = uri.host?.removeSurrounding("[", "]") ?: throw invalid("the proxy URL has no host")
            if (uri.userInfo != null) throw invalid("pass proxy credentials as username and password")
            val (type, standardPort) = when (uri.scheme?.lowercase()) {
                "http" -> Proxy.Type.HTTP to 8080
                "socks", "socks5", "socks5h" -> Proxy.Type.SOCKS to 1080
                else -> throw unsupported("proxy scheme '${uri.scheme}' is not supported")
            }
            val credential = config.username?.let { Credential(it, config.password.orEmpty()) }
            if (credential == null && config.password != null) throw invalid("a proxy password needs a username")
            // Java only takes SOCKS credentials from a process-wide authenticator.
            if (credential != null && type == Proxy.Type.SOCKS) throw unsupported("SOCKS proxies with credentials are not supported")
            val address = InetSocketAddress.createUnresolved(host, if (uri.port == -1) standardPort else uri.port)
            val bypass = config.bypassHosts.map { it.trim().removePrefix("*").removeSurrounding("[", "]").lowercase() }
            if (bypass.any { it.isEmpty() || '*' in it || '/' in it }) throw unsupported("bypass_hosts takes host names and .suffixes")
            return Proxies(Manual(Proxy(type, address), bypass), credential)
        }

        private object Direct : ProxySelector() {
            override fun select(uri: URI) = listOf(Proxy.NO_PROXY)

            override fun connectFailed(uri: URI, address: SocketAddress, error: IOException) = Unit
        }
    }
}

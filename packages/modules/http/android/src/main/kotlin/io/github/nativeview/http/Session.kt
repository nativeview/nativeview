package io.github.nativeview.http

import android.content.Context
import io.github.nativeview.host.WireCodec.ModStatus
import io.github.nativeview.hybrid.NvHttpPolicy
import io.github.nativeview.hybrid.HttpCacheConfig
import io.github.nativeview.hybrid.HttpCookieConfig
import io.github.nativeview.hybrid.HttpCookieMode
import io.github.nativeview.hybrid.HttpEngine
import io.github.nativeview.hybrid.HttpHeader
import io.github.nativeview.hybrid.HttpNetworkConstraints
import io.github.nativeview.hybrid.HttpProxyConfig
import io.github.nativeview.hybrid.HttpRedirectPolicy
import io.github.nativeview.hybrid.HttpSchemePolicy
import io.github.nativeview.hybrid.HttpSessionConfig
import io.github.nativeview.hybrid.HttpSsrfPolicy
import io.github.nativeview.hybrid.HttpTlsConfig
import io.github.nativeview.hybrid.HttpTlsVersion
import okhttp3.OkHttpClient
import okhttp3.Response
import okhttp3.Route
import java.io.File
import java.util.concurrent.ConcurrentHashMap

/** One isolated OkHttp client with its own connections, cookies, cache, and credentials. */
internal class Session(val id: Long, val config: HttpSessionConfig, private val context: Context) {
    val proxies = Proxies.of(config.proxy)
    val gate = NetworkGate(context, config.constraints)
    val cache = ResponseCache.of(config.cache)

    /** Credentials the app gave for a protection space, reused until a server rejects them. */
    val credentials = ConcurrentHashMap<String, Credential>()

    val client: OkHttpClient = OkHttpClient.Builder()
        .followRedirects(false)
        .followSslRedirects(false)
        .eventListenerFactory(Timeline.Factory)
        .dns(StoppableDns)
        .proxyAuthenticator { route: Route?, response: Response -> Exchange.current()?.authorizeTunnel(route, response) }
        .also(proxies::configure)
        .also { Trust.configure(it, config.tls, allowCleartext = config.schemePolicy != HttpSchemePolicy.HttpsOnly) }
        .build()

    /** Last, because opening them is what [close] has to undo. */
    val cookies = Cookies.of(config.cookies) { File(context.noBackupFilesDir, "nativeview-http/cookies") }

    private val live = LinkedHashSet<Stoppable>()
    private var closed = false

    /** Registers work the session ends when it closes; refuses it once closing has begun. */
    fun enter(work: Stoppable) = synchronized(live) {
        if (closed) throw notFound(id)
        live += work
    }

    fun leave(work: Stoppable) {
        synchronized(live) { live -= work }
    }

    fun close() {
        val running = synchronized(live) {
            closed = true
            live.toList().also { live.clear() }
        }
        running.forEach { it.stop() }
        cookies?.close()
        // Closing TLS sockets writes to the network, which the main thread must not do.
        Workers.unbounded.execute { client.connectionPool.evictAll() }
    }

    fun gate(override: HttpNetworkConstraints?) =
        if (override == null || override == config.constraints) gate else NetworkGate(context, override)

    companion object {
        fun notFound(id: Long) = failure(ModStatus.NOT_FOUND, "no HTTP session $id")

        /** Rejects what this engine cannot enforce, so no restriction is dropped silently. */
        fun validate(config: HttpSessionConfig) {
            if (config.engine != HttpEngine.Platform) throw unsupported("PlatformEngine only runs HttpEngine.Platform sessions")
            if (config.ssrfPolicy != HttpSsrfPolicy.AllowAll) throw unsupported("OkHttp cannot enforce an SSRF policy; use HardenedRust")
            if (config.backgroundSessionId?.isBlank() == true) throw invalid("background_session_id is blank")
            config.defaultHeaders.forEach(RequestRules::validate)
            config.userAgent?.let { RequestRules.validate(HttpHeader("User-Agent", it)) }
            val proxy = config.proxy
            val bindsSockets = config.constraints.let { !it.allowsCellular || !it.allowsExpensive || !it.allowsConstrained }
            if (bindsSockets && proxy is HttpProxyConfig.Manual && proxy.url.trim().startsWith("socks", true)) {
                throw unsupported("network constraints cannot be enforced through a SOCKS proxy")
            }
        }

        val standardConfig = HttpSessionConfig(
            engine = HttpEngine.Platform,
            ssrfPolicy = HttpSsrfPolicy.AllowAll,
            schemePolicy = HttpSchemePolicy.HttpAndHttps,
            tls = HttpTlsConfig(minVersion = HttpTlsVersion.Tls12, maxVersion = HttpTlsVersion.Tls13),
            proxy = HttpProxyConfig.System,
            cache = HttpCacheConfig(memoryCapacityBytes = 8L * 1024 * 1024),
            cookies = HttpCookieConfig(mode = HttpCookieMode.Ephemeral),
            constraints = HttpNetworkConstraints(
                allowsCellular = true,
                allowsExpensive = true,
                allowsConstrained = true,
                waitsForConnectivity = false,
            ),
            redirectPolicy = HttpRedirectPolicy.Follow(maxHops = NvHttpPolicy.MAX_REDIRECTS),
        )
    }
}

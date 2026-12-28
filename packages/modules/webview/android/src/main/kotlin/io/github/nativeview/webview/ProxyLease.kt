package io.github.nativeview.webview

import android.net.Uri
import android.os.Handler
import android.os.Looper
import android.webkit.HttpAuthHandler
import android.webkit.WebView
import androidx.webkit.ProxyConfig
import androidx.webkit.ProxyController
import androidx.webkit.WebViewCompat
import androidx.webkit.WebViewFeature
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.NvWebviewPolicy
import java.util.concurrent.Executor

internal interface ProxyAuthChallenge {
    fun useHttpAuthUsernamePassword(): Boolean
    fun proceed(username: String, password: String)
    fun cancel()
}

internal interface ProxyBackend {
    fun isProxyOverrideSupported(): Boolean
    fun isDocumentStartScriptSupported(): Boolean
    fun addDocumentStartJavaScript(view: WebView, script: String, allowedOriginRules: Set<String>)
    fun setProxyOverride(config: ProxyConfig, executor: Executor, listener: Runnable)
    fun clearProxyOverride(executor: Executor, listener: Runnable)
}

private object AndroidXProxyBackend : ProxyBackend {
    override fun isProxyOverrideSupported(): Boolean =
        WebViewFeature.isFeatureSupported(WebViewFeature.PROXY_OVERRIDE)

    override fun isDocumentStartScriptSupported(): Boolean =
        WebViewFeature.isFeatureSupported(WebViewFeature.DOCUMENT_START_SCRIPT)

    override fun addDocumentStartJavaScript(view: WebView, script: String, allowedOriginRules: Set<String>) {
        WebViewCompat.addDocumentStartJavaScript(view, script, allowedOriginRules)
    }

    override fun setProxyOverride(config: ProxyConfig, executor: Executor, listener: Runnable) {
        ProxyController.getInstance().setProxyOverride(config, executor, listener)
    }

    override fun clearProxyOverride(executor: Executor, listener: Runnable) {
        ProxyController.getInstance().clearProxyOverride(executor, listener)
    }
}

/** Main-thread ownership of AndroidX's process-wide override, including async clearing and host preemption. */
class ProxyLease private constructor(private val route: Uri?) {
    private var released = false
    private var ready = false
    private var installing = false
    private var consecutiveAuthFailures = 0
    private var waiting: (() -> Unit)? = null

    fun whenReady(load: () -> Unit) {
        if (ready && !released) load() else if (!released) waiting = load
    }

    fun canNavigate(): Boolean = ready && !released

    fun resetAuthAttempts() {
        consecutiveAuthFailures = 0
    }

    fun authenticate(handler: HttpAuthHandler, host: String?, realm: String?) {
        authenticateChallenge(
            object : ProxyAuthChallenge {
                override fun useHttpAuthUsernamePassword(): Boolean = handler.useHttpAuthUsernamePassword()
                override fun proceed(username: String, password: String) = handler.proceed(username, password)
                override fun cancel() = handler.cancel()
            },
            host,
            realm,
        )
    }

    internal fun authenticateChallenge(challenge: ProxyAuthChallenge, host: String?, realm: String?) {
        val login = route?.userInfo
        // A 401 on a remote origin never receives proxy credentials. Bound consecutive failed
        // challenges so a rejected/stale proxy credential cannot spin indefinitely.
        val retryRejected = consecutiveAuthFailures > 0 && !challenge.useHttpAuthUsernamePassword()
        if (canNavigate() && route != null && login != null && host == route.host &&
            realm == route.pathSegments.first() &&
            !retryRejected && consecutiveAuthFailures < MAX_PROXY_AUTH_ATTEMPTS
        ) {
            consecutiveAuthFailures++
            challenge.proceed(login.substringBefore(':'), login.substringAfter(':'))
        } else {
            challenge.cancel()
        }
    }

    fun release() {
        if (released) return
        released = true
        waiting = null
        if (count > 0) count--
        if (route != null) {
            activeGuestPreempt = null
            if (ready) {
                clear()
            } else if (installing) {
                // setProxyOverride is still in-flight; keep clearing=true so queued host sessions
                // wait until the in-flight install finishes and immediately calls clear().
                exclusive = false
                clearing = true
            } else {
                exclusive = false
            }
        }
    }

    private fun clear() {
        exclusive = false
        activeGuestPreempt = null
        clearing = true
        try {
            backend.clearProxyOverride(main) {
                clearing = false
                val pending = afterClear.toList()
                afterClear.clear()
                pending.forEach { it() }
            }
        } catch (_: RuntimeException) {
            clearing = false
            // Do not admit ordinary views under a stale process override.
            needsClear = true
        }
    }

    private fun install(view: WebView, uri: Uri) {
        view.settings.blockNetworkLoads = true
        val rules = ProxyConfig.Builder()
            .addProxyRule("http://127.0.0.1:" + uri.port)
            .removeImplicitRules().build()
        installing = true
        try {
            backend.setProxyOverride(rules, main) {
                installing = false
                ready = true
                if (released) {
                    clear()
                } else {
                    view.settings.blockNetworkLoads = false
                    val load = waiting
                    waiting = null
                    load?.invoke()
                }
            }
        } catch (failure: RuntimeException) {
            installing = false
            throw failure
        }
    }

    companion object {
        private const val MAX_PROXY_AUTH_ATTEMPTS = 4
        internal const val DISABLE_WEBRTC_JS =
            "(function(){'use strict';var g=globalThis;" +
                "['RTCPeerConnection','webkitRTCPeerConnection','mozRTCPeerConnection'," +
                "'RTCSessionDescription','RTCIceCandidate'].forEach(function(k){" +
                "try{Object.defineProperty(g,k,{value:undefined,writable:false,configurable:false});}" +
                "catch(_){try{delete g[k];}catch(__){}}});})();"

        internal var backend: ProxyBackend = AndroidXProxyBackend
        private var count = 0
        private var exclusive = false
        private var clearing = false
        private var needsClear = false
        private var activeGuestPreempt: (() -> Unit)? = null
        private val afterClear = mutableListOf<() -> Unit>()
        private val main = Executor { Handler(Looper.getMainLooper()).post(it) }

        internal fun resetForTest(testBackend: ProxyBackend = AndroidXProxyBackend) {
            backend = testBackend
            count = 0
            exclusive = false
            clearing = false
            needsClear = false
            activeGuestPreempt = null
            afterClear.clear()
        }

        fun parse(partition: String?, ephemeral: Boolean): Uri? {
            if (!ephemeral || partition == null || !partition.startsWith("http://")) return null
            val uri = Uri.parse(partition)
            val login = uri.userInfo
            if (partition.length > NvWebviewPolicy.WEBVIEW_MAX_DATA_PARTITION_BYTES ||
                uri.encodedQuery != null || uri.encodedFragment != null || uri.encodedUserInfo != login ||
                uri.encodedPath != uri.path || uri.pathSegments.size != 2 ||
                !UrlPolicy.isValidDataPartition(uri.pathSegments.first()) || uri.host != "127.0.0.1" ||
                uri.port !in 1..65535 || login == null || !login.contains(':') ||
                !UrlPolicy.isValidDataPartition(login.substringBefore(':')) ||
                !UrlPolicy.isValidDataPartition(login.substringAfter(':')) ||
                !UrlPolicy.isValidDataPartition(uri.lastPathSegment.orEmpty())
            ) throw DirectException(WireCodec.ModStatus.INVALID_ARG.code, "Invalid WebView proxy")
            return uri
        }

        fun acquire(
            view: WebView,
            route: Uri?,
            javascriptEnabled: Boolean = true,
            onPreempt: (() -> Unit)? = null,
            onDeferredFailure: ((String) -> Unit)? = null,
        ): ProxyLease {
            if (route == null && exclusive) {
                val preempt = activeGuestPreempt
                activeGuestPreempt = null
                preempt?.invoke()
            }
            if (exclusive || (route != null && count != 0)) {
                throw DirectException(WireCodec.ModStatus.PERMISSION_DENIED.code, "WebView proxy in use")
            }
            if (route != null) {
                if (!backend.isProxyOverrideSupported()) {
                    throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "WebView proxy unavailable")
                }
                if (javascriptEnabled && !backend.isDocumentStartScriptSupported()) {
                    throw DirectException(
                        WireCodec.ModStatus.UNSUPPORTED.code,
                        "WebView document-start script unavailable",
                    )
                }
            }
            val lease = ProxyLease(route)
            if (needsClear) {
                needsClear = false
                lease.clear()
                if (needsClear) {
                    throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "WebView proxy reset failed")
                }
            }
            val deferred = clearing
            if (route != null || deferred) view.settings.blockNetworkLoads = true
            if (route != null && javascriptEnabled) {
                backend.addDocumentStartJavaScript(view, DISABLE_WEBRTC_JS, setOf("*"))
            }
            val start = start@{
                if (lease.released) return@start
                if (route == null) {
                    lease.ready = true
                    if (deferred) view.settings.blockNetworkLoads = false
                    val load = lease.waiting
                    lease.waiting = null
                    load?.invoke()
                } else {
                    try {
                        lease.install(view, route)
                    } catch (failure: RuntimeException) {
                        exclusive = false
                        activeGuestPreempt = null
                        needsClear = true
                        lease.release()
                        throw failure
                    }
                }
            }
            exclusive = route != null
            if (route != null) activeGuestPreempt = onPreempt
            count++
            if (clearing) {
                afterClear.add {
                    try {
                        start()
                    } catch (failure: RuntimeException) {
                        lease.release()
                        onDeferredFailure?.invoke(failure.message ?: "WebView proxy installation failed")
                    }
                }
            } else {
                start()
            }
            return lease
        }
    }
}

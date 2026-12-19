package io.github.nativeview.router.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.RouteParam
import io.github.nativeview.hybrid.RoutePattern
import io.github.nativeview.hybrid.RouteSnapshot
import io.github.nativeview.hybrid.RouterClient
import io.github.nativeview.hybrid.RouterDirectConstants

/**
 * Minimal local wire [NvTransport] for standalone desktop JVM execution.
 * In Android apps, call `RouterModule.load()` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalRouterTransport : NvTransport {
    private val stack = ArrayList<String>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != RouterDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val r = WireCodec.Reader(request)
        val w = WireCodec.Writer()
        return when (methodId) {
            RouterDirectConstants.METHOD_CREATE_ROUTER -> {
                val n = r.readU32()
                repeat(n) { RoutePattern.decodeWire(r) }
                stack.clear()
                stack.add(r.readStr())
                w.putU64(1L)
                w.toByteArray()
            }
            RouterDirectConstants.METHOD_DESTROY_ROUTER -> ByteArray(0)
            RouterDirectConstants.METHOD_PUSH -> {
                r.readU64()
                val uri = r.readStr()
                stack.add(uri)
                RouteSnapshot(
                    uri = uri,
                    patternName = "issue",
                    title = "Issue",
                    params = listOf(RouteParam("id", "42")),
                    query = emptyList(),
                    fragment = null,
                    canGoBack = stack.size > 1,
                    canGoForward = false,
                    depth = stack.size,
                    activeModalUri = null,
                ).encodeWire(w)
                w.toByteArray()
            }
            RouterDirectConstants.METHOD_POP -> {
                if (stack.size > 1) stack.removeAt(stack.lastIndex)
                RouteSnapshot(
                    uri = stack.last(),
                    patternName = "home",
                    title = "Home",
                    params = emptyList(),
                    query = emptyList(),
                    fragment = null,
                    canGoBack = stack.size > 1,
                    canGoForward = true,
                    depth = stack.size,
                    activeModalUri = null,
                ).encodeWire(w)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown method")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

fun main() {
    NvServiceRegistry.setDefaultTransport(LocalRouterTransport())

    // #region quickstart
    RouterClient().use { router ->
        router.createRouter(
            listOf(
                RoutePattern("home", "/", "Home"),
                RoutePattern("issue", "/issues/:id", "Issue"),
            ),
            "/",
        ).use { handle ->
            val issue = router.push(handle, "/issues/42")
            check(issue.patternName == "issue" && issue.canGoBack)

            val back = router.pop(handle)
            check(back.uri == "/")
        }
    }
    // #endregion quickstart

    println("Kotlin RouterClient example passed")
}

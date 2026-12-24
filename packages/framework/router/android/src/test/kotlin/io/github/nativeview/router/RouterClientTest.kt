package io.github.nativeview.router

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DeepLinkConfig
import io.github.nativeview.hybrid.DeepLinkOriginKind
import io.github.nativeview.hybrid.GuardRule
import io.github.nativeview.hybrid.GuardRuleAction
import io.github.nativeview.hybrid.NavPacket
import io.github.nativeview.hybrid.NavigationAction
import io.github.nativeview.hybrid.RouteParam
import io.github.nativeview.hybrid.RoutePattern
import io.github.nativeview.hybrid.RouteSnapshot
import io.github.nativeview.hybrid.RouterClient
import io.github.nativeview.hybrid.RouterDirectConstants
import io.github.nativeview.hybrid.RouterRouteChangedEvent
import kotlinx.coroutines.async
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.take
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertFalse
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File
import java.util.concurrent.CopyOnWriteArrayList

private fun findRepoRoot(): File? {
    var cur: File? = File(System.getProperty("user.dir") ?: ".").canonicalFile
    while (cur != null) {
        if (File(cur, "Cargo.lock").isFile) return cur
        cur = cur.parentFile
    }
    return null
}

private fun dylibName(stem: String): String {
    val os = (System.getProperty("os.name") ?: "").lowercase()
    return when {
        os.contains("win") -> "$stem.dll"
        os.contains("mac") -> "lib$stem.dylib"
        else -> "lib$stem.so"
    }
}

private val testPatterns = listOf(
    RoutePattern("home", "/", "Home"),
    RoutePattern("login", "/login", "Sign In"),
    RoutePattern("admin", "/admin/*section", "Admin"),
    RoutePattern("issue", "/issues/:id", "Issue"),
    RoutePattern("settings", "/settings", "Settings"),
)

private class LoopbackRouterTransport : NvTransport {
    private val listeners = CopyOnWriteArrayList<NvTransport.EventListener>()
    private var nextId = 1L
    private val routers = HashMap<Long, String>()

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
                val initial = r.readStr()
                r.requireEnd()
                val id = nextId++
                routers[id] = initial
                w.putU64(id)
                w.toByteArray()
            }
            RouterDirectConstants.METHOD_DESTROY_ROUTER -> {
                val id = r.readU64()
                r.requireEnd()
                if (routers.remove(id) == null) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                ByteArray(0)
            }
            RouterDirectConstants.METHOD_LIVE_ROUTER_COUNT -> {
                w.putU32(routers.size)
                w.toByteArray()
            }
            RouterDirectConstants.METHOD_PUSH -> {
                val id = r.readU64()
                val uri = r.readStr()
                r.requireEnd()
                if (!routers.containsKey(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed")
                }
                routers[id] = uri
                val snap = RouteSnapshot(
                    uri = uri,
                    patternName = "issue",
                    title = "Issue",
                    params = listOf(RouteParam("id", "42")),
                    query = emptyList(),
                    fragment = null,
                    canGoBack = true,
                    canGoForward = false,
                    depth = 2,
                    activeModalUri = null,
                )
                val evBytes = WireCodec.Writer().apply {
                    RouterRouteChangedEvent(id, NavigationAction.Push, snap).encodeWire(this)
                }.toByteArray()
                for (l in listeners) l.onEvent(RouterDirectConstants.EVENT_ROUTE_CHANGED, 1, evBytes)
                snap.encodeWire(w)
                w.toByteArray()
            }
            else -> throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "method $methodId")
        }
    }

    override fun invokeAsync(
        serviceId: Int,
        methodId: Int,
        request: ByteArray,
        onComplete: NvTransport.Completion,
    ): NvTransport.CancelHandle {
        onComplete.onComplete(WireCodec.ModStatus.UNSUPPORTED.code, ByteArray(0))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription {
        listeners.add(listener)
        return NvTransport.EventSubscription { listeners.remove(listener) }
    }
}

/** Collectors on `runBlocking`'s loop take turns with their caller: after a few turns each has subscribed and seen what was sent. */
private suspend fun letCollectorsRun() = repeat(8) { yield() }

class RouterClientTest {
    @Test
    fun routerClientWireCodecAndFlowRoundTrip() = runBlocking {
        RouterClient(LoopbackRouterTransport()).use { client ->
            val ev1 = async {
                withTimeout(5_000) { client.routeChanged.take(2).toList() }
            }
            val ev2 = async {
                withTimeout(5_000) { client.routeChanged.first() }
            }
            letCollectorsRun()

            client.createRouter(testPatterns, "/").use { r ->
                assertEquals(1, client.liveRouterCount())
                val s1 = client.push(r, "/issues/42")
                assertEquals("issue", s1.patternName)
                client.push(r, "/issues/43")
            }
            assertEquals(0, client.liveRouterCount())
            assertEquals(2, ev1.await().size)
            assertEquals("/issues/42", ev2.await().snapshot.uri)
        }
    }

    @Test
    fun routerClientOverLiveJniNvTransportCallsRustEngine() = runBlocking {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_ROUTER_LIB")
            ?: System.getenv("NV_ROUTER_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_router")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build router` to run live JniNvTransport test",
        )

        RouterModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)
        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                RouterClient(tx).use { client ->
                    val evDeferred = async {
                        withTimeout(5_000) { client.routeChanged.take(2).toList() }
                    }
                    letCollectorsRun()

                    client.createRouter(testPatterns, "/").use { r ->
                        assertFalse(client.canGoBack(r))
                        val s = client.push(r, "/issues/42?tab=comments#top")
                        assertEquals("issue", s.patternName)
                        assertEquals("42", s.params.first().value)
                        assertEquals("top", s.fragment)

                        client.setGuardRules(
                            r,
                            listOf(
                                GuardRule("admin", "", GuardRuleAction.Redirect, "/login"),
                                GuardRule("settings", "", GuardRuleAction.Block, ""),
                            ),
                        )
                        val chk = client.checkNavigation(r, "/admin/users")
                        assertEquals(GuardRuleAction.Redirect, chk.decision)
                        assertEquals("/login", chk.resolvedUri)
                        assertEquals("/login", client.push(r, "/admin/users").uri)
                        assertThrows(DirectException::class.java) { client.push(r, "/settings") }

                        val modal = client.openModal(r, "/login")
                        assertEquals("/login", modal.activeModalUri)
                        assertNull(client.dismissModal(r).activeModalUri)

                        val dlCfg = DeepLinkConfig(
                            schemes = listOf("nv"),
                            schemeHosts = listOf("app"),
                            universalHosts = listOf("app.example.com"),
                            allowHttp = false,
                            allowWebPaths = true,
                            basePrefix = "/v1",
                            requireBasePrefix = false,
                        )
                        val ext = client.extractDeepLink(dlCfg, "https://app.example.com/v1/issues/77")
                        assertEquals("/issues/77", ext.path)
                        assertEquals(DeepLinkOriginKind.UniversalLink, ext.origin)

                        val pkt = NavPacket(NavigationAction.Push, true, false, false, 3, 0, "/issues/77", "main")
                        assertEquals(pkt, client.decodeNavPacket(client.encodeNavPacket(pkt)))
                    }
                    assertEquals(0, client.liveRouterCount())
                    assertEquals(2, evDeferred.await().size)
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}

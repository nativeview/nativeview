package io.github.nativeview.graphlayout

import io.github.nativeview.host.JniNvTransport
import io.github.nativeview.host.NativeRuntime
import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.DecodedOverview
import io.github.nativeview.hybrid.EdgeBundle
import io.github.nativeview.hybrid.FocusParams
import io.github.nativeview.hybrid.ForceParams
import io.github.nativeview.hybrid.GraphInput
import io.github.nativeview.hybrid.GraphLayoutClient
import io.github.nativeview.hybrid.GraphLayoutDirectConstants
import io.github.nativeview.hybrid.GraphStats
import io.github.nativeview.hybrid.OverviewLayout
import io.github.nativeview.hybrid.OverviewParams
import io.github.nativeview.hybrid.PathStep
import io.github.nativeview.hybrid.Pt
import org.junit.jupiter.api.Assertions.assertEquals
import org.junit.jupiter.api.Assertions.assertNotEquals
import org.junit.jupiter.api.Assertions.assertNotNull
import org.junit.jupiter.api.Assertions.assertNull
import org.junit.jupiter.api.Assertions.assertThrows
import org.junit.jupiter.api.Assertions.assertTrue
import org.junit.jupiter.api.Assumptions.assumeTrue
import org.junit.jupiter.api.Test
import java.io.File

private const val NO_PARENT: Int = -1 // 0xFFFF_FFFF as u32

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

private fun sampleGraph(): GraphInput = GraphInput(
    parents = listOf(NO_PARENT, NO_PARENT, 0, 0, 1),
    orders = listOf(0L, 1L, 10L, 20L, 0L),
    edgeFrom = listOf(2, 3, 2),
    edgeTo = listOf(3, 4, 4),
    edgeKind = listOf(1, 2, 1),
)

/**
 * Local wire [NvTransport] exercising generated [GraphLayoutClient] wire codecs and handle RAII
 * when `NV_ANDROID_SHELL_LIB` is unavailable on JVM unit test runners.
 */
private class LocalGraphLayoutWireTransport : NvTransport {
    private var nextId: Long = 1L
    private val graphs = HashMap<Long, GraphInput>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
        if (serviceId != GraphLayoutDirectConstants.SERVICE_ID) {
            throw DirectException(WireCodec.ModStatus.UNSUPPORTED.code, "unknown service")
        }
        val w = WireCodec.Writer()
        return when (methodId) {
            GraphLayoutDirectConstants.METHOD_CREATE_GRAPH -> {
                val r = WireCodec.Reader(request)
                val input = GraphInput.decodeWire(r)
                r.requireEnd()
                val id = nextId++
                graphs[id] = input
                w.putU64(id)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_DESTROY_GRAPH -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                if (graphs.remove(id) == null) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                }
                ByteArray(0)
            }
            GraphLayoutDirectConstants.METHOD_GRAPH_STATS -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                r.requireEnd()
                val g = graphs[id]
                    ?: throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                val roots = g.parents.count { it == NO_PARENT }
                GraphStats(g.parents.size, g.edgeFrom.size, roots).encodeWire(w)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_LIVE_GRAPH_COUNT -> {
                w.putU32(graphs.size)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_DEFAULT_OVERVIEW_PARAMS -> {
                OverviewParams(
                    leafRadius = 1f,
                    leafGap = 0.8f,
                    clusterPad = 1.5f,
                    force = ForceParams(300, 0.9f, 0.3f, 5f, 0.1f, 0.4f, 1f, 1L),
                ).encodeWire(w)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_COMPUTE_OVERVIEW -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                OverviewParams.decodeWire(r)
                r.requireEnd()
                val g = graphs[id]
                    ?: throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                val pos = g.parents.indices.map { i -> Pt(i.toFloat(), 0f) }
                val rad = g.parents.map { p -> if (p == NO_PARENT) 4f else 1f }
                OverviewLayout(pos, rad).encodeWire(w)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_SHORTEST_PATH -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                val from = r.readU32()
                val to = r.readU32()
                r.readBool()
                val nAllowed = r.readU32()
                val allowed = List(nAllowed) { r.readU32() }
                r.requireEnd()
                if (!graphs.containsKey(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                }
                if (allowed.isNotEmpty() && !allowed.contains(1)) {
                    w.putBool(false)
                } else {
                    w.putBool(true)
                    w.putU32(2)
                    PathStep(from, null).encodeWire(w)
                    PathStep(to, 2).encodeWire(w)
                }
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
        onComplete.onComplete(0, invokeSync(serviceId, methodId, request))
        return NvTransport.CancelHandle {}
    }

    override fun subscribeEvents(
        serviceId: Int,
        listener: NvTransport.EventListener,
    ): NvTransport.EventSubscription = NvTransport.EventSubscription {}
}

class GraphLayoutClientTest {
    @Test
    fun graphLayoutClientWireCodecAndHandleLifecycleRoundTrip() {
        GraphLayoutClient(LocalGraphLayoutWireTransport()).use { client ->
            client.createGraph(sampleGraph()).use { graph ->
                assertEquals(1, client.liveGraphCount())
                assertEquals(GraphStats(5, 3, 2), client.graphStats(graph))
                val params = client.defaultOverviewParams()
                val layout = client.computeOverview(graph, params)
                assertEquals(5, layout.pos.size)
                val path = client.shortestPath(graph, 2, 4, directed = true, allowedEdgeKinds = emptyList())
                assertEquals(listOf(PathStep(2, null), PathStep(4, 2)), path)
                assertNull(client.shortestPath(graph, 2, 4, directed = true, allowedEdgeKinds = listOf(99)))
            }
            assertEquals(0, client.liveGraphCount())
        }
    }

    @Test
    fun graphLayoutClientOverLiveJniNvTransportCallsRustEngine() {
        val repo = findRepoRoot()
        val rtPath = System.getenv("NV_RUNTIME_LIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nv_runtime")}").path }
        val jniPath = System.getenv("NV_ANDROID_SHELL_LIB")
        val modPath = System.getenv("NV_GRAPH_LAYOUT_DYLIB")
            ?: repo?.let { File(it, "target/debug/${dylibName("nativeview_graph_layout")}").path }
        assumeTrue(
            !rtPath.isNullOrEmpty() && File(rtPath).isFile &&
                !jniPath.isNullOrEmpty() && File(jniPath).isFile &&
                !modPath.isNullOrEmpty() && File(modPath).isFile,
            "Set NV_ANDROID_SHELL_LIB and run `cargo xtask module build graph-layout` to run live JniNvTransport test",
        )

        GraphLayoutModule.loadFromPaths(rtPath!!, jniPath!!, modPath!!)

        val handle = NativeRuntime.create(1, 390f, 844f, 2f)
        assertTrue(handle != 0L, "NativeRuntime.create failed")

        try {
            JniNvTransport(handle).use { tx ->
                GraphLayoutClient(tx).use { client ->
                    client.createGraph(sampleGraph()).use { graph ->
                        assertEquals(1, client.liveGraphCount())
                        assertEquals(GraphStats(5, 3, 2), client.graphStats(graph))

                        val ovParams = client.defaultOverviewParams()
                        val layout = client.computeOverview(graph, ovParams)
                        assertEquals(5, layout.pos.size)
                        assertTrue(layout.radius[0] > layout.radius[2])

                        val digest = client.layoutDigest(layout)
                        assertNotEquals(0L, digest)

                        val encoded = client.encodeLayout("kotlin-demo", layout)
                        val decoded: DecodedOverview = client.decodeLayout(encoded)
                        assertEquals("kotlin-demo", decoded.key)
                        assertEquals(digest, client.layoutDigest(decoded.layout))

                        val focParams: FocusParams = client.defaultFocusParams()
                        val focus = client.computeFocus(graph, 2, focParams, listOf(1))
                        assertEquals(2, focus.focus)
                        assertEquals(2, focus.edges.size)
                        assertTrue(focus.edges.all { it.kind == 1 })

                        val nb = client.neighbourhood(graph, 2, 1, 10, listOf(2))
                        assertEquals(listOf(2), nb.nodes)

                        val path = client.shortestPath(graph, 2, 4, directed = true, allowedEdgeKinds = emptyList())
                        assertNotNull(path)
                        assertEquals(2, path!!.size)

                        val bundles: List<EdgeBundle> = client.computeBundles(graph)
                        assertEquals(2, bundles.size)
                    }
                    assertEquals(0, client.liveGraphCount())

                    assertThrows(Exception::class.java) {
                        tx.invokeSync(
                            GraphLayoutDirectConstants.SERVICE_ID,
                            GraphLayoutDirectConstants.METHOD_CREATE_GRAPH,
                            byteArrayOf(1, 2, 3),
                        )
                    }
                }
            }
        } finally {
            NativeRuntime.destroy(handle)
        }
    }
}

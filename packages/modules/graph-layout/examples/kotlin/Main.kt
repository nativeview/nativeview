package io.github.nativeview.graphlayout.example

import io.github.nativeview.host.DirectException
import io.github.nativeview.host.NvServiceRegistry
import io.github.nativeview.host.NvTransport
import io.github.nativeview.host.WireCodec
import io.github.nativeview.hybrid.ForceParams
import io.github.nativeview.hybrid.GraphInput
import io.github.nativeview.hybrid.GraphLayoutClient
import io.github.nativeview.hybrid.GraphLayoutDirectConstants
import io.github.nativeview.hybrid.OverviewLayout
import io.github.nativeview.hybrid.OverviewParams
import io.github.nativeview.hybrid.PathStep
import io.github.nativeview.hybrid.Pt

/**
 * Minimal wire [NvTransport] so this example runs standalone on desktop JVM.
 * In a NativeView app, load `GraphLayoutModule` and pass `JniNvTransport(runtimeHandle)`.
 */
private class LocalGraphLayoutTransport : NvTransport {
    private var nextId: Long = 1L
    private val graphs = HashMap<Long, GraphInput>()

    override fun invokeSync(serviceId: Int, methodId: Int, request: ByteArray): ByteArray {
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
            GraphLayoutDirectConstants.METHOD_DEFAULT_OVERVIEW_PARAMS -> {
                OverviewParams(
                    leafRadius = 1f, leafGap = 0.8f, clusterPad = 1.5f,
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
                val pos = g.parents.indices.map { i -> Pt(i * 2f, 0f) }
                val rad = g.parents.map { p -> if (p == -1) 4f else 1f }
                OverviewLayout(pos, rad).encodeWire(w)
                w.toByteArray()
            }
            GraphLayoutDirectConstants.METHOD_SHORTEST_PATH -> {
                val r = WireCodec.Reader(request)
                val id = r.readU64()
                val from = r.readU32()
                val to = r.readU32()
                r.readBool()
                val n = r.readU32()
                repeat(n) { r.readU32() }
                r.requireEnd()
                if (!graphs.containsKey(id)) {
                    throw DirectException(WireCodec.ModStatus.NULL_HANDLE.code, "closed handle")
                }
                w.putBool(true)
                w.putU32(2)
                PathStep(from, null).encodeWire(w)
                PathStep(to, 2).encodeWire(w)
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
    NvServiceRegistry.setDefaultTransport(LocalGraphLayoutTransport())
    // #region quickstart
    GraphLayoutClient().use { layouts ->
        val noParent = -1 // 0xFFFF_FFFF
        layouts.createGraph(
            GraphInput(
                parents = listOf(noParent, noParent, 0, 0, 1),
                orders = listOf(0L, 1L, 10L, 20L, 0L),
                edgeFrom = listOf(2, 3, 2),
                edgeTo = listOf(3, 4, 4),
                edgeKind = listOf(1, 2, 1),
            ),
        ).use { graph ->
            val params = layouts.defaultOverviewParams()
            val overview = layouts.computeOverview(graph, params)
            check(overview.pos.size == 5)

            val path = layouts.shortestPath(
                graph, from = 2, to = 4, directed = true, allowedEdgeKinds = emptyList(),
            )
            check(path != null && path.size == 2)
            // #endregion quickstart
            println("Kotlin GraphLayoutClient example passed: ${overview.pos.size} nodes")
        }
    }
}

import CNvAbi
import Darwin
import Foundation
import NativeViewGraphLayoutDirect
import NativeViewHost
import NativeViewHostAbi
import XCTest

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot(from file: String = #filePath) -> URL? {
    var cur = URL(fileURLWithPath: file).deletingLastPathComponent()
    while cur.path != "/" {
        if FileManager.default.fileExists(atPath: cur.appendingPathComponent("Cargo.lock").path) {
            return cur
        }
        cur.deleteLastPathComponent()
    }
    return nil
}

private func sampleGraph() -> GraphInput {
    GraphInput(
        parents: [UInt32.max, UInt32.max, 0, 0, 1],
        orders: [0, 1, 10, 20, 0],
        edgeFrom: [2, 3, 2],
        edgeTo: [3, 4, 4],
        edgeKind: [1, 2, 1]
    )
}

private func runScopedHandle(_ client: GraphLayoutClient) throws {
    let scoped = try client.createGraph(sampleGraph())
    XCTAssertEqual(try client.liveGraphCount(), 1)
    _ = scoped
}

final class GraphLayoutClientTests: XCTestCase {
    func testGraphLayoutClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_GRAPH_LAYOUT_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_graph_layout.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build graph-layout` to run live libnv_runtime GraphLayoutClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let mod = try GraphLayoutModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing from libnv_runtime")
            return
        }
        let getApi = unsafeBitCast(getApiSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getApi(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 390
        cfg.height = 844
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create returned nil handle")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            mod.unregister()
        }
        let client = GraphLayoutClient(transport: router)

        // 1. RAII deinit releases graph handle automatically
        try runScopedHandle(client)
        XCTAssertEqual(try client.liveGraphCount(), 0)

        // 2. Full overview + codec + digest round-trip
        let graph = try client.createGraph(sampleGraph())
        let stats = try client.graphStats(graph)
        XCTAssertEqual(stats, GraphStats(nodeCount: 5, edgeCount: 3, rootCount: 2))

        let ovParams = try client.defaultOverviewParams()
        let layout = try client.computeOverview(graph: graph, params: ovParams)
        XCTAssertEqual(layout.pos.count, 5)
        XCTAssertGreaterThan(layout.radius[0], layout.radius[2])

        let digest = try client.layoutDigest(layout)
        XCTAssertNotEqual(digest, 0)

        let encoded = try client.encodeLayout(key: "swift-demo", layout: layout)
        let decoded = try client.decodeLayout(encoded)
        XCTAssertEqual(decoded.key, "swift-demo")
        XCTAssertEqual(try client.layoutDigest(decoded.layout), digest)

        var corrupt = encoded
        corrupt[0] ^= 0xFF
        XCTAssertThrowsError(try client.decodeLayout(corrupt))

        // 3. EXT-6 allowedEdgeKinds filtering
        let focParams = try client.defaultFocusParams()
        let focus = try client.computeFocus(graph: graph, center: 2, params: focParams, allowedEdgeKinds: [1])
        XCTAssertEqual(focus.focus, 2)
        XCTAssertEqual(focus.edges.count, 2)
        XCTAssertTrue(focus.edges.allSatisfy { $0.kind == 1 })

        let nb = try client.neighbourhood(graph: graph, center: 2, hops: 1, cap: 10, allowedEdgeKinds: [2])
        XCTAssertEqual(nb.nodes, [2])

        let path = try client.shortestPath(graph: graph, from: 2, to: 4, directed: true, allowedEdgeKinds: [])
        XCTAssertEqual(path?.count, 2)
        XCTAssertEqual(path?.first, PathStep(node: 2, edge: nil))
        XCTAssertEqual(path?.last, PathStep(node: 4, edge: 2))

        let bundles = try client.computeBundles(graph)
        XCTAssertEqual(bundles.count, 2)
        XCTAssertEqual(bundles.first?.fromCluster, 0)
        XCTAssertEqual(bundles.first?.toCluster, 1)

        // 4. Explicit close + use-after-close rejection
        try client.destroyGraph(graph)
        XCTAssertThrowsError(try client.graphStats(graph))

        // 5. Malformed wire rejected
        XCTAssertThrowsError(
            try router.invokeSync(
                serviceId: GraphLayoutDirectConstants.serviceId,
                methodId: GraphLayoutDirectConstants.methodCreateGraph,
                request: [1, 2, 3]
            )
        )
    }
}

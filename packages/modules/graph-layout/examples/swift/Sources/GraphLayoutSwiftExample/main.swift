import Foundation
import NativeViewGraphLayoutDirect
import NativeViewHost

/// Minimal wire `NvServiceTransport` for standalone execution.
/// In a NativeView app, load `GraphLayoutModule` and pass `NvRuntimeRouterTransport`.
private final class LocalGraphLayoutTransport: NvServiceTransport, @unchecked Sendable {
    private let state = NvLockedState<(UInt64, [UInt64: GraphInput])>((1, [:]))

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == GraphLayoutDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var w = WireWriter()
        switch methodId {
        case GraphLayoutDirectConstants.methodCreateGraph:
            var r = WireReader(request)
            let input = try GraphInput.decodeWire(from: &r)
            try r.requireEnd()
            let id = state.withLock { s -> UInt64 in
                let next = s.0
                s.0 += 1
                s.1[next] = input
                return next
            }
            w.putU64(id)
            return w.bytes
        case GraphLayoutDirectConstants.methodDestroyGraph:
            var r = WireReader(request)
            let id = try r.readU64()
            try r.requireEnd()
            let removed = state.withLock { $0.1.removeValue(forKey: id) != nil }
            if !removed { throw DirectError.status(ModStatus.nullHandle.rawValue) }
            return []
        case GraphLayoutDirectConstants.methodDefaultOverviewParams:
            try OverviewParams(
                leafRadius: 1.0, leafGap: 0.8, clusterPad: 1.5,
                force: ForceParams(iterations: 300, theta: 0.9, charge: 0.3, linkGap: 5.0, gravity: 0.1, velocityDecay: 0.4, padding: 1.0, seed: 1)
            ).encodeWire(into: &w)
            return w.bytes
        case GraphLayoutDirectConstants.methodComputeOverview:
            var r = WireReader(request)
            let id = try r.readU64()
            _ = try OverviewParams.decodeWire(from: &r)
            try r.requireEnd()
            guard let g = state.withLock({ $0.1[id] }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            let pos = g.parents.indices.map { Pt(x: Float($0) * 2.0, y: 0.0) }
            let rad = g.parents.map { $0 == UInt32.max ? Float(4.0) : Float(1.0) }
            try OverviewLayout(pos: pos, radius: rad).encodeWire(into: &w)
            return w.bytes
        case GraphLayoutDirectConstants.methodShortestPath:
            var r = WireReader(request)
            let id = try r.readU64()
            let from = try r.readU32()
            let to = try r.readU32()
            _ = try r.readBool()
            let n = try r.readU32()
            for _ in 0..<n { _ = try r.readU32() }
            try r.requireEnd()
            guard state.withLock({ $0.1[id] != nil }) else {
                throw DirectError.status(ModStatus.nullHandle.rawValue)
            }
            w.putBool(true)
            w.putU32(2)
            try PathStep(node: from, edge: nil).encodeWire(into: &w)
            try PathStep(node: to, edge: 2).encodeWire(into: &w)
            return w.bytes
        default:
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
    }

    func invokeAsync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) async throws -> [UInt8] {
        try invokeSync(serviceId: serviceId, methodId: methodId, request: request)
    }

    func events(serviceId: UInt32) -> AsyncStream<NvRawHostEvent> {
        AsyncStream { $0.finish() }
    }
}

@main
struct GraphLayoutSwiftExample {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalGraphLayoutTransport())

        // #region quickstart
        let layouts = GraphLayoutClient()

        let graph = try layouts.createGraph(GraphInput(
            parents: [UInt32.max, UInt32.max, 0, 0, 1],
            orders: [0, 1, 10, 20, 0],
            edgeFrom: [2, 3, 2],
            edgeTo: [3, 4, 4],
            edgeKind: [1, 2, 1]
        ))
        let params = try layouts.defaultOverviewParams()
        let overview = try layouts.computeOverview(graph: graph, params: params)
        precondition(overview.pos.count == 5)

        let path = try layouts.shortestPath(
            graph: graph, from: 2, to: 4, directed: true, allowedEdgeKinds: []
        )
        precondition(path?.count == 2)
        // #endregion quickstart

        print("Swift GraphLayoutClient example passed: \(overview.pos.count) nodes")
    }
}

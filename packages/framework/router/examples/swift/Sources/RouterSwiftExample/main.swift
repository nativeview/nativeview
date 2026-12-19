import Foundation
import NativeViewHost
import NativeViewRouterDirect

/// Minimal local wire transport for standalone example execution.
/// In apps, load `RouterModule` against `libnv_runtime` and pass `NvRuntimeRouterTransport`.
private final class LocalRouterTransport: NvServiceTransport, @unchecked Sendable {
    private let stack = NvLockedState<[String]>([])

    func invokeSync(serviceId: UInt32, methodId: UInt32, request: [UInt8]) throws -> [UInt8] {
        guard serviceId == RouterDirectConstants.serviceId else {
            throw DirectError.status(ModStatus.unsupported.rawValue)
        }
        var r = WireReader(request)
        var w = WireWriter()
        switch methodId {
        case RouterDirectConstants.methodCreateRouter:
            let n = try r.readU32()
            for _ in 0..<n { _ = try RoutePattern.decodeWire(from: &r) }
            let initial = try r.readStr()
            stack.withLock { $0 = [initial] }
            w.putU64(1)
            return w.bytes
        case RouterDirectConstants.methodDestroyRouter:
            return []
        case RouterDirectConstants.methodPush:
            _ = try r.readU64()
            let uri = try r.readStr()
            let depth = stack.withLock { s -> UInt32 in s.append(uri); return UInt32(s.count) }
            let snap = RouteSnapshot(
                uri: uri,
                patternName: "issue",
                title: "Issue",
                params: [RouteParam(key: "id", value: "42")],
                query: [],
                fragment: nil,
                canGoBack: depth > 1,
                canGoForward: false,
                depth: depth,
                activeModalUri: nil
            )
            try snap.encodeWire(into: &w)
            return w.bytes
        case RouterDirectConstants.methodPop:
            let (uri, depth) = stack.withLock { s -> (String, UInt32) in
                if s.count > 1 { s.removeLast() }
                return (s.last ?? "/", UInt32(s.count))
            }
            let snap = RouteSnapshot(
                uri: uri,
                patternName: "home",
                title: "Home",
                params: [],
                query: [],
                fragment: nil,
                canGoBack: depth > 1,
                canGoForward: true,
                depth: depth,
                activeModalUri: nil
            )
            try snap.encodeWire(into: &w)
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
struct RouterSwiftExampleMain {
    static func main() throws {
        NvServiceRegistry.shared.setDefaultTransport(LocalRouterTransport())

        // #region quickstart
        let router = RouterClient()
        let handle = try router.createRouter(
            patterns: [
                RoutePattern(name: "home", pattern: "/", title: "Home"),
                RoutePattern(name: "issue", pattern: "/issues/:id", title: "Issue"),
            ],
            initialUri: "/"
        )

        let issue = try router.push(router: handle, uri: "/issues/42")
        precondition(issue.patternName == "issue" && issue.canGoBack)

        let back = try router.pop(handle)
        precondition(back.uri == "/")
        // #endregion quickstart

        print("Swift RouterClient example passed")
    }
}

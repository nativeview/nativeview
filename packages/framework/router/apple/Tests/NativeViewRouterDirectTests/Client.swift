import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewRouterDirect
import XCTest

#if canImport(Darwin)
import Darwin
#elseif canImport(Glibc)
import Glibc
#endif

private typealias NvRuntimeGetInterfaceFn = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?

private func findRepoRoot() -> URL? {
    var dir = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
    for _ in 0..<8 {
        if FileManager.default.fileExists(atPath: dir.appendingPathComponent("Cargo.lock").path) {
            return dir
        }
        dir.deleteLastPathComponent()
    }
    return nil
}

private let testPatterns: [RoutePattern] = [
    RoutePattern(name: "home", pattern: "/", title: "Home"),
    RoutePattern(name: "login", pattern: "/login", title: "Sign In"),
    RoutePattern(name: "admin", pattern: "/admin/*section", title: "Admin"),
    RoutePattern(name: "issue", pattern: "/issues/:id", title: "Issue"),
    RoutePattern(name: "settings", pattern: "/settings", title: "Settings"),
]

private func runScopedRouter(_ client: RouterClient) throws {
    let scoped = try client.createRouter(patterns: testPatterns, initialUri: "/")
    XCTAssertEqual(try client.liveRouterCount(), 1)
    _ = scoped
}

final class RouterClientTests: XCTestCase {
    func testLiveRuntimeRouterClient() async throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_ROUTER_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? env["NV_ROUTER_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_router.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build router` to run live libnv_runtime RouterClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed")
            return
        }
        let routerMod = try RouterModule.load(path: modulePath)

        guard let getApiSym = dlsym(rtLib, "nv_runtime_get_interface") else {
            XCTFail("nv_runtime_get_interface missing")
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
            XCTFail("nv_runtime create failed")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let routerTx = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            routerTx.shutdown()
            routerMod.unregister()
        }
        let client = RouterClient(transport: routerTx)

        let r = try client.createRouter(patterns: testPatterns, initialUri: "/")
        XCTAssertEqual(try client.liveRouterCount(), 1)
        XCTAssertFalse(try client.canGoBack(r))

        // 1. Retained replay + fan-out + early unsubscribe.
        let sub1 = NvLockedState<[RouterRouteChangedEvent]>([])
        let sub2 = NvLockedState<[RouterRouteChangedEvent]>([])
        let t1 = Task {
            for try await ev in client.routeChanged {
                let n = sub1.withLock { arr -> Int in arr.append(ev); return arr.count }
                if n >= 2 { break }
            }
        }
        let t2 = Task {
            for try await ev in client.routeChanged {
                sub2.withLock { $0.append(ev) }
                break
            }
        }
        try await Task.sleep(nanoseconds: 20_000_000)

        let snap = try client.push(router: r, uri: "/issues/42?tab=comments#top")
        XCTAssertEqual(snap.patternName, "issue")
        XCTAssertEqual(snap.params.first?.value, "42")
        XCTAssertEqual(snap.fragment, "top")
        XCTAssertTrue(snap.canGoBack)

        try await t1.value
        try await t2.value
        XCTAssertEqual(sub1.withLock { $0.count }, 2)
        XCTAssertEqual(sub2.withLock { $0.count }, 1)

        // 2. EXT-6 declarative guards + pre-check.
        try client.setGuardRules(router: r, rules: [
            GuardRule(matchPattern: "admin", matchPathPrefix: "", action: .redirect, redirectUri: "/login"),
            GuardRule(matchPattern: "settings", matchPathPrefix: "", action: .block, redirectUri: ""),
        ])
        let chk = try client.checkNavigation(router: r, uri: "/admin/users")
        XCTAssertEqual(chk.decision, .redirect)
        XCTAssertEqual(chk.resolvedUri, "/login")

        let redir = try client.push(router: r, uri: "/admin/users")
        XCTAssertEqual(redir.uri, "/login")
        XCTAssertThrowsError(try client.push(router: r, uri: "/settings"))

        // 3. Modals, deep links, NavPacket.
        let modal = try client.openModal(router: r, uri: "/login")
        XCTAssertEqual(modal.activeModalUri, "/login")
        XCTAssertNil(try client.dismissModal(r).activeModalUri)

        let dlCfg = DeepLinkConfig(
            schemes: ["nv"],
            schemeHosts: ["app"],
            universalHosts: ["app.example.com"],
            allowHttp: false,
            allowWebPaths: true,
            basePrefix: "/v1",
            requireBasePrefix: false
        )
        let ext = try client.extractDeepLink(config: dlCfg, rawUri: "https://app.example.com/v1/issues/77?sort=asc")
        XCTAssertEqual(ext.path, "/issues/77")
        XCTAssertEqual(ext.origin, .universalLink)

        let pkt = NavPacket(
            action: .push,
            canGoBack: true,
            canGoForward: false,
            isModal: false,
            stackDepth: 3,
            activeTabIndex: 0,
            uri: "/issues/77",
            tabId: "main"
        )
        let raw = try client.encodeNavPacket(pkt)
        XCTAssertEqual(try client.decodeNavPacket(raw), pkt)

        // 4. Close + double-close + ARC deinit auto-close.
        try r.close()
        XCTAssertEqual(try client.liveRouterCount(), 0)
        XCTAssertThrowsError(try r.close())
        XCTAssertThrowsError(try client.current(r))

        try runScopedRouter(client)
        XCTAssertEqual(try client.liveRouterCount(), 0)
    }
}

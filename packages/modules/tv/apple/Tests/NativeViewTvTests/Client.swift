import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewTvDirect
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

private func makeNode(_ id: UInt32, x: Float, y: Float, groupId: UInt32 = 0) -> SpatialFocusNode {
    SpatialFocusNode(
        id: id,
        rect: SpatialRect(x: x, y: y, width: 200, height: 120),
        groupId: groupId,
        disabled: false,
        trapsFocus: false,
        nextUp: 0,
        nextDown: 0,
        nextLeft: 0,
        nextRight: 0
    )
}

final class TvClientTests: XCTestCase {
    func testTvClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_TV_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_tv.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build tv` to run live libnv_runtime TvClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL),
              let sym = dlsym(rtLib, "nv_runtime_get_interface")
        else {
            XCTFail("failed to load libnv_runtime")
            return
        }
        let getIface = unsafeBitCast(sym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getIface(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let mod = try TvModule.load(path: modulePath)
        try mod.reregister()
        defer { mod.unregister() }

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 960
        cfg.height = 540
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create returned nil handle")
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer { router.shutdown() }
        let client = TvClient(transport: router)

        try client.registerNodes([
            makeNode(1, x: 0, y: 0, groupId: 10),
            makeNode(2, x: 240, y: 0, groupId: 20),
            makeNode(3, x: 240, y: 160, groupId: 20),
        ])
        XCTAssertTrue(try client.setFocus(1))

        // EXT-5 FocusOutcome variants
        XCTAssertEqual(
            try client.handleInput(RemoteInput(action: .moveRight, timestampUs: 1_000_000, repeat: false)),
            .moved(2)
        )
        XCTAssertEqual(
            try client.handleInput(RemoteInput(action: .moveRight, timestampUs: 1_005_000, repeat: true)),
            .throttled
        )
        XCTAssertEqual(
            try client.handleInput(RemoteInput(action: .moveRight, timestampUs: 2_000_000, repeat: false)),
            .blocked
        )
        XCTAssertEqual(
            try client.handleInput(RemoteInput(action: .select, timestampUs: 2_100_000, repeat: false)),
            .action(.select)
        )

        XCTAssertEqual(try client.moveFocus(.down), 3)
        XCTAssertEqual(try client.lastFocusedInGroup(20), 3)

        let insets = try client.overscanForViewport(width: 960, height: 540, ratio: 0.05)
        XCTAssertEqual(insets.left, 48, accuracy: 1e-3)
        let safe = try client.overscanSafeRect(insets: insets, width: 960, height: 540)
        XCTAssertEqual(safe.width, 864, accuracy: 1e-3)
        XCTAssertEqual(safe.height, 486, accuracy: 1e-3)

        XCTAssertEqual(try client.detectWebTvPlatform("Mozilla/5.0 (SMART-TV; Linux; Tizen 7.0)"), .tizen)
        XCTAssertEqual(
            try client.mapWebTvKey(
                platform: .tizen,
                input: WebKeyInput(key: "Unidentified", code: "", keyCode: 10009, isComposing: false, commandModifier: false, textInput: .none)
            ),
            .back
        )

        let gp = try client.pollGamepad(frame: GamepadFrame(pressed: 1 << 15, axisX: 0, axisY: 0), nowUs: 1_000_000)
        XCTAssertEqual(gp.count, 1)
        XCTAssertEqual(gp[0].action, .moveRight)
        try client.clear()
    }
}

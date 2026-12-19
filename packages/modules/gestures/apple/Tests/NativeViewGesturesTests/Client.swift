import CNvAbi
import Darwin
import Foundation
import NativeViewGesturesDirect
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

private let defaultFilter = PointerFilter(pointerKindsMask: 7, buttonMask: 1, minPointers: 1, maxPointers: 10)

private func runScopedArena(_ client: GesturesClient) throws {
    let arena = try client.createArena(viewportW: 800, viewportH: 600)
    XCTAssertEqual(try client.liveArenaCount(), 1)
    XCTAssertTrue(try client.isIdle(arena))

    let doubleTap = GestureSpecNode.tap(
        config: TapConfig(count: 2, maxDurationMs: 0, maxDelayMs: 250, maxDistanceDp: 0, maxSpacingDp: 0, filter: defaultFilter),
        handleId: 10,
        relations: []
    )
    let singleTap = GestureSpecNode.tap(
        config: TapConfig(count: 1, maxDurationMs: 0, maxDelayMs: 0, maxDistanceDp: 0, maxSpacingDp: 0, filter: defaultFilter),
        handleId: 11,
        relations: []
    )
    let group = GestureSpecNode.group(composition: .exclusive, children: [doubleTap, singleTap], handleId: 0, relations: [])
    let target = try client.addTarget(arena: arena, parentTarget: nil, priority: .default, spec: group)

    var sawDoubleTap = false
    let seq: [(PointerPhase, UInt64)] = [(.down, 10_000), (.up, 40_000), (.down, 100_000), (.up, 130_000)]
    for (phase, ts) in seq {
        let step = try client.onPointer(
            arena: arena,
            sample: PointerInput(
                pointerKind: .touch,
                pointerId: 1,
                phase: phase,
                button: 0,
                buttons: phase == .down ? 1 : 0,
                x: 120,
                y: 120,
                primary: true,
                modifiersMask: 0,
                timestampUs: ts,
                hitTarget: target,
                scrollPending: false
            )
        )
        for ev in step.outcomes {
            if case .tap(let t, let slot, let p, _, _, _, _, let count, _, _) = ev,
               t == target && slot == 0 && p == .end && count == 2
            {
                sawDoubleTap = true
            }
        }
    }
    XCTAssertTrue(sawDoubleTap, "expected double-tap End outcome")

    let lpTarget = try client.addTarget(
        arena: arena,
        parentTarget: nil,
        priority: .default,
        spec: .longPress(config: LongPressConfig(minDurationMs: 400, maxDistanceDp: 10, filter: defaultFilter), handleId: 20, relations: [])
    )
    let downStep = try client.onPointer(
        arena: arena,
        sample: PointerInput(
            pointerKind: .touch, pointerId: 2, phase: .down, button: 0, buttons: 1,
            x: 200, y: 200, primary: true, modifiersMask: 0, timestampUs: 1_000_000,
            hitTarget: lpTarget, scrollPending: false
        )
    )
    if case .idle = downStep.nextDemand {
        XCTFail("expected scheduled deadline for long press")
    }
    _ = try client.tick(arena: arena, nowMs: 1000)
    let fired = try client.tick(arena: arena, nowMs: 1450)
    let sawLp = fired.outcomes.contains { ev in
        if case .longPress(let t, _, let p, _, _, _, _, _, _) = ev {
            return t == lpTarget && p == .active
        }
        return false
    }
    XCTAssertTrue(sawLp, "expected LongPress Active on tick")
}

final class GesturesClientTests: XCTestCase {
    func testGesturesClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_GESTURES_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_gestures.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build gestures` to execute live Swift GesturesClient tests.")
        }

        guard let rtHandle = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL),
              let getIfaceSym = dlsym(rtHandle, "nv_runtime_get_interface")
        else {
            XCTFail("Failed to open libnv_runtime at \(runtimePath)")
            return
        }
        let getIface = unsafeBitCast(getIfaceSym, to: NvRuntimeGetInterfaceFn.self)
        guard let api = getIface(NV_RUNTIME_ABI_VERSION) else {
            XCTFail("nv_runtime_get_interface returned nil")
            return
        }

        let mod = try GesturesModule.load(path: modulePath)
        try mod.reregister()

        var cfg = NvRuntimeConfig()
        cfg.surface_id = 1
        cfg.width = 800
        cfg.height = 600
        cfg.scale_factor = 2
        cfg.flags = 0
        guard let runtimeHandle = api.pointee.create(&cfg) else {
            XCTFail("nv_runtime create failed")
            mod.unregister()
            return
        }
        defer { api.pointee.destroy(runtimeHandle) }

        let router = NvRuntimeRouterTransport(api: api, handle: runtimeHandle)
        defer {
            router.shutdown()
            mod.unregister()
        }
        let client = GesturesClient(transport: router)

        try runScopedArena(client)
        XCTAssertEqual(try client.liveArenaCount(), 0)
    }
}

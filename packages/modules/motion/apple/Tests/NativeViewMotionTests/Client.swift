import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMotionDirect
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

final class MotionClientTests: XCTestCase {
    func testMotionClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_MOTION_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_motion.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build motion` to run live libnv_runtime MotionClient test")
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

        let mod = try MotionModule.load(path: modulePath)
        try mod.reregister()
        defer { mod.unregister() }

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
        defer { router.shutdown() }
        let client = MotionClient(transport: router)

        let spring = try client.springFromDurationBounce(durationS: 0.5, bounce: 0.25)
        XCTAssertGreaterThan(spring.stiffness, 0)

        try client.animateSpring(key: "x", spec: spring, from: 0, to: 100, initialVelocity: 0)
        XCTAssertTrue(try client.hasActive())
        let t1 = try client.tick(0.1)
        XCTAssertTrue(t1.active)
        XCTAssertGreaterThan(t1.samples[0].value, 0)

        let tEnd = try client.tick(5.0)
        XCTAssertFalse(tEnd.active)
        XCTAssertEqual(tEnd.completed, ["x"])
        XCTAssertEqual(try client.value("x") ?? 0, 100, accuracy: 1e-2)

        let eased = try client.evalEasing(easing: .cubicBezier(x1: 0.42, y1: 0, x2: 0.58, y2: 1), t: 0.5)
        XCTAssertEqual(eased, 0.5, accuracy: 1e-3)

        let delays = try client.computeStagger(count: 5, delayMs: 40, startDelayMs: 0, from: .center)
        XCTAssertEqual(delays, [80, 40, 0, 40, 80])

        let tl = try client.evaluateTimeline(
            steps: [TimelineStepInput(track: "alpha", startMs: 0, durationMs: 200, from: 0, to: 1, easing: .linear)],
            timeMs: 100
        )
        XCTAssertEqual(tl.count, 1)
        XCTAssertEqual(tl[0].value, 0.5, accuracy: 1e-3)

        let decay = DecaySpec(decelerationPerMs: 0.998, stopVelocityEps: 0.5, maxVelocity: 20_000)
        XCTAssertGreaterThan(try client.decayProjectedDistance(spec: decay, velocity: 1000), 400)

        let rb = RubberBandSpec(c: 0.55, minViewport: 200)
        let vis = try client.evalRubberBand(spec: rb, raw: 100, viewport: 400)
        XCTAssertGreaterThan(vis, 0)
        XCTAssertLessThan(vis, 100)
        XCTAssertEqual(try client.evalRubberBandInverse(spec: rb, visual: vis, viewport: 400), 100, accuracy: 1e-2)

        try client.dragConfigure(
            config: DragConfig(
                axis: .x,
                bounds: DragBounds(minX: 0, maxX: 300, minY: 0, maxY: 0),
                elastic: rb,
                elasticViewport: 400,
                momentum: decay,
                spring: spring,
                snapPointsX: [0, 150, 300],
                snapPointsY: []
            ),
            initialX: 0,
            initialY: 0
        )
        _ = try client.dragBegin()
        let upd = try client.dragUpdate(translationX: 120, translationY: 0)
        XCTAssertTrue(upd.dragging)
        let rel = try client.dragRelease(velocityX: 600, velocityY: 0)
        XCTAssertFalse(rel.dragging)
        XCTAssertTrue(rel.settling)
        XCTAssertEqual(rel.targetX, 300, accuracy: 1e-3)
        try client.clear()
    }
}

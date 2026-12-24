import CNvAbi
import Darwin
import NativeViewHost
import NativeViewHostAbi
@testable import NativeViewWatchOS
import XCTest

/// The real `libnv_runtime` + `libnativeview_host_fixture_app` across the C ABI (no mock): the runtime
/// loads, hot-reloads, and rejects app modules itself (`load_app_module`), and props round-trip
/// through the app as an emitted `Custom` event. Libraries come from `NV_RUNTIME_LIB` /
/// `NV_HOST_FIXTURE_APP_LIB` (`scripts/check-suites.sh` builds and exports them).
final class NvLiveRuntimeTests: XCTestCase {
    private static func library(_ env: String) throws -> String {
        guard let path = ProcessInfo.processInfo.environment[env], !path.isEmpty else {
            throw XCTSkip("\(env) unset: `cargo build -p nativeview-runtime-cdylib -p nativeview-host-fixtures` and export it")
        }
        return path
    }

    private enum RuntimeLoadError: Error, CustomStringConvertible {
        case dlopenFailed(path: String, reason: String)
        case missingSymbol(path: String, symbol: String)

        var description: String {
            switch self {
            case let .dlopenFailed(path, reason): "dlopen(\(path)) failed: \(reason)"
            case let .missingSymbol(path, symbol): "dlsym(\(path), \(symbol)) returned nil"
            }
        }
    }

    /// The runtime's C API, `dlopen`ed once per process (the runtime is the host's library, unlike apps).
    /// Skips only when `NV_RUNTIME_LIB` is unset; fails if it is set but cannot be loaded.
    private static func runtimeApi() throws -> UnsafePointer<NvRuntimeApi> {
        let path = try library("NV_RUNTIME_LIB")
        guard let lib = dlopen(path, RTLD_NOW | RTLD_LOCAL) else {
            let reason = dlerror().map { String(cString: $0) } ?? "unknown error"
            throw RuntimeLoadError.dlopenFailed(path: path, reason: reason)
        }
        guard let sym = dlsym(lib, "nv_runtime_get_interface") else {
            throw RuntimeLoadError.missingSymbol(path: path, symbol: "nv_runtime_get_interface")
        }
        typealias GetInterface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        return try XCTUnwrap(unsafeBitCast(sym, to: GetInterface.self)(NV_RUNTIME_ABI_VERSION))
    }

    func testTheRuntimeLoadsReloadsAndRejectsAppModulesAndPropsRoundTrip() throws {
        let api = try Self.runtimeApi()
        let app = try Self.library("NV_HOST_FIXTURE_APP_LIB")
        XCTAssertTrue(NvRuntimeSession.isCompatible(api), "generated header and runtime agree")

        let controller = try NvSurfaceController(surfaceId: 7, dylibPath: app, runtimeApi: api, textMeasurer: nil)
        XCTAssertEqual(controller.resolutionSource, .dynamicLibrary)
        XCTAssertTrue(controller.isMounted)
        XCTAssertGreaterThan(controller.store.frameId, 0, "the loaded app published a scene")

        var received: [BatchEvent] = []
        controller.onEvent = { received.append($0) }
        XCTAssertTrue(controller.setProps(["count": 3, "label": "hi"]))
        XCTAssertEqual(received.map(\.record.isCustom), [true], "the app echoes new props as one custom event")
        XCTAssertEqual(received.first?.record.node, 1)
        XCTAssertFalse(controller.setProps(["label": "hi", "count": 3]), "canonical props dedupe")

        // Hot reload of the same file: the runtime stages a fresh copy and carries the state.
        try controller.reload(dylibPath: app)
        XCTAssertEqual(controller.resolutionSource, .dynamicLibrary)
        received.removeAll()
        XCTAssertTrue(controller.setProps(["count": 4]), "props are resent to the reloaded app")
        XCTAssertEqual(received.map(\.record.isCustom), [true], "the reloaded module runs")

        // A missing module is refused by the runtime and the running app keeps going.
        XCTAssertThrowsError(try controller.reload(dylibPath: "/nonexistent/libnv_missing_app.dylib"))
        XCTAssertTrue(controller.isMounted)
        received.removeAll()
        XCTAssertTrue(controller.setProps(["count": 5]))
        XCTAssertEqual(received.count, 1, "the previous module still answers")

        // The store mirrors the live scene's latest frame.
        XCTAssertEqual(try controller.session.withScene { $0.frameId }, controller.store.frameId)
        try controller.detach()
        XCTAssertFalse(controller.isMounted)
    }

    func testHitOutsetExpandsPointerHitAndPressInKitchenSink() throws {
        let api = try Self.runtimeApi()
        let app = try Self.library("NV_KITCHEN_SINK_LIB")
        let controller = try NvSurfaceController(surfaceId: 9, dylibPath: app, runtimeApi: api, textMeasurer: nil)
        defer { try? controller.detach() }
        controller.resize(CGSize(width: 1280, height: 4000), scale: 1)

        func info(testId: String) throws -> (id: NodeId, rect: CGRect)? {
            try controller.session.withScene { scene -> (id: NodeId, rect: CGRect)? in
                guard let dbg = scene.table(key: NvTables.DebugId.key) else { return nil }
                for i in 1 ..< scene.nodeCapacity where scene.isLive(i) {
                    guard let r = scene.tableRow(dbg, forNode: i),
                          let span = dbg.str(r, NvTables.DebugId.testId),
                          scene.text(span) == testId,
                          let id = scene.nodeId(at: i),
                          let box = scene.rect(i)
                    else { continue }
                    return (id, CGRect(x: CGFloat(box.x), y: CGFloat(box.y), width: CGFloat(box.width), height: CGFloat(box.height)))
                }
                return nil
            }
        }

        func textOf(testId: String) throws -> String {
            try controller.session.withScene { scene in
                guard let dbg = scene.table(key: NvTables.DebugId.key),
                      let txt = scene.table(key: NvTables.Text.key)
                else { return "" }
                for i in 1 ..< scene.nodeCapacity where scene.isLive(i) {
                    guard let dr = scene.tableRow(dbg, forNode: i),
                          let span = dbg.str(dr, NvTables.DebugId.testId),
                          scene.text(span) == testId,
                          let tr = scene.tableRow(txt, forNode: i),
                          let tspan = txt.str(tr, NvTables.Text.text)
                    else { continue }
                    return scene.text(tspan) ?? ""
                }
                return ""
            }
        }

        func click(_ p: CGPoint) {
            _ = controller.dispatchPointerRaw(.pointerDown, x: Float(p.x), y: Float(p.y), pointerId: 1, button: 0, buttons: 1, pointerType: 0)
            _ = controller.dispatchPointerRaw(.pointerUp, x: Float(p.x), y: Float(p.y), pointerId: 1, button: 0, buttons: 0, pointerType: 0)
        }

        // Navigate to Overlays.
        let nav = try XCTUnwrap(info(testId: "ks-nav-overlays"))
        click(CGPoint(x: nav.rect.midX, y: nav.rect.midY))

        let plain = try XCTUnwrap(info(testId: "ks-hit-plain"))
        let outset = try XCTUnwrap(info(testId: "ks-hit-outset"))
        XCTAssertEqual(plain.rect.width, outset.rect.width, accuracy: 1.0)
        XCTAssertEqual(plain.rect.height, outset.rect.height, accuracy: 1.0)

        let plainMiss = CGPoint(x: plain.rect.minX - 8, y: plain.rect.midY)
        let outsetHit = CGPoint(x: outset.rect.minX - 8, y: outset.rect.midY)
        let outsetMiss = CGPoint(x: outset.rect.minX - 16, y: outset.rect.midY)

        XCTAssertNotEqual(try controller.session.hitTestPainted(plainMiss), plain.id)
        XCTAssertEqual(try controller.session.hitTestPainted(outsetHit), outset.id)
        XCTAssertNotEqual(try controller.session.hitTestPainted(outsetMiss), outset.id)

        click(plainMiss)
        XCTAssertEqual(try textOf(testId: "ks-hit-plain-count"), "Presses: 0")

        click(outsetHit)
        XCTAssertEqual(try textOf(testId: "ks-hit-outset-count"), "Presses: 1")

        click(outsetMiss)
        XCTAssertEqual(try textOf(testId: "ks-hit-outset-count"), "Presses: 1")
    }

    func testAngularDragAndRotaryDialInKitchenSink() throws {
        let api = try Self.runtimeApi()
        let app = try Self.library("NV_KITCHEN_SINK_LIB")
        let controller = try NvSurfaceController(surfaceId: 10, dylibPath: app, runtimeApi: api, textMeasurer: nil)
        defer { try? controller.detach() }
        controller.resize(CGSize(width: 1280, height: 1200), scale: 1)
        XCTAssertTrue(controller.setProps(["section": "motion"]))

        func textOf(testId: String) throws -> String {
            try controller.session.withScene { scene in
                guard let dbg = scene.table(key: NvTables.DebugId.key),
                      let txt = scene.table(key: NvTables.Text.key)
                else { return "" }
                for i in 1 ..< scene.nodeCapacity where scene.isLive(i) {
                    guard let dr = scene.tableRow(dbg, forNode: i),
                          let span = dbg.str(dr, NvTables.DebugId.testId),
                          scene.text(span) == testId,
                          let tr = scene.tableRow(txt, forNode: i),
                          let tspan = txt.str(tr, NvTables.Text.text)
                    else { continue }
                    return scene.text(tspan) ?? ""
                }
                return ""
            }
        }

        func stepFrames(_ count: Int, startMs: inout UInt64) throws {
            for _ in 0 ..< count {
                startMs += 16
                _ = try controller.session.tickEx(dt: 1.0 / 60.0, nowMs: startMs)
            }
        }

        func scrollIntoView(testId: String) throws -> CGRect {
            // Find the node and its enclosing scroll container, scroll it into the 1200px viewport
            // (LottieCard / ParticlesCard sit above AngularDragCard in MotionSection), and return
            // its viewport-relative rect.
            let found: (scrollId: NodeId?, deltaY: CGFloat)? = try controller.session.withScene { scene in
                guard let dbg = scene.table(key: NvTables.DebugId.key) else { return nil }
                let scrollTable = scene.table(key: NvTables.Scroll.key)
                for i in 1 ..< scene.nodeCapacity where scene.isLive(i) {
                    guard let r = scene.tableRow(dbg, forNode: i),
                          let span = dbg.str(r, NvTables.DebugId.testId),
                          scene.text(span) == testId,
                          let box = scene.rect(i)
                    else { continue }
                    var cur = scene.row(i)?.parentId
                    var scrollId: NodeId? = nil
                    var curScrollY: CGFloat = 0
                    while let pid = cur, !pid.isNull, let pIdx = scene.index(of: pid) {
                        if let st = scrollTable, scene.tableRow(st, forNode: pIdx) != nil {
                            scrollId = pid
                            curScrollY += CGFloat(scene.scrollOffset(for: pid).y)
                            break
                        }
                        cur = scene.row(pIdx)?.parentId
                    }
                    let visualY = CGFloat(box.y) - curScrollY
                    let targetY: CGFloat = 200
                    let dy = (visualY < 40 || visualY + CGFloat(box.height) > 1160) ? (visualY - targetY) : 0
                    return (scrollId, dy)
                }
                return nil
            }
            if let f = found, let sid = f.scrollId, f.deltaY != 0 {
                _ = try controller.session.scroll(sid, dx: 0, dy: f.deltaY)
                controller.pump()
            }
            return try XCTUnwrap(controller.session.withScene { scene -> CGRect? in
                guard let dbg = scene.table(key: NvTables.DebugId.key) else { return nil }
                for i in 1 ..< scene.nodeCapacity where scene.isLive(i) {
                    guard let r = scene.tableRow(dbg, forNode: i),
                          let span = dbg.str(r, NvTables.DebugId.testId),
                          scene.text(span) == testId,
                          let box = scene.rect(i)
                    else { continue }
                    var sx: CGFloat = 0, sy: CGFloat = 0
                    var cur = scene.row(i)?.parentId
                    while let pid = cur, !pid.isNull, let pIdx = scene.index(of: pid) {
                        let off = scene.scrollOffset(for: pid)
                        sx += CGFloat(off.x); sy += CGFloat(off.y)
                        cur = scene.row(pIdx)?.parentId
                    }
                    return CGRect(x: CGFloat(box.x) - sx, y: CGFloat(box.y) - sy, width: CGFloat(box.width), height: CGFloat(box.height))
                }
                return nil
            })
        }

        var nowMs: UInt64 = EventRecord.nowUs() / 1000 + 1000
        try stepFrames(4, startMs: &nowMs)
        XCTAssertEqual(try textOf(testId: "ks-angular-bounded-value"), "£35")

        // 1. Bounded savings dial: drag across ±180° into rubber-band overscroll, verify CLAIMED outcome and spring rebound.
        let bounded = try scrollIntoView(testId: "ks-angular-bounded-dial")
        let r = min(bounded.width, bounded.height) * 0.38
        func pt(_ rect: CGRect, _ deg: CGFloat) -> CGPoint {
            let rad = deg * .pi / 180.0
            return CGPoint(x: rect.midX + r * cos(rad), y: rect.midY + r * sin(rad))
        }

        var p = pt(bounded, 145)
        let downOutcome = controller.dispatchPointerRaw(
            .pointerDown, x: Float(p.x), y: Float(p.y), pointerId: 1, button: 0, buttons: 1,
            pointerType: 2, timestampUs: nowMs * 1000
        )
        XCTAssertNotEqual(downOutcome & UInt32(NV_POINTER_OUTCOME_CLAIMED), 0, "dial must claim touch on down so UIScrollView does not steal drag")
        for i in 1 ... 20 {
            nowMs += 16
            p = pt(bounded, 145 + (455 - 145) * CGFloat(i) / 20.0)
            _ = controller.dispatchPointerRaw(
                .pointerMove, x: Float(p.x), y: Float(p.y), pointerId: 1, button: 0, buttons: 1,
                pointerType: 2, timestampUs: nowMs * 1000
            )
        }
        let overReadout = try textOf(testId: "ks-angular-bounded-readout")
        XCTAssertEqual(try textOf(testId: "ks-angular-bounded-value"), "£100")
        XCTAssertTrue(overReadout.contains("Overscroll: +"), "expected rubber-band overscroll: \(overReadout)")

        nowMs += 16
        _ = controller.dispatchPointerRaw(
            .pointerUp, x: Float(p.x), y: Float(p.y), pointerId: 1, button: 0, buttons: 0,
            pointerType: 2, timestampUs: nowMs * 1000
        )
        try stepFrames(60, startMs: &nowMs)
        let settledReadout = try textOf(testId: "ks-angular-bounded-readout")
        XCTAssertEqual(try textOf(testId: "ks-angular-bounded-value"), "£100")
        XCTAssertFalse(settledReadout.contains("Overscroll:"), "expected rebound settled: \(settledReadout)")

        // 2. Unbounded inertial spinner: fast flick across ±180° coasts after release.
        let spinner = try scrollIntoView(testId: "ks-angular-spinner-dial")
        var sp = pt(spinner, 140)
        _ = controller.dispatchPointerRaw(
            .pointerDown, x: Float(sp.x), y: Float(sp.y), pointerId: 2, button: 0, buttons: 1,
            pointerType: 2, timestampUs: nowMs * 1000
        )
        for i in 1 ... 6 {
            nowMs += 12
            sp = pt(spinner, 140 + (260 - 140) * CGFloat(i) / 6.0)
            _ = controller.dispatchPointerRaw(
                .pointerMove, x: Float(sp.x), y: Float(sp.y), pointerId: 2, button: 0, buttons: 1,
                pointerType: 2, timestampUs: nowMs * 1000
            )
        }
        nowMs += 12
        _ = controller.dispatchPointerRaw(
            .pointerUp, x: Float(sp.x), y: Float(sp.y), pointerId: 2, button: 0, buttons: 0,
            pointerType: 2, timestampUs: nowMs * 1000
        )
        let immediate = try textOf(testId: "ks-angular-spinner-readout")
        try stepFrames(60, startMs: &nowMs)
        let afterCoast = try textOf(testId: "ks-angular-spinner-readout")
        func parseTotal(_ s: String) -> Int {
            guard let r = s.range(of: "Total:") else { return 0 }
            let tail = s[r.upperBound...].trimmingCharacters(in: .whitespaces)
            guard let deg = tail.firstIndex(of: "°") else { return 0 }
            return Int(tail[..<deg].trimmingCharacters(in: .whitespaces)) ?? 0
        }
        XCTAssertGreaterThan(parseTotal(afterCoast), parseTotal(immediate) + 20, "expected coasting: \(immediate) -> \(afterCoast)")
    }
}

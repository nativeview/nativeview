import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewStandardSwift
@testable import NativeViewWatchOS
import SwiftUI
import XCTest

#if os(macOS)
import AppKit

/// Live `libnv_runtime` + kitchen sink in the SwiftUI host: pressing "+£2.50" on the Overview
/// typography card rolls the balance's changed digits (`TransitionText`). While they roll the
/// leaving and arriving glyphs are both mounted (each glyph is its own paragraph after a
/// zero-width strut) and the published scene moves them; once settled the leaving ones are gone.
/// `NV_QA_OUT_DIR` saves `NvSceneCanvasView` renders at rest, mid-roll and settled.
final class NvRollingBalanceTests: XCTestCase {
    private static func builtLibrary(env: String, stem: String) -> String? {
        if let fromEnv = ProcessInfo.processInfo.environment[env], !fromEnv.isEmpty,
           FileManager.default.fileExists(atPath: fromEnv) {
            return fromEnv
        }
        var url = URL(fileURLWithPath: #filePath).deletingLastPathComponent()
        for _ in 0..<8 {
            if FileManager.default.fileExists(atPath: url.appendingPathComponent("Cargo.lock").path) {
                let candidate = url.appendingPathComponent("target/debug/lib\(stem).dylib").path
                return FileManager.default.fileExists(atPath: candidate) ? candidate : nil
            }
            url.deleteLastPathComponent()
        }
        return nil
    }

    @MainActor
    func testKitchenSinkBalanceDigitsRoll() throws {
        guard let rtPath = Self.builtLibrary(env: "NV_RUNTIME_LIB", stem: "nv_runtime"),
              let ksPath = Self.builtLibrary(env: "NV_KITCHEN_SINK_LIB", stem: "nativeview_example_kitchen_sink")
        else {
            throw XCTSkip("libnv_runtime.dylib / libnativeview_example_kitchen_sink.dylib not built")
        }
        guard let lib = dlopen(rtPath, RTLD_NOW | RTLD_LOCAL), let sym = dlsym(lib, "nv_runtime_get_interface") else {
            XCTFail("Failed to load libnv_runtime at \(rtPath)")
            return
        }
        typealias GetIface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetIface.self)(NV_RUNTIME_ABI_VERSION))
        let controller = try NvSurfaceController(
            dylibPath: ksPath, runtimeApi: api, components: NvStandardComponents.makeRegistry())
        let viewport = CGSize(width: 960, height: 2600)
        controller.resize(viewport, scale: 1.0)

        func frames(_ seconds: TimeInterval) {
            let end = Date().addingTimeInterval(seconds)
            while Date() < end {
                RunLoop.main.run(until: Date().addingTimeInterval(1.0 / 60.0))
                controller.pump()
            }
        }
        /// Glyph paragraphs showing `glyph`.
        func glyphs(_ glyph: String) -> Int {
            controller.store.withTables { t in
                (1..<t.scene.nodeCapacity).filter { t.scene.isLive($0) && t.text($0) == "\u{200B}\(glyph)" }.count
            } ?? 0
        }
        /// Nodes the published scene shows part-transparent (glyphs fading mid-roll; other cards
        /// have translucent nodes at rest too).
        func moving() -> Int {
            controller.store.withTables { t in
                (1..<t.scene.nodeCapacity).filter { t.scene.isLive($0) && t.opacity($0) > 0.01 && t.opacity($0) < 0.99 }.count
            } ?? 0
        }
        let qaDir = ProcessInfo.processInfo.environment["NV_QA_OUT_DIR"]
        _ = NSApplication.shared
        func capture(_ name: String) throws {
            guard let qaDir, !qaDir.isEmpty else { return }
            try FileManager.default.createDirectory(atPath: qaDir, withIntermediateDirectories: true)
            let host = NSHostingView(rootView: NvSceneCanvasView(controller: controller, backgroundColor: .black)
                .frame(width: viewport.width, height: viewport.height))
            host.frame = CGRect(origin: .zero, size: viewport)
            if let rep = host.bitmapImageRepForCachingDisplay(in: host.bounds) {
                host.cacheDisplay(in: host.bounds, to: rep)
                if let png = rep.representation(using: .png, properties: [:]) {
                    try png.write(to: URL(fileURLWithPath: qaDir).appendingPathComponent(name))
                }
            }
        }

        frames(1.0)
        let twos = glyphs("2"), fives = glyphs("5")
        XCTAssertEqual(twos, 2, "£32.50 in the tabular and the proportional balance")
        XCTAssertEqual(fives, 2)
        let restMoving = moving()
        try capture("swiftui-rolling-0-rest.png")

        let add: NodeId? = controller.store.withTables { t -> NodeId? in
            for i in 1..<t.scene.nodeCapacity where t.scene.isLive(i) && t.text(i) == "+£2.50" {
                return t.scene.nodeId(at: i)
            }
            return nil
        } ?? nil
        let addNode = try XCTUnwrap(add, "the +£2.50 button is mounted")
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId, nodeId: addNode.raw, timestampUs: NvEvent.nowUs(), kind: .press,
            payload: .point(x: 4, y: 4)))
        frames(0.02)
        // £32.50 → £35.00: the leaving 2s and the arriving 5s are mounted together and moving.
        XCTAssertEqual(glyphs("2"), 2, "the leaving 2s are still rolling out")
        XCTAssertEqual(glyphs("5"), 4, "the arriving 5s next to the leaving cents 5s")
        XCTAssertGreaterThan(moving(), restMoving, "glyphs are mid-fade")
        try capture("swiftui-rolling-1-mid.png")
        frames(0.03)
        try capture("swiftui-rolling-2-mid.png")
        for _ in 0..<40 where glyphs("2") != 0 || moving() != restMoving {
            frames(0.1)
        }
        XCTAssertEqual(glyphs("2"), 0, "the leaving digits are unmounted once settled")
        XCTAssertEqual(glyphs("5"), 2)
        XCTAssertEqual(moving(), restMoving)
        try capture("swiftui-rolling-3-done.png")
    }
}
#endif

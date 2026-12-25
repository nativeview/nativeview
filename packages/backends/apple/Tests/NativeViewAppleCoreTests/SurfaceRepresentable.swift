#if !os(watchOS)
import CNvAbi
import Darwin
import NativeViewApple
import NativeViewAppleSurface
import NativeViewHost
import SwiftUI
import XCTest

final class NvAppleSurfaceRepresentableTests: XCTestCase {
    @MainActor
    func testRepresentableDeduplicatesCanonicalPropsAndTearsDownCleanly() {
        let repA = NvAppleSurfaceRepresentable(
            componentName: "NvCounter",
            props: ["b": 2, "a": "hello"]
        )
        let repB = NvAppleSurfaceRepresentable(
            componentName: "NvCounter",
            props: ["a": "hello", "b": 2]
        )
        XCTAssertNotNil(repA.propsBytes)
        XCTAssertEqual(repA.propsBytes, repB.propsBytes)

        let view = NvAppleSurfaceView(frame: CGRect(x: 0, y: 0, width: 320, height: 240))
        view.teardownNvSession()
    }

    @MainActor
    func testLiveRuntimeLoadsFixtureAppThroughAppleSurface() throws {
        guard
            let rtPath = ProcessInfo.processInfo.environment["NV_RUNTIME_LIB"], !rtPath.isEmpty,
            let appPath = ProcessInfo.processInfo.environment["NV_HOST_FIXTURE_APP_LIB"], !appPath.isEmpty
        else {
            throw XCTSkip("NV_RUNTIME_LIB / NV_HOST_FIXTURE_APP_LIB unset")
        }
        guard let lib = dlopen(rtPath, RTLD_NOW | RTLD_LOCAL) else {
            let reason = dlerror().map { String(cString: $0) } ?? "unknown error"
            XCTFail("dlopen(\(rtPath)) failed: \(reason)")
            return
        }
        guard let sym = dlsym(lib, "nv_runtime_get_interface") else {
            XCTFail("dlsym(nv_runtime_get_interface) failed")
            return
        }
        typealias GetInterface = @convention(c) (UInt32) -> UnsafePointer<NvRuntimeApi>?
        let api = try XCTUnwrap(unsafeBitCast(sym, to: GetInterface.self)(NV_RUNTIME_ABI_VERSION))
        nv_apple_set_runtime_api_override(api)
        defer { nv_apple_set_runtime_api_override(nil) }

        let view = NvAppleSurfaceView(frame: CGRect(x: 0, y: 0, width: 400, height: 300))
        defer { view.teardownNvSession() }

        try view.loadNvDylib(atPath: appPath, surfaceId: 7)
        view.renderNvFrame()
        // Reactive work renders after a wake of the runtime, delivered through the main queue.
        for _ in 0 ..< 200 where view.nvNodeCount == 0 {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01))
        }
        XCTAssertGreaterThan(view.nvNodeCount, 0, "fixture app must reconcile native views on Apple surface")
    }
}
#endif

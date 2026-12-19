import CNvAbi
import Darwin
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMediaFitDirect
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

private func plainFraming(_ fit: ImageFit) -> Framing {
    Framing(
        fit: fit,
        position: ObjectPosition(x: 0.5, y: 0.5),
        viewBox: ViewBox(x: 0.0, y: 0.0, w: 1.0, h: 1.0)
    )
}

final class MediaFitClientTests: XCTestCase {
    func testMediaFitClientOverLiveLibNvRuntimeAndRustModule() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_MEDIA_FIT_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_media_fit.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build media-fit` to run live libnv_runtime MediaFitClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let mediaFitMod = try MediaFitModule.load(path: modulePath)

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
            mediaFitMod.unregister()
        }
        let client = MediaFitClient(transport: router)

        // 1. Cover placement
        let cover = try client.computePlacement(
            dstX: 0, dstY: 0, dstW: 100, dstH: 100,
            imgW: 200, imgH: 100, framing: plainFraming(.cover)
        )
        XCTAssertEqual(cover?.srcX, 50)
        XCTAssertEqual(cover?.srcW, 100)
        XCTAssertEqual(cover?.dstW, 100)
        XCTAssertEqual(cover?.dstH, 100)

        // 2. ViewBox crop + ObjectPosition.top
        let cropFraming = Framing(
            fit: .contain,
            position: ObjectPosition(x: 0.5, y: 0.0),
            viewBox: ViewBox(x: 0.0, y: 0.0, w: 0.5, h: 0.5)
        )
        let cropped = try client.computePlacement(
            dstX: 0, dstY: 0, dstW: 100, dstH: 100,
            imgW: 200, imgH: 100, framing: cropFraming
        )
        XCTAssertEqual(cropped?.srcW, 100)
        XCTAssertEqual(cropped?.srcH, 50)
        XCTAssertEqual(cropped?.dstY, 0)
        XCTAssertEqual(cropped?.dstH, 50)

        // Invalid dimensions return nil
        XCTAssertNil(try client.computePlacement(
            dstX: 0, dstY: 0, dstW: 0, dstH: 100,
            imgW: 200, imgH: 100, framing: plainFraming(.cover)
        ))

        // 3. computePlacementScaled
        let scaled = try client.computePlacementScaled(
            dstX: 0, dstY: 0, dstW: 100, dstH: 100,
            natW: 400, natH: 200, decW: 200, decH: 100,
            framing: plainFraming(.cover)
        )
        XCTAssertEqual(scaled?.srcX, 50)
        XCTAssertEqual(scaled?.srcW, 100)

        // 4. computeScaledDimensions
        let dims = try client.computeScaledDimensions(natW: 4000, natH: 2000, maxEdge: 512)
        XCTAssertEqual(dims, ScaledDimensions(width: 512, height: 256))

        // 5. resolveSamplingMode
        XCTAssertEqual(
            try client.resolveSamplingMode(sampling: .auto, isExact: false, isMinifying: true),
            .trilinear
        )
        XCTAssertEqual(
            try client.resolveSamplingMode(sampling: .high, isExact: false, isMinifying: false),
            .cubic
        )

        // 6. computeMatrixSamplingFlags
        let flags = try client.computeMatrixSamplingFlags(
            m00: 1, m10: 0, m01: 0, m11: 1, m30: 0, m31: 0, m33: 1,
            dstW: 64, dstH: 64, srcW: 64, srcH: 64, allowExact: true
        )
        XCTAssertEqual(flags, MatrixSamplingFlags(isExact: true, isMinifying: false))

        // 7. parseImageFit & parseImageSampling
        XCTAssertEqual(try client.parseImageFit("  SCALE-DOWN "), .scaleDown)
        XCTAssertNil(try client.parseImageFit("unknown"))
        XCTAssertEqual(try client.parseImageSampling("pixelated"), .nearest)
        XCTAssertNil(try client.parseImageSampling("bogus"))

        // 8. Malformed wire rejected
        XCTAssertThrowsError(
            try router.invokeSync(
                serviceId: MediaFitDirectConstants.serviceId,
                methodId: MediaFitDirectConstants.methodComputePlacement,
                request: [1, 2, 3]
            )
        )
    }
}

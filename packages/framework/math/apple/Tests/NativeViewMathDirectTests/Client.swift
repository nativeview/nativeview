import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewMathDirect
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

final class MathClientTests: XCTestCase {
    func testLiveRuntimeMathClient() throws {
        let env = ProcessInfo.processInfo.environment
        let repoRoot = findRepoRoot()
        let runtimePath = env["NV_RUNTIME_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnv_runtime.dylib").path
        let modulePath = env["NV_MATH_LIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? env["NV_MATH_DYLIB"].flatMap { $0.isEmpty ? nil : $0 }
            ?? repoRoot?.appendingPathComponent("target/debug/libnativeview_math.dylib").path

        guard let runtimePath, FileManager.default.fileExists(atPath: runtimePath),
              let modulePath, FileManager.default.fileExists(atPath: modulePath)
        else {
            throw XCTSkip("Run `cargo xtask module build math` to run live libnv_runtime MathClient test")
        }

        guard let rtLib = dlopen(runtimePath, RTLD_NOW | RTLD_GLOBAL) else {
            XCTFail("dlopen(\(runtimePath)) failed: \(dlerror().map { String(cString: $0) } ?? "unknown")")
            return
        }
        let mathMod = try MathModule.load(path: modulePath)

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
            mathMod.unregister()
        }
        let client = MathClient(transport: router)

        // 1. texToSvg (quadratic formula)
        let svgCfg = MathSvgConfig(
            display: .display,
            fontSize: 20.0,
            color: "#1e293b",
            padding: 4.0
        )
        let rendered = try client.texToSvg(
            tex: #"x = \frac{-b \pm \sqrt{b^2 - 4ac}}{2a}"#,
            config: svgCfg
        )
        XCTAssertTrue(rendered.svg.hasPrefix("<svg "))
        XCTAssertTrue(rendered.svg.hasSuffix("</svg>"))
        XCTAssertGreaterThan(rendered.width, 0)
        XCTAssertGreaterThan(rendered.height, 0)
        XCTAssertGreaterThan(rendered.baseline, 0)
        XCTAssertTrue(rendered.spoken.contains("square root of"))
        XCTAssertTrue(rendered.diagnostics.isEmpty)

        // 2. Inline vs Display
        let inlineSvg = try client.texToSvg(
            tex: #"\frac{a}{b}"#,
            config: MathSvgConfig(display: .inline, fontSize: 20.0, color: "currentColor", padding: 2.0)
        )
        let displaySvg = try client.texToSvg(
            tex: #"\frac{a}{b}"#,
            config: MathSvgConfig(display: .display, fontSize: 20.0, color: "currentColor", padding: 2.0)
        )
        XCTAssertLessThanOrEqual(inlineSvg.height, displaySvg.height)

        // 3. texToSpokenText
        let spoken = try client.texToSpokenText(#"e^{i\pi} + 1 = 0"#)
        XCTAssertTrue(spoken.contains("pi"))

        // 4. validateTex
        XCTAssertTrue(try client.validateTex(#"\sum_{i=1}^{n} i^2"#).isEmpty)
        let badDiags = try client.validateTex(#"\frac{1"#)
        XCTAssertFalse(badDiags.isEmpty)

        // 5. Malformed wire rejected
        XCTAssertThrowsError(
            try router.invokeSync(
                serviceId: MathDirectConstants.serviceId,
                methodId: MathDirectConstants.methodTexToSvg,
                request: [0xFF, 0xFF]
            )
        )
    }
}

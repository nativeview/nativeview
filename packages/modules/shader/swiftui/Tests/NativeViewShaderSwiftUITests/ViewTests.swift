import NativeViewShaderApple
import NativeViewShaderSwiftUI
import XCTest

final class NvShaderSwiftUITests: XCTestCase {
    @MainActor
    func testStandaloneNvShaderRendersAllBuiltinPresets() {
        let renderer = NvShaderMetalRenderer(forceCpuFallback: true)
        for preset in NvShaderPreset.builtins {
            let view = NvShader(
                preset: preset,
                timeS: 0.5,
                animate: false,
                clipToBounds: true,
                cornerRadius: 16,
                continuousCorners: true,
                renderer: renderer
            )
            XCTAssertFalse(view.isRunning)
            let img = view.renderFrame(width: 24, height: 24)
            XCTAssertNotNil(img, "expected rendered CGImage for preset \(preset)")
            XCTAssertEqual(img?.width, 24)
            XCTAssertEqual(img?.height, 24)
        }
    }

    @MainActor
    func testStandaloneNvShaderAnimateAndPausedFlags() {
        let running = NvShader(preset: .auroraGlow, animate: true, paused: false)
        XCTAssertTrue(running.isRunning)
        let paused = NvShader(preset: .auroraGlow, animate: true, paused: true)
        XCTAssertFalse(paused.isRunning)
        let staticShader = NvShader(preset: .meshGradient, animate: false, paused: false)
        XCTAssertFalse(staticShader.isRunning)
    }
}

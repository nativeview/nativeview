import XCTest
@testable import NativeViewParticlesApple
import NativeViewParticlesAppleCore

final class ParticlesPropsTests: XCTestCase {
    @MainActor
    func testNativeCAEmitterLayerBurstAndPassThroughHitTest() {
        let view = NvAppleParticlesView(frame: CGRect(x: 0, y: 0, width: 320, height: 240))
        #if os(macOS)
        XCTAssertNil(view.hitTest(NSPoint(x: 100, y: 100)), "Particles overlay must pass hits through")
        #elseif canImport(UIKit) && !os(watchOS)
        XCTAssertFalse(view.isUserInteractionEnabled)
        XCTAssertFalse(view.point(inside: CGPoint(x: 100, y: 100), with: nil))
        #endif

        let props = NvParticlesProps(
            shape: .confetti,
            emitterShape: .line,
            mode: .burst,
            flags: 0,
            burstSeq: 1,
            count: 72
        )
        view.apply(props.toCParams(baseOpacity: 1.0, visible: true))
        XCTAssertEqual(view.nvLastBurstSeq, 1)
        XCTAssertEqual(view.nvActiveCellCount, 6)
        XCTAssertEqual(view.nvEmitterLayer.emitterCells?.count, 6)
        XCTAssertGreaterThan(view.nvEffectiveBirthRate, 0)

        // Reduced motion caps count and disables velocity/gravity.
        let reducedProps = NvParticlesProps(
            shape: .confetti,
            mode: .burst,
            flags: UInt32(NvParticlesPolicy.particlesFlagReducedMotion),
            burstSeq: 2,
            count: 100
        )
        XCTAssertTrue(reducedProps.isReducedMotion)
        XCTAssertEqual(reducedProps.effectiveCount, UInt32(NvParticlesPolicy.particlesReducedMotionMaxCount))
        view.apply(reducedProps.toCParams(baseOpacity: 1.0, visible: true))
        XCTAssertTrue(view.nvUsingReducedMotion)
        XCTAssertEqual(view.nvEmitterLayer.emitterCells?.first?.velocity, 0)
        XCTAssertEqual(view.nvEmitterLayer.emitterCells?.first?.yAcceleration, 0)
    }
}

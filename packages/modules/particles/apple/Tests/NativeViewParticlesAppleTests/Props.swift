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

        let props = NvParticlesProps.confetti(burstSeq: 1)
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

    @MainActor
    func testPresetsAndStandaloneSwiftUIViewConstruction() {
        let confetti = NvParticlesProps.confetti(burstSeq: 3)
        XCTAssertEqual(confetti.shape, .confetti)
        XCTAssertEqual(confetti.emitterShape, .line)
        XCTAssertEqual(confetti.count, 72)
        XCTAssertEqual(confetti.palette, NvParticlesProps.confettiPalette)

        let sparkles = NvParticlesProps.sparkles(burstSeq: 1)
        XCTAssertEqual(sparkles.shape, .sparkle)
        XCTAssertEqual(sparkles.emitterShape, .circle)
        XCTAssertEqual(sparkles.palette, NvParticlesProps.sparklePalette)

        let celebration = NvParticlesProps.celebrationBurst(burstSeq: 2)
        XCTAssertEqual(celebration.shape, .star)
        XCTAssertEqual(celebration.spreadDeg, 360.0)

        let coins = NvParticlesProps.coinBurst(burstSeq: 4)
        XCTAssertEqual(coins.shape, .circle)
        XCTAssertEqual(coins.gravity, 680.0)
        XCTAssertEqual(coins.palette, NvParticlesProps.coinPalette)

        let standalone = NvParticles(preset: .confetti, burstSeq: 5, reducedMotion: true, clipToBounds: true)
        XCTAssertEqual(standalone.props.burstSeq, 5)
        XCTAssertTrue(standalone.props.isReducedMotion)
        XCTAssertTrue(standalone.props.clipsToBounds)
        XCTAssertEqual(standalone.opacity, 1.0)
    }
}

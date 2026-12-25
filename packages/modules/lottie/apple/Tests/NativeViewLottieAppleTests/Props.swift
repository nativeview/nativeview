import Foundation
import NativeViewLottieApple
import NativeViewLottieAppleCore
import NativeViewLottieDirect
import XCTest

private func makeMinimalLottieAsset(
    hash: UInt64 = 0x1234_5678_9ABC_DEF0,
    width: Float = 120.0,
    height: Float = 80.0,
    fps: Float = 60.0,
    inFrame: Float = 0.0,
    outFrame: Float = 60.0
) -> Data {
    let words: [UInt32] = [
        0x4E56_4C54, // NVLT magic
        1,           // version
        UInt32(truncatingIfNeeded: hash),
        UInt32(truncatingIfNeeded: hash >> 32),
        width.bitPattern,
        height.bitPattern,
        fps.bitPattern,
        inFrame.bitPattern,
        outFrame.bitPattern,
        0, // layer_count
        0, // shape_count
        0, // track_count
        0, // keyframe_count
        0, // path_kf_count
        0, // float_count
        1, // comp_count
        // comp[0]: first_layer = 0, layer_count = 0
        0,
        0,
    ]
    var data = Data(capacity: words.count * 4)
    for w in words {
        var le = w.littleEndian
        withUnsafeBytes(of: &le) { data.append(contentsOf: $0) }
    }
    return data
}

final class NvLottiePropsTests: XCTestCase {
    func testDefaultsAndClamping() {
        let defaults = NvLottieProps()
        XCTAssertEqual(defaults.assetId, 0)
        XCTAssertTrue(defaults.playing)
        XCTAssertEqual(defaults.loopMode, .loop)
        XCTAssertEqual(defaults.fit, .contain)
        XCTAssertEqual(defaults.flags, 0)
        XCTAssertEqual(defaults.speed, 1.0)
        XCTAssertEqual(defaults.progress, -1.0)
        XCTAssertEqual(defaults.startFrame, -1.0)
        XCTAssertEqual(defaults.endFrame, -1.0)
        XCTAssertEqual(defaults.reducedMotionFrame, -1.0)
        XCTAssertEqual(defaults.playSeq, 0)
        XCTAssertFalse(defaults.hasScrub)
        XCTAssertFalse(defaults.isReducedMotion)

        let p = NvLottieProps(speed: 99.0, progress: 0.5)
        XCTAssertEqual(p.speed, 16.0)
        XCTAssertTrue(p.hasScrub)
        XCTAssertFalse(p.isReducedMotion)

        let rm = NvLottieProps(flags: UInt32(NvLottiePolicy.lottieFlagReducedMotion))
        XCTAssertTrue(rm.isReducedMotion)
    }

    func testRejectsEmptyOrCorruptAssetBytes() {
        let bad = Data([0, 1, 2, 3])
        let ok = bad.withUnsafeBytes { raw -> Bool in
            guard let ptr = raw.baseAddress?.assumingMemoryBound(to: UInt8.self) else { return false }
            return nv_apple_lottie_header_info(ptr, raw.count, nil, nil, nil, nil, nil)
        }
        XCTAssertFalse(ok)
    }

    #if !os(watchOS)
    @MainActor
    func testAppleLottieViewOnCompleteInOnceModeAndReplay() {
        let asset = makeMinimalLottieAsset(fps: 60.0, inFrame: 0.0, outFrame: 6.0)
        let view = NvAppleLottieView(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
        view.nvIgnoresSystemReducedMotionForTesting = true

        var completions = 0
        view.nvOnComplete = {
            completions += 1
        }

        // Start in Once mode (6 frames @ 60fps = 0.1s).
        let onceProps = NvLottieProps(playing: true, loopMode: .once, speed: 1.0, playSeq: 0)
        view.apply(onceProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset)
        XCTAssertEqual(completions, 0)
        XCTAssertFalse(view.nvDisplayLinkActive) // Detached from window -> 0 Hz idle

        // Step halfway (0.05s = 3 frames): not yet complete.
        view.step(forTestingDeltaSeconds: 0.05)
        XCTAssertEqual(completions, 0)
        XCTAssertEqual(view.nvCurrentFrame, 3.0, accuracy: 0.01)

        // Step to completion (0.06s -> reaches frame 6).
        view.step(forTestingDeltaSeconds: 0.06)
        XCTAssertEqual(completions, 1)
        XCTAssertEqual(view.nvCurrentFrame, 6.0, accuracy: 0.01)

        // Further ticks after completion do not re-fire onComplete.
        view.step(forTestingDeltaSeconds: 0.05)
        XCTAssertEqual(completions, 1)

        // Incrementing playSeq restarts Once playback and fires onComplete again.
        let replayProps = NvLottieProps(playing: true, loopMode: .once, speed: 1.0, playSeq: 1)
        view.apply(replayProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset)
        XCTAssertEqual(view.nvCurrentFrame, 0.0, accuracy: 0.01)
        view.step(forTestingDeltaSeconds: 0.1)
        XCTAssertEqual(completions, 2)
    }

    @MainActor
    func testAppleLottieViewLoopModeDoesNotFireOnComplete() {
        let asset = makeMinimalLottieAsset(fps: 60.0, inFrame: 0.0, outFrame: 6.0)
        let view = NvAppleLottieView(frame: CGRect(x: 0, y: 0, width: 120, height: 80))
        view.nvIgnoresSystemReducedMotionForTesting = true

        var completions = 0
        view.nvOnComplete = {
            completions += 1
        }

        let loopProps = NvLottieProps(playing: true, loopMode: .loop, speed: 1.0)
        view.apply(loopProps.toCParams(baseOpacity: 1.0, visible: true), assetData: asset)
        for _ in 0..<5 {
            view.step(forTestingDeltaSeconds: 0.05)
        }
        XCTAssertEqual(completions, 0)
    }
    #endif
}

import Foundation
import NativeViewLottieApple
import NativeViewLottieAppleCore
import XCTest

final class NvLottiePropsTests: XCTestCase {
    func testDefaultsAndClamping() {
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
}

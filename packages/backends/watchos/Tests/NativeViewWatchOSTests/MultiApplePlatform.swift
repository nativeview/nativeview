import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS
import SwiftUI
import XCTest

final class NvMultiApplePlatformTests: XCTestCase {
    func testAppleDeviceProfilesAcrossAllFiveApplePlatforms() {
        XCTAssertEqual(NvApplePlatform.allCases.count, 5)
        XCTAssertEqual(NvAppleDeviceProfile.current.platform, NvApplePlatform.current)

        let mac = NvAppleDeviceProfile.forPlatform(.macOS)
        XCTAssertTrue(mac.supportsPointer)
        XCTAssertTrue(mac.supportsWebView)
        XCTAssertFalse(mac.isTenFootUI)
        XCTAssertFalse(mac.isCompactWatch)
        XCTAssertFalse(mac.isSpatial)

        let ios = NvAppleDeviceProfile.forPlatform(.iOS)
        XCTAssertTrue(ios.supportsTouch)
        XCTAssertTrue(ios.supportsWebView)
        XCTAssertEqual(ios.recommendedMinimumHitTargetPt, 44.0)

        let tv = NvAppleDeviceProfile.forPlatform(.tvOS)
        XCTAssertTrue(tv.isTenFootUI)
        XCTAssertTrue(tv.supportsSiriRemote)
        XCTAssertFalse(tv.supportsWebView)
        XCTAssertFalse(tv.supportsTouch)
        XCTAssertEqual(tv.defaultOverscanRatio, 0.05, accuracy: 1e-6)
        XCTAssertEqual(tv.recommendedMinimumHitTargetPt, 66.0)

        let watch = NvAppleDeviceProfile.forPlatform(.watchOS)
        XCTAssertTrue(watch.isCompactWatch)
        XCTAssertTrue(watch.supportsDigitalCrown)
        XCTAssertTrue(watch.supportsTouch)
        XCTAssertFalse(watch.supportsWebView)
        XCTAssertEqual(watch.recommendedMinimumHitTargetPt, 38.0)

        let vision = NvAppleDeviceProfile.forPlatform(.visionOS)
        XCTAssertTrue(vision.isSpatial)
        XCTAssertTrue(vision.supportsPointer)
        XCTAssertTrue(vision.supportsTouch)
        XCTAssertTrue(vision.supportsWebView)
        XCTAssertEqual(vision.recommendedMinimumHitTargetPt, 60.0)
    }

    func testTvOsSiriRemoteKeyNamesAndOverscanInsets() throws {
        let cases: [(NvTvRemoteCommand, String)] = [
            (.up, "ArrowUp"),
            (.down, "ArrowDown"),
            (.left, "ArrowLeft"),
            (.right, "ArrowRight"),
            (.select, "Select"),
            (.playPause, "MediaPlayPause"),
        ]

        for (command, expectedKey) in cases {
            XCTAssertEqual(command.keyName, expectedKey)
        }

        // 5% title-safe overscan on 1080p tvOS logical viewport (1920x1080) => 96pt H / 54pt V.
        let insets1080 = NvTvOverscanInsets.forViewport(size: CGSize(width: 1920, height: 1080))
        XCTAssertEqual(insets1080.leading, 96, accuracy: 1e-4)
        XCTAssertEqual(insets1080.trailing, 96, accuracy: 1e-4)
        XCTAssertEqual(insets1080.top, 54, accuracy: 1e-4)
        XCTAssertEqual(insets1080.bottom, 54, accuracy: 1e-4)

        let invalid = NvTvOverscanInsets.forViewport(size: CGSize(width: CGFloat.nan, height: -20), ratio: .infinity)
        XCTAssertEqual(invalid, NvTvOverscanInsets(top: 0, leading: 0, bottom: 0, trailing: 0))
    }

    func testWatchOsDigitalCrownDeltaConversion() {
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: 0.0, to: 1.5),
            36.0,
            accuracy: 1e-4
        )
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: 4.0, to: 2.0, pointsPerDetent: 16.0),
            -32.0,
            accuracy: 1e-4
        )
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: 1.0, to: 1.0),
            0.0,
            accuracy: 1e-4
        )
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: .nan, to: 1.0),
            0.0,
            accuracy: 1e-4
        )
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: 0.0, to: .infinity),
            0.0,
            accuracy: 1e-4
        )
        XCTAssertEqual(
            NvWatchCrownScrollMapper.scrollDeltaPoints(from: 0.0, to: 2.0, pointsPerDetent: -10.0),
            0.0,
            accuracy: 1e-4
        )
        XCTAssertGreaterThan(NvWatchCrownScrollMapper.watchDeviceScreenScale, 0)
    }
}

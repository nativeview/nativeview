import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSwiftUI
import SwiftUI
import XCTest

private final class StaticMockCounter: @unchecked Sendable {
    static let shared = StaticMockCounter()
    private let lock = NSLock()
    var createCount = 0
    var destroyCount = 0
    var lastSurfaceId: UInt32 = 0

    func reset() {
        lock.lock()
        createCount = 0
        destroyCount = 0
        lastSurfaceId = 0
        lock.unlock()
    }

    func onCreate(_ surfaceId: UInt32) -> NvAppHandle? {
        lock.lock()
        createCount += 1
        lastSurfaceId = surfaceId
        let ptr = UnsafeMutableRawPointer(bitPattern: 0x5000 + createCount * 16)!
        lock.unlock()
        return ptr
    }

    func onDestroy(_ handle: NvAppHandle?) {
        guard handle != nil else { return }
        lock.lock()
        destroyCount += 1
        lock.unlock()
    }
}

private enum StaticMockVtable {
    static let surfaceApi: UnsafePointer<NvSurfaceApi> = {
        let ptr = UnsafeMutablePointer<NvSurfaceApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvSurfaceApi(
                create: { sid in StaticMockCounter.shared.onCreate(sid) },
                destroy: { handle in StaticMockCounter.shared.onDestroy(handle) },
                render: { _, _ in NvBufferSlice(ptr: nil, len: 0) },
                dispatch_events: { _, _ in 0 },
                poll_work: nil,
                set_wake_callback: nil
            )
        )
        return UnsafePointer(ptr)
    }()

    static let layoutApi: UnsafePointer<NvLayoutApi> = {
        let ptr = UnsafeMutablePointer<NvLayoutApi>.allocate(capacity: 1)
        ptr.initialize(
            to: NvLayoutApi(
                measure: { _, _ in NvIntrinsicSize(width: 320, height: 180) },
                hit_test: { _, _, _, _ in UInt8(NV_GESTURE_CLAIM.rawValue) }
            )
        )
        return UnsafePointer(ptr)
    }()
}

private func staticMockGetInterface(_ id: UInt32) -> UnsafeRawPointer? {
    switch id {
    case UInt32(NV_IFACE_SURFACE): return UnsafeRawPointer(StaticMockVtable.surfaceApi)
    case UInt32(NV_IFACE_LAYOUT): return UnsafeRawPointer(StaticMockVtable.layoutApi)
    default: return nil
    }
}

final class NvMultiApplePlatformTests: XCTestCase {
    override func setUp() {
        super.setUp()
        StaticMockCounter.shared.reset()
    }

    func testStaticInterfaceResolverPrecedence() throws {
        let table = NvStaticInterfaceTable()
        table.register(symbol: "nv_static_app", getInterface: staticMockGetInterface)
        table.register(symbol: "  ", getInterface: staticMockGetInterface)
        XCTAssertEqual(table.registeredSymbols, ["nv_static_app"])

        // Static registrations resolve without dlopen; the entry point is handed to the runtime as-is.
        let fromTable = try XCTUnwrap(NvInterfaceResolver.resolve(symbol: "nv_static_app", staticTable: table))
        XCTAssertEqual(fromTable.source, .staticTable)
        XCTAssertNotNil(fromTable.getInterface(UInt32(NV_IFACE_SURFACE)))
        XCTAssertNil(fromTable.getInterface(UInt32(NV_IFACE_DEV)))

        // Explicit entry points win over the table.
        let explicit = try XCTUnwrap(
            NvInterfaceResolver.resolve(symbol: "nv_static_app", getInterface: staticMockGetInterface, staticTable: table))
        XCTAssertEqual(explicit.source, .explicit)
        XCTAssertNil(NvInterfaceResolver.resolve(symbol: "nv_symbol_that_does_not_exist", staticTable: table))

        XCTAssertTrue(table.unregister(symbol: "nv_static_app"))
        XCTAssertFalse(table.unregister(symbol: "nv_static_app"))
        XCTAssertTrue(table.registeredSymbols.isEmpty)
    }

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

    func testTvOsSiriRemoteKeyDownMappingAndOverscanInsets() throws {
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
            let event = command.makeKeyDownEvent(surfaceId: 7, nodeId: 19, timestampUs: 123_456)
            XCTAssertEqual(event.surfaceId, 7)
            XCTAssertEqual(event.nodeId, 19)
            XCTAssertEqual(event.kind, .keyDown)
            XCTAssertNil(event.name)
            XCTAssertEqual(event.payload, .key(key: expectedKey))

            // Direct 64-byte `NvEventBatch` roundtrip (what `dispatch_events` receives).
            try EventBatchBuilder(events: [event]).withRawBatch { batch in
                XCTAssertEqual(try EventBatchReader.validate(batch: batch).decodeEvents(), [event])
            }
        }

        // Typed KeyDown with modifiers + code roundtrips cleanly through NV0V v2 and NvEventBatch.
        let modified = NativeViewSwiftUI.NvEvent(
            surfaceId: 7,
            nodeId: 19,
            timestampUs: 999,
            kind: .keyDown,
            payload: .key(key: "ArrowRight", code: "ArrowRight", modifiers: 0x0D, keyCode: 39, isComposing: true)
        )
        try EventBatchBuilder(events: [modified]).withRawBatch { batch in
            XCTAssertEqual(try EventBatchReader.validate(batch: batch).decodeEvents(), [modified])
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

import CNvAbi
import Foundation
import NativeViewAppLifecycleApple
import XCTest

private final class SnapshotBox: @unchecked Sendable {
    private let lock = NSLock()
    private var items: [LifecycleSnapshot] = []
    func append(_ snap: LifecycleSnapshot) {
        lock.lock()
        items.append(snap)
        lock.unlock()
    }
    var count: Int {
        lock.lock()
        defer { lock.unlock() }
        return items.count
    }
}

final class AppleAppLifecycleHostTests: XCTestCase {
    func testUnloadGuardsAndCapabilities() throws {
        let snapshots = SnapshotBox()
        let host = AppleAppLifecycleHost(stateChanged: { snap in
            snapshots.append(snap)
        })
        let token = NvSurfaceToken(surface_id: 0, reload_gen: 0)
        let caps = try host.capabilities(surface: token)
        XCTAssertTrue(caps.supportsVisibility)
        XCTAssertTrue(caps.supportsPageTransition)

        let id1 = try host.registerUnloadGuard(surface: token, reason: "Draft")
        let id2 = try host.registerUnloadGuard(surface: token, reason: "Upload")
        XCTAssertNotEqual(id1, id2)
        XCTAssertTrue(host.hasActiveUnloadGuards())
        XCTAssertEqual(host.activeUnloadGuardReasons(), ["Draft", "Upload"])
        XCTAssertEqual(try host.state(surface: token).activeGuardCount, 2)

        XCTAssertTrue(try host.unregisterUnloadGuard(surface: token, guardId: id1))
        XCTAssertFalse(try host.unregisterUnloadGuard(surface: token, guardId: id1))
        XCTAssertTrue(try host.unregisterUnloadGuard(surface: token, guardId: id2))
        XCTAssertFalse(host.hasActiveUnloadGuards())
        XCTAssertEqual(try host.state(surface: token).activeGuardCount, 0)

        // On macOS, background task scheduling cleanly reports no-op false.
        #if os(macOS)
        let req = BackgroundTaskRequest(
            taskId: "com.nativeview.test.sync",
            kind: .appRefresh,
            earliestBeginDelaySecs: 0,
            periodicIntervalSecs: 0,
            requiresNetwork: false,
            requiresCharging: false
        )
        XCTAssertFalse(try host.scheduleBackgroundTask(surface: token, request: req))
        XCTAssertFalse(try host.cancelBackgroundTask(surface: token, taskId: "com.nativeview.test.sync"))
        #endif
    }
}

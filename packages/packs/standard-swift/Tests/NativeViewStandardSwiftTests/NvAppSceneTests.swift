import AppSceneHybridAbi
import CNvAbi
import Foundation
import NativeViewAppSceneApple
import NativeViewHost
import NativeViewStandardSwift
import NativeViewSwiftUI
import XCTest

private final class CapturedAppSceneEvents: @unchecked Sendable {
    var records: [(serviceId: UInt32, eventId: UInt32, payload: [UInt8])] = []
}

private let swiftAppSceneTestEmitFn: NvDirectEventSinkFn = { ctx, _, serviceId, eventId, _, ptr, len in
    guard let ctx else { return ModStatus.invalidArg.rawValue }
    let box = Unmanaged<CapturedAppSceneEvents>.fromOpaque(ctx).takeUnretainedValue()
    let bytes: [UInt8] = (ptr != nil && len > 0) ? Array(UnsafeBufferPointer(start: ptr!, count: len)) : []
    box.records.append((serviceId: serviceId, eventId: eventId, payload: bytes))
    return ModStatus.ok.rawValue
}

private final class MockModuleRegistry: @unchecked Sendable {
    static let shared = MockModuleRegistry()
    private let lock = NSLock()
    var registered: [UInt32] = []
    var unregistered: [UInt32] = []

    func reset() {
        lock.lock()
        defer { lock.unlock() }
        registered.removeAll()
        unregistered.removeAll()
    }

    func recordRegister(_ serviceId: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        registered.append(serviceId)
    }

    func recordUnregister(_ serviceId: UInt32) {
        lock.lock()
        defer { lock.unlock() }
        unregistered.append(serviceId)
    }
}

private let mockRegisterOpsFn: NvDirectRegisterOpsFn = { serviceId, _, _, _ in
    MockModuleRegistry.shared.recordRegister(serviceId)
    return ModStatus.ok.rawValue
}

private let mockUnregisterOpsFn: NvDirectUnregisterOpsFn = { serviceId, _, _ in
    MockModuleRegistry.shared.recordUnregister(serviceId)
    return 1
}

final class NvAppSceneTests: XCTestCase {
    func testAppSceneBridgeDirectOpsPresenceBadgeDisplaysAndToggle() throws {
        let captured = CapturedAppSceneEvents()
        let capturedPtr = Unmanaged.passUnretained(captured).toOpaque()
        let sink = NvDirectEventSink(sink_ctx: capturedPtr, emit_fn: swiftAppSceneTestEmitFn)

        let host = NvAppSceneAppleHost(eventSink: sink)
        let reg = AppSceneHostRegistration(host)
        let ops = reg.opsPointer.pointee
        let zeroSurface = NvSurfaceToken(surface_id: 0, reload_gen: 0)

        var rawCaps = NvHybridAppSceneCapabilities()
        XCTAssertEqual(ops.capabilities(ops.host_ctx, zeroSurface, &rawCaps), ModStatus.ok.rawValue)
        let caps = try AppSceneCapabilities.fromAbi(rawCaps)
        #if os(macOS)
        XCTAssertTrue(caps.supportsMultiSurface)
        XCTAssertTrue(caps.supportsAccessoryMode)
        XCTAssertTrue(caps.supportsAnchoredFlyout)
        XCTAssertTrue(caps.supportsStatusItemAnchor)
        XCTAssertTrue(caps.supportsGlobalPositioning)
        XCTAssertTrue(caps.supportsSheet)
        XCTAssertTrue(caps.supportsBackdropMaterial)
        XCTAssertTrue(caps.supportsAppBadge)

        try host.setAppPresence(surface: zeroSurface, presence: .adaptive)
        XCTAssertEqual(host.activationPolicyForTesting(), 1)  // Accessory at 0 visible windows

        try host.setAppBadge(surface: zeroSurface, label: "5")
        XCTAssertEqual(host.badgeLabelForTesting(), "5")
        try host.setAppBadge(surface: zeroSurface, label: nil)
        XCTAssertNil(host.badgeLabelForTesting())

        let displays = try host.listDisplays(surface: zeroSurface)
        for d in displays {
            XCTAssertGreaterThan(d.boundsWidth, 0)
            XCTAssertGreaterThan(d.boundsHeight, 0)
            XCTAssertGreaterThanOrEqual(d.scaleFactor, 1.0)
        }
        host.notifyScreenParametersChangedForTesting()
        XCTAssertTrue(captured.records.contains {
            $0.serviceId == AppSceneDirectConstants.serviceId &&
            $0.eventId == AppSceneDirectConstants.event_displaysChanged
        })

        let spec = SurfaceOpenSpec(
            surfaceKey: "popover",
            singleton: true,
            role: .anchoredFlyout,
            title: "Status",
            initialProps: [],
            initialBounds: ScreenRect(x: 0, y: 0, width: 320, height: 240),
            minSize: Size2f(width: 200, height: 120),
            maxSize: Size2f(width: 480, height: 600),
            flags: 1 << 3,
            parentSurfaceId: 0,
            anchorKind: .screenRect,
            anchorId: 0,
            anchorRect: ScreenRect(x: 400, y: 24, width: 28, height: 22),
            preferredEdge: .bottom,
            chrome: .floatingPanel,
            sizing: .intrinsic,
            dismiss: .transient,
            material: .popoverVibrancy,
            hibernateOnDismiss: true,
            followActiveSpace: true
        )
        let first = try host.toggleSurface(surface: zeroSurface, spec: spec)
        XCTAssertNotNil(first)
        // Toggle again hibernates -> returns nil.
        let second = try host.toggleSurface(surface: zeroSurface, spec: spec)
        XCTAssertNil(second)
        // Toggle a third time re-shows same surface id.
        let third = try host.toggleSurface(surface: zeroSurface, spec: spec)
        XCTAssertEqual(third, first)
        if let sid = first {
            try host.closeSurface(surface: zeroSurface, surfaceId: sid, force: true)
        }
        try host.setAppPresence(surface: zeroSurface, presence: .standard)
        #else
        XCTAssertFalse(caps.supportsAccessoryMode)
        XCTAssertFalse(caps.supportsStatusItemAnchor)
        #endif
        host.shutdown()
        reg.unregister()
    }

    func testDirectOsModulesRegistersAndUnregistersAppScene() {
        MockModuleRegistry.shared.reset()
        let captured = CapturedAppSceneEvents()
        let sink = NvDirectEventSink(
            sink_ctx: Unmanaged.passUnretained(captured).toOpaque(),
            emit_fn: swiftAppSceneTestEmitFn
        )
        let modules = NvDirectOsModules(applyMenuToNSApp: false)
        let rc = modules.registerAll(
            registerFn: mockRegisterOpsFn,
            unregisterFn: mockUnregisterOpsFn,
            eventSink: sink,
            wireRegisterFn: nil
        )
        XCTAssertEqual(rc, ModStatus.ok.rawValue)
        XCTAssertTrue(MockModuleRegistry.shared.registered.contains(AppSceneDirectConstants.serviceId))
        modules.unregisterAll()
        XCTAssertTrue(MockModuleRegistry.shared.unregistered.contains(AppSceneDirectConstants.serviceId))
    }
}

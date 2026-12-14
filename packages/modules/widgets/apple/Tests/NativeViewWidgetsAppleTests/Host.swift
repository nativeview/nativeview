import CNvAbi
import Foundation
import NativeViewHost
import NativeViewWidgetsHostApple
import XCTest

private final class MockWidgetCenterBridge: NvWidgetCenterBridge, @unchecked Sendable {
    private let lock = NSLock()
    var reloadedKinds: [String] = []
    var reloadedAllCount = 0
    var widgets: [ActiveWidgetInfo] = []

    func reloadTimelines(ofKind kind: String) {
        lock.lock()
        reloadedKinds.append(kind)
        lock.unlock()
    }

    func reloadAllTimelines() {
        lock.lock()
        reloadedAllCount += 1
        lock.unlock()
    }

    func currentConfigurations() throws -> [ActiveWidgetInfo] {
        lock.lock()
        let copy = widgets
        lock.unlock()
        return copy
    }
}

final class NativeViewWidgetsHostAppleTests: XCTestCase {
    func testAppleWidgetsHostControlPlaneContainerLookupAnd2400ByteBudget() throws {
        let mockCenter = MockWidgetCenterBridge()
        mockCenter.widgets = [
            ActiveWidgetInfo(kind: "todos", family: 1, instanceId: "todos:0", configId: "inbox"),
        ]
        let tmpGroup = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-group-\(UUID().uuidString)", isDirectory: true)
        let tmpFallback = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-fallback-\(UUID().uuidString)", isDirectory: true)
        defer {
            try? FileManager.default.removeItem(at: tmpGroup)
            try? FileManager.default.removeItem(at: tmpFallback)
        }

        let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

        // 1. App Group hit + reloadTimelines + activeWidgets.
        let hostWithGroup = AppleWidgetsHost(
            config: NvWidgetsHostConfig(appGroupIdentifier: "group.io.github.nativeview.test", subdirectory: "widgets"),
            widgetCenter: mockCenter,
            appGroupResolver: { id in id == "group.io.github.nativeview.test" ? tmpGroup : nil },
            fallbackBaseDir: { tmpFallback }
        )
        try hostWithGroup.reloadTimelines(surface: surface, kind: "todos")
        try hostWithGroup.reloadTimelines(surface: surface, kind: nil)
        XCTAssertEqual(mockCenter.reloadedKinds, ["todos"])
        XCTAssertEqual(mockCenter.reloadedAllCount, 1)
        XCTAssertEqual(try hostWithGroup.activeWidgets(surface: surface), mockCenter.widgets)

        let groupDir = try hostWithGroup.sharedContainerDir(surface: surface)
        XCTAssertEqual(groupDir, tmpGroup.appendingPathComponent("widgets").path)
        XCTAssertTrue(FileManager.default.fileExists(atPath: groupDir))

        // 2. Fallback to Application Support when App Group is unset/unavailable.
        let hostFallback = AppleWidgetsHost(
            config: NvWidgetsHostConfig(appGroupIdentifier: nil, subdirectory: "widgets"),
            widgetCenter: mockCenter,
            appGroupResolver: { _ in nil },
            fallbackBaseDir: { tmpFallback }
        )
        let fallbackDir = try hostFallback.sharedContainerDir(surface: surface)
        XCTAssertEqual(fallbackDir, tmpFallback.appendingPathComponent("widgets").path)

        // 3. Live Activity 2,400 B exact boundary enforcement.
        let exact2400 = [UInt8](repeating: 0x5A, count: 2_400)
        let encoded2400 = try NvLiveActivityPayload.encodeStateB64(exact2400)
        XCTAssertEqual(encoded2400.utf8.count, 3_200)
        XCTAssertEqual(NvLiveActivityPayload.decodeStateB64(encoded2400), exact2400)

        let over2400 = [UInt8](repeating: 0x5A, count: 2_401)
        XCTAssertThrowsError(try NvLiveActivityPayload.encodeStateB64(over2400)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try hostWithGroup.startLiveActivity(
                surface: surface,
                req: LiveActivityStartRequest(kind: "delivery", instanceId: "d1", rev: 1, stateBytes: over2400)
            )
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try hostWithGroup.updateLiveActivity(
                surface: surface,
                req: LiveActivityUpdateRequest(activityId: "a1", rev: 2, stateBytes: over2400)
            )
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertThrowsError(
            try hostWithGroup.endLiveActivity(
                surface: surface,
                req: LiveActivityEndRequest(activityId: "a1", finalRev: 3, finalStateBytes: over2400)
            )
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        // 4. Honest UNSUPPORTED on non-iOS platforms when payload fits <= 2,400 B.
        #if !os(iOS)
        XCTAssertThrowsError(
            try hostWithGroup.startLiveActivity(
                surface: surface,
                req: LiveActivityStartRequest(kind: "delivery", instanceId: "d1", rev: 1, stateBytes: exact2400)
            )
        ) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.unsupported.rawValue))
        }
        #endif

        // 5. Direct-FFI vtable registration, token formatting, & LiveActivitySummary wire round-trip.
        let reg = WidgetsHostHostRegistration(hostWithGroup)
        XCTAssertEqual(reg.opsPointer.pointee.interface_id, WidgetsHostDirectConstants.serviceId)
        XCTAssertEqual(reg.opsPointer.pointee.schema_hash, WidgetsHostDirectConstants.schemaHash)
        XCTAssertEqual(NvLiveActivityPayload.hexToken(Data([0x0A, 0xFE, 0x01])), "0afe01")

        let summary = LiveActivitySummary(
            title: "Golden Hour",
            subtitle: "Sunset in 18m",
            shortCriticalText: "18m",
            progress: 0.72,
            accentRgba: 0xF59E_0BFF,
            segments: [LiveActivitySegment(length: 72, colorRgba: 0xF59E_0BFF)],
            points: [LiveActivityPoint(position: 0.5, colorRgba: 0x10B9_81FF)],
            styledByProgress: true,
            trackerIconUri: "res://drawable/ic_sun",
            startIconUri: nil,
            endIconUri: nil,
            timer: LiveActivityTimer(targetUnixMs: 1_700_003_600_000, countDown: true),
            url: "myapp://sun/1",
            actions: [LiveActivityAction(id: "mute", label: "Mute", url: nil, foreground: false)]
        )
        let caps = try hostWithGroup.liveActivityCapabilities(surface: surface)
        #if !os(iOS)
        XCTAssertFalse(caps.supported)
        XCTAssertTrue(try hostWithGroup.activeLiveActivities(surface: surface).isEmpty)
        #endif
        let reqWithSummary = LiveActivityStartRequest(
            kind: "daytime",
            instanceId: "sun-1",
            rev: 5,
            stateBytes: [1, 2, 3],
            staleDateEpochS: 1_700_000_000,
            relevanceScore: 50.0,
            summary: summary
        )
        var wire = WireWriter()
        try reqWithSummary.encodeWire(into: &wire)
        var wireReader = WireReader(wire.bytes)
        let decodedReq = try LiveActivityStartRequest.decodeWire(from: &wireReader)
        try wireReader.requireEnd()
        XCTAssertEqual(decodedReq, reqWithSummary)
    }
}

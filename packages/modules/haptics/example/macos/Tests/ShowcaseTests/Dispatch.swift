import CNvAbi
import Foundation
import NativeViewHapticsApple
import NativeViewHost
import ShowcaseUI
import XCTest

private final class RecordingHapticsHost: HybridHapticsHost, @unchecked Sendable {
    private let lock = NSLock()
    private var recordedCalls: [String] = []
    private var recordedSurfaces: [UInt32] = []

    var calls: [String] {
        lock.lock()
        defer { lock.unlock() }
        return recordedCalls
    }

    var surfaceIds: [UInt32] {
        lock.lock()
        defer { lock.unlock() }
        return recordedSurfaces
    }

    private func append(_ entry: String, surface: NvSurfaceToken) {
        lock.lock()
        defer { lock.unlock() }
        recordedCalls.append(entry)
        recordedSurfaces.append(surface.surface_id)
    }

    func impact(surface: NvSurfaceToken, style: ImpactStyle) throws {
        append("impact:\(style.rawValue)", surface: surface)
    }

    func notification(surface: NvSurfaceToken, kind: NotificationHaptic) throws {
        append("notification:\(kind.rawValue)", surface: surface)
    }

    func selection(surface: NvSurfaceToken) throws {
        append("selection", surface: surface)
    }

    func interaction(surface: NvSurfaceToken, kind: InteractionHaptic) throws {
        append("interaction:\(kind.rawValue)", surface: surface)
    }

    func prepare(surface: NvSurfaceToken, style: HapticStyle) throws {
        append("prepare:\(style.rawValue)", surface: surface)
    }
}

private final class FailingHapticsHost: HybridHapticsHost, @unchecked Sendable {
    func impact(surface _: NvSurfaceToken, style _: ImpactStyle) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func notification(surface _: NvSurfaceToken, kind _: NotificationHaptic) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func selection(surface _: NvSurfaceToken) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func interaction(surface _: NvSurfaceToken, kind _: InteractionHaptic) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }

    func prepare(surface _: NvSurfaceToken, style _: HapticStyle) throws {
        throw DirectError.status(ModStatus.unsupported.rawValue)
    }
}

@MainActor
final class HapticsDispatchTests: XCTestCase {
    func testAllImpactStylesDispatchThroughHost() {
        let recorder = RecordingHapticsHost()
        let surface = NvSurfaceToken(surface_id: 7, reload_gen: 2)
        let controller = HapticsShowcaseController(host: recorder, surface: surface)

        for preset in HapticsCatalog.impacts {
            controller.triggerImpact(preset.style)
        }

        XCTAssertEqual(recorder.calls, [
            "impact:\(ImpactStyle.light.rawValue)",
            "impact:\(ImpactStyle.medium.rawValue)",
            "impact:\(ImpactStyle.heavy.rawValue)",
            "impact:\(ImpactStyle.soft.rawValue)",
            "impact:\(ImpactStyle.rigid.rawValue)",
        ])
        XCTAssertEqual(recorder.surfaceIds, [7, 7, 7, 7, 7])
        XCTAssertEqual(controller.totalFiredCount, 5)
        XCTAssertEqual(controller.events.count, 5)
        XCTAssertEqual(controller.events.first?.label, "Impact Rigid")
        XCTAssertEqual(controller.events.first?.outcome, .dispatched)
    }

    func testAllNotificationsAndSelectionDispatch() {
        let recorder = RecordingHapticsHost()
        let controller = HapticsShowcaseController(host: recorder)

        for preset in HapticsCatalog.notifications {
            controller.triggerNotification(preset.kind)
        }
        controller.triggerSelection()

        XCTAssertEqual(recorder.calls, [
            "notification:\(NotificationHaptic.success.rawValue)",
            "notification:\(NotificationHaptic.warning.rawValue)",
            "notification:\(NotificationHaptic.error.rawValue)",
            "selection",
        ])
        XCTAssertEqual(controller.totalFiredCount, 4)
        XCTAssertEqual(controller.events.first?.category, .selection)
    }

    func testDeclarativeInteractionsToggleSnapAndAutoPrepare() {
        let recorder = RecordingHapticsHost()
        let controller = HapticsShowcaseController(host: recorder)

        controller.triggerDeclarative(.tap)
        controller.triggerDeclarative(.pressDown)
        controller.toggleSwitch()
        XCTAssertTrue(controller.switchOn)
        controller.toggleSwitch()
        XCTAssertFalse(controller.switchOn)
        controller.triggerDeclarative(.longPress)
        controller.selectSnapDetent(4)
        XCTAssertEqual(controller.selectedSnapDetent, 4)

        XCTAssertEqual(recorder.calls, [
            "selection",
            "impact:\(ImpactStyle.light.rawValue)",
            "interaction:\(InteractionHaptic.toggleOn.rawValue)",
            "interaction:\(InteractionHaptic.toggleOff.rawValue)",
            "interaction:\(InteractionHaptic.longPress.rawValue)",
            "selection",
        ])
        XCTAssertEqual(controller.totalFiredCount, 6)
        XCTAssertEqual(controller.preparedCount, 0)

        controller.autoPrepareOnTrigger = true
        controller.triggerImpact(.heavy)
        XCTAssertEqual(controller.preparedCount, 1)
        XCTAssertEqual(recorder.calls.suffix(2), [
            "prepare:\(HapticStyle.impactHeavy.rawValue)",
            "impact:\(ImpactStyle.heavy.rawValue)",
        ])
    }

    func testPrepareCoversAllTwelveHapticStyles() {
        let recorder = RecordingHapticsHost()
        let controller = HapticsShowcaseController(host: recorder)

        controller.prepareAllStyles()

        XCTAssertEqual(HapticsCatalog.prepareStyles.count, 12)
        XCTAssertEqual(controller.preparedCount, 12)
        XCTAssertEqual(controller.totalFiredCount, 0)
        XCTAssertEqual(recorder.calls, HapticsCatalog.prepareStyles.map { "prepare:\($0.style.rawValue)" })
    }

    func testMuteSuppressesHostCallsAndErrorPathRecordsFailure() {
        let recorder = RecordingHapticsHost()
        let controller = HapticsShowcaseController(host: recorder)
        controller.isMuted = true

        controller.triggerImpact(.medium)
        controller.triggerNotification(.error)
        controller.triggerSelection()
        controller.triggerInteraction(.toggleOn)
        controller.prepare(.selection)

        XCTAssertTrue(recorder.calls.isEmpty)
        XCTAssertEqual(controller.totalFiredCount, 0)
        XCTAssertEqual(controller.preparedCount, 0)
        XCTAssertEqual(controller.events.count, 5)
        XCTAssertTrue(controller.events.allSatisfy { $0.outcome == .muted })

        let failingController = HapticsShowcaseController(host: FailingHapticsHost())
        failingController.triggerImpact(.rigid)
        XCTAssertNotNil(failingController.lastError)
        XCTAssertEqual(failingController.totalFiredCount, 0)
        if case .failed = failingController.events.first?.outcome {
            // Expected failure outcome.
        } else {
            XCTFail("expected .failed outcome, got \(String(describing: failingController.events.first?.outcome))")
        }

        failingController.clearLog()
        XCTAssertTrue(failingController.events.isEmpty)
        XCTAssertNil(failingController.lastError)
    }

    func testRealAppleHapticsHostDispatchesAllCapabilitiesCleanly() {
        let controller = HapticsShowcaseController(host: AppleHapticsHost())

        for preset in HapticsCatalog.impacts {
            controller.triggerImpact(preset.style)
        }
        for preset in HapticsCatalog.notifications {
            controller.triggerNotification(preset.kind)
        }
        controller.triggerSelection()
        for kind in [InteractionHaptic.toggleOn, .toggleOff, .longPress] {
            controller.triggerInteraction(kind)
        }
        controller.prepareAllStyles()

        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.totalFiredCount, 12)
        XCTAssertEqual(controller.preparedCount, 12)
        XCTAssertTrue(controller.capability.performerAvailable)
    }

    func testLongPressTriggerGatePreventsHoldReleaseDoubleFire() {
        var gate = LongPressTriggerGate()

        // Short click triggers once.
        gate.beginPressIfNeeded()
        XCTAssertTrue(gate.shouldTriggerOnClick())

        // Hold + release inside button fires on long press and suppresses release click.
        gate.beginPressIfNeeded()
        XCTAssertTrue(gate.handleLongPressEnded())
        XCTAssertFalse(gate.shouldTriggerOnClick())

        // Hold + drag outside (no click) followed by a normal click still triggers the next click once.
        gate.beginPressIfNeeded()
        XCTAssertTrue(gate.handleLongPressEnded())
        gate.endPress()
        gate.beginPressIfNeeded()
        XCTAssertTrue(gate.shouldTriggerOnClick())
    }

    func testPressDownTriggerGateFiresOnceOnPointerDownAndSupportsKeyboardClick() {
        var gate = PressDownTriggerGate()

        // Pointer down fires once on initial contact; repeated drag samples and release click do not re-fire.
        XCTAssertTrue(gate.beginPress())
        XCTAssertFalse(gate.beginPress())
        gate.endPress()
        XCTAssertFalse(gate.shouldTriggerOnClick())

        // Keyboard / VoiceOver activation without pointer-down still fires once.
        XCTAssertTrue(gate.shouldTriggerOnClick())

        // Drag-outside cancelled click followed by keyboard activation still fires once.
        XCTAssertTrue(gate.beginPress())
        gate.endPress()
        gate.clearPendingClick()
        XCTAssertTrue(gate.shouldTriggerOnClick())

        // Subsequent pointer press works again.
        XCTAssertTrue(gate.beginPress())
        gate.endPress()
        XCTAssertFalse(gate.shouldTriggerOnClick())
    }

    func testDetentIndexClampsAndMapsTrackWidthEvenly() {
        XCTAssertEqual(detentIndex(forX: -20, width: 200, count: 5), 0)
        XCTAssertEqual(detentIndex(forX: 0, width: 200, count: 5), 0)
        XCTAssertEqual(detentIndex(forX: 39, width: 200, count: 5), 0)
        XCTAssertEqual(detentIndex(forX: 40, width: 200, count: 5), 1)
        XCTAssertEqual(detentIndex(forX: 100, width: 200, count: 5), 2)
        XCTAssertEqual(detentIndex(forX: 159, width: 200, count: 5), 3)
        XCTAssertEqual(detentIndex(forX: 160, width: 200, count: 5), 4)
        XCTAssertEqual(detentIndex(forX: 200, width: 200, count: 5), 4)
        XCTAssertEqual(detentIndex(forX: 250, width: 200, count: 5), 4)
        XCTAssertEqual(detentIndex(forX: 50, width: 0, count: 5), 0)
        XCTAssertEqual(detentIndex(forX: 50, width: 200, count: 1), 0)
    }
}

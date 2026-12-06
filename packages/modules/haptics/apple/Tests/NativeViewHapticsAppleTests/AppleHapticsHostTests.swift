import CNvAbi
import Foundation
import NativeViewHapticsApple
import XCTest

final class AppleHapticsHostTests: XCTestCase {
    func testAllHapticVariantsDispatchCleanly() throws {
        let host = AppleHapticsHost()
        let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
        for style in [ImpactStyle.light, .medium, .heavy, .soft, .rigid] {
            try host.impact(surface: surface, style: style)
        }
        for kind in [NotificationHaptic.success, .warning, .error] {
            try host.notification(surface: surface, kind: kind)
        }
        try host.selection(surface: surface)
        for kind in [InteractionHaptic.toggleOn, .toggleOff, .longPress] {
            try host.interaction(surface: surface, kind: kind)
        }
        for style in [
            HapticStyle.selection, .impactLight, .impactMedium, .impactHeavy,
            .impactSoft, .impactRigid, .notificationSuccess, .notificationWarning,
            .notificationError, .toggleOn, .toggleOff, .longPress,
        ] {
            try host.prepare(surface: surface, style: style)
        }
    }

    func testBackgroundThreadDispatchIsSafe() {
        let host = AppleHapticsHost()
        let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)
        let exp = expectation(description: "background haptic")
        DispatchQueue.global(qos: .userInitiated).async {
            do {
                try host.impact(surface: surface, style: .light)
                try host.notification(surface: surface, kind: .success)
                try host.selection(surface: surface)
            } catch {
                XCTFail("unexpected haptic error: \(error)")
            }
            exp.fulfill()
        }
        wait(for: [exp], timeout: 5.0)
    }
}

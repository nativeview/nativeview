import CNvAbi
import Foundation
import XCTest
@testable import NativeViewSwiftUI

final class NvFramePacingTests: XCTestCase {
    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testPumpCallsTickExAndSchedulesNextFrameAfterMsAndIdle() throws {
        let m = MockRuntime.shared
        let controller = try NvSurfaceController(
            surfaceId: 42,
            runtimeApi: MockRuntime.api,
            textMeasurer: nil
        )
        var schedules: [(demand: UInt32, delayMs: UInt32)] = []
        controller.onTickSchedule = { demand, delayMs in
            schedules.append((demand, delayMs))
        }

        // 1. IDLE cancels and burns 0% CPU.
        m.tickExOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
        controller.pump()
        XCTAssertEqual(m.tickExCalls.count, 1)
        XCTAssertEqual(m.tickExCalls[0].0, 0, accuracy: 1e-6)
        XCTAssertEqual(schedules.last?.demand, UInt32(NV_TICK_DEMAND_IDLE))
        XCTAssertEqual(schedules.last?.delayMs, 0)

        // 2. NEXT_FRAME schedules display-paced interval and clamps dt <= 0.1s.
        m.tickExOutcome = NvTickOutcome(changed: 1, demand: UInt32(NV_TICK_DEMAND_NEXT_FRAME), next_tick_ms: 0, flags: 0)
        controller.pump()
        XCTAssertEqual(schedules.last?.demand, UInt32(NV_TICK_DEMAND_NEXT_FRAME))
        XCTAssertGreaterThanOrEqual(schedules.last?.delayMs ?? 0, 1)
        XCTAssertLessThanOrEqual(schedules.last?.delayMs ?? 999, 17)

        // Sleep > 0.12s so next pump exercises the 0.1s dt clamp.
        Thread.sleep(forTimeInterval: 0.12)
        m.tickExOutcome = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_AFTER_MS), next_tick_ms: 320, flags: 0)
        controller.pump()
        XCTAssertLessThanOrEqual(m.tickExCalls.last?.0 ?? 1.0, 0.1 + 1e-5)
        XCTAssertGreaterThan(m.tickExCalls.last?.0 ?? 0.0, 0.05)
        XCTAssertEqual(schedules.last?.demand, UInt32(NV_TICK_DEMAND_AFTER_MS))
        XCTAssertEqual(schedules.last?.delayMs, 320)

        // 3. After leaving NEXT_FRAME, the following tick resets dt to 0.
        m.tickExOutcome = NvTickOutcome(changed: 0, demand: UInt32(NV_TICK_DEMAND_IDLE), next_tick_ms: 0, flags: 0)
        controller.pump()
        XCTAssertEqual(m.tickExCalls.last?.0 ?? -1, 0, accuracy: 1e-6)
        XCTAssertEqual(schedules.last?.demand, UInt32(NV_TICK_DEMAND_IDLE))
    }
}

import CNvAbi
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI
import XCTest

final class NvMemoryPressureTests: XCTestCase {
    private final class ProbePaintComponent: NvSwiftUIPaintComponent, @unchecked Sendable {
        let tableKey = Key64(lo: 0xABCD, hi: 0x1234)
        private let lock = NSLock()
        private var _levels: [UInt8] = []
        var levels: [UInt8] { lock.lock(); defer { lock.unlock() }; return _levels }
        func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {}
        func onMemoryPressure(_ level: NvMemoryPressureLevel) {
            lock.lock(); _levels.append(UInt8(level.rawValue)); lock.unlock()
        }
    }

    private final class ProbeOverlayComponent: NvSwiftUIOverlayComponent, @unchecked Sendable {
        let tableKey = Key64(lo: 0xDEAD, hi: 0xBEEF)
        private let lock = NSLock()
        private var _levels: [UInt8] = []
        var levels: [UInt8] { lock.lock(); defer { lock.unlock() }; return _levels }
        func makeDescriptor(
            tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
            nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
        ) -> NvAnyOverlayDescriptor? { nil }
        @MainActor
        func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
            AnyView(EmptyView())
        }
        func onMemoryPressure(_ level: NvMemoryPressureLevel) {
            lock.lock(); _levels.append(UInt8(level.rawValue)); lock.unlock()
        }
    }

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    func testSurfaceControllerNotifyMemoryPressureForwardsToRuntimeAndComponents() throws {
        let paint = ProbePaintComponent()
        let overlay = ProbeOverlayComponent()
        let registry = NvSwiftUIComponentRegistry([paint], overlays: [overlay])
        MockRuntime.shared.memoryPressureReport = NvMemoryTrimReport(
            participants_notified: 3, _pad: 0, bytes_freed: 8192, entries_evicted: 5
        )
        let controller = try NvSurfaceController(
            vtableSymbol: "",
            runtimeApi: MockRuntime.api,
            textMeasurer: nil,
            components: registry
        )

        let report = controller.notifyMemoryPressure(NV_MEMORY_PRESSURE_BACKGROUND)
        XCTAssertEqual(report.participants_notified, 3)
        XCTAssertEqual(report.bytes_freed, 8192)
        XCTAssertEqual(report.entries_evicted, 5)
        XCTAssertEqual(MockRuntime.shared.memoryPressureCalls, [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue)])
        XCTAssertEqual(paint.levels, [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue)])
        XCTAssertEqual(overlay.levels, [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue)])

        _ = controller.notifyMemoryPressure(NV_MEMORY_PRESSURE_CRITICAL)
        XCTAssertEqual(
            MockRuntime.shared.memoryPressureCalls,
            [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue), UInt8(NV_MEMORY_PRESSURE_CRITICAL.rawValue)]
        )
        XCTAssertEqual(paint.levels, [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue), UInt8(NV_MEMORY_PRESSURE_CRITICAL.rawValue)])
        XCTAssertEqual(overlay.levels, [UInt8(NV_MEMORY_PRESSURE_BACKGROUND.rawValue), UInt8(NV_MEMORY_PRESSURE_CRITICAL.rawValue)])
    }
}

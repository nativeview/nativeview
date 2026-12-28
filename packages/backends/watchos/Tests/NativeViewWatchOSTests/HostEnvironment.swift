import CNvAbi
import NativeViewHost
import NativeViewWatchOS
import SwiftUI
import XCTest

private func noApp(_ id: UInt32) -> UnsafeRawPointer? { nil }

private final class KeyedPaint: NvSwiftUIPaintComponent, @unchecked Sendable {
    let tableKey: Key64
    init(_ key: Key64) { tableKey = key }
    func paint(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {}
}

private final class KeyedOverlay: NvSwiftUIOverlayComponent, @unchecked Sendable {
    let tableKey: Key64
    let mountsNativeOverlays: Bool
    init(_ key: Key64, mounts: Bool = true) { tableKey = key; mountsNativeOverlays = mounts }
    func makeDescriptor(
        tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int,
        nodeId: NodeId, borderBox: CGRect, visibleClip: CGRect?, opacity: Double
    ) -> NvAnyOverlayDescriptor? { nil }
    @MainActor func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        AnyView(EmptyView())
    }
}

/// `NV_EVENT_WINDOW_HOST_ENVIRONMENT`: the SwiftUI host reports its toolkit and realized tables.
final class NvHostEnvironmentTests: XCTestCase {
    private var m: MockRuntime { MockRuntime.shared }
    private let select = Key64.of("nv.select")
    private let toggle = Key64.of("nv.toggle")
    private let svg = Key64.of("nv.svg")

    override func setUp() {
        super.setUp()
        MockRuntime.shared.reset()
    }

    /// The `(toolkit, keys)` of every host environment report the runtime received, in order.
    private func reports() -> [(UInt32, [UInt64])] {
        m.pushedEvents.filter { $0.0 == nvServiceWindow && $0.1 == nvEventWindowHostEnvironment }.map { event in
            var reader = WireReader(event.2)
            let toolkit = try! reader.readU32()
            let count = Int(try! reader.readU32())
            let keys = (0..<count).map { _ in try! reader.readU64() }
            XCTAssertEqual(reader.remaining, 0, "payload length is header + 8 * table_count")
            return (toolkit, keys)
        }
    }

    func testEncodingIsTheLittleEndianHeaderThenEachKey() {
        XCTAssertEqual(
            NvHostEnvironment.encode(toolkit: nvHostToolkitSwiftui, tableKeys: [Key64(0x0807_0605_0403_0201), Key64(0xF0)]),
            [9, 0, 0, 0, 2, 0, 0, 0,
             1, 2, 3, 4, 5, 6, 7, 8,
             0xF0, 0, 0, 0, 0, 0, 0, 0]
        )
        XCTAssertEqual(NvHostEnvironment.encode(toolkit: nvHostToolkitSwiftui, tableKeys: []), [9, 0, 0, 0, 0, 0, 0, 0])
        XCTAssertEqual(nvHostEnvironmentHeaderBytes, 8)
    }

    func testEncodingDropsKeysPastTheTableLimit() {
        let max = Int(nvHostEnvironmentMaxTables)
        let keys = (1...(max + 5)).map { Key64(UInt64($0)) }
        let bytes = NvHostEnvironment.encode(toolkit: nvHostToolkitAppkit, tableKeys: keys)
        XCTAssertEqual(bytes.count, Int(nvHostEnvironmentHeaderBytes) + max * 8)
        var reader = WireReader(bytes)
        XCTAssertEqual(try reader.readU32(), nvHostToolkitAppkit)
        XCTAssertEqual(try reader.readU32(), nvHostEnvironmentMaxTables)
        for expected in 1...max { XCTAssertEqual(try reader.readU64(), UInt64(expected)) }
        XCTAssertEqual(reader.remaining, 0)
    }

    func testRealizedTableKeysListPaintAndMountingOverlaysSortedAndUnique() {
        let registry = NvSwiftUIComponentRegistry()
        XCTAssertEqual(registry.realizedTableKeys, [])
        registry.register(KeyedPaint(svg))
        registry.registerOverlays([KeyedOverlay(select), KeyedOverlay(toggle, mounts: false)])
        XCTAssertEqual(registry.realizedTableKeys, [svg, select].sorted { $0.value < $1.value },
                       "an overlay that only paints a passive fallback is not realized")
        // Re-registering replaces by key; a paint and an overlay on one table report it once.
        registry.registerOverlays([KeyedOverlay(toggle), KeyedOverlay(svg)])
        XCTAssertEqual(registry.realizedTableKeys, [svg, select, toggle].sorted { $0.value < $1.value })
        registry.unregister(tableKey: svg)
        XCTAssertEqual(registry.realizedTableKeys, [select, toggle].sorted { $0.value < $1.value })
    }

    func testControllerReportsAtSessionStartAndWheneverTheRegisteredSetChanges() throws {
        let registry = NvSwiftUIComponentRegistry([KeyedPaint(svg)], overlays: [KeyedOverlay(select)])
        let controller = try NvSurfaceController(
            surfaceId: 21, getInterface: noApp, runtimeApi: MockRuntime.api, textMeasurer: nil, components: registry)
        var presenter: [UInt64] = []
        if NvZoomTransitionSupport.isAvailable { presenter.append(nvHostCapNativeZoomTransition) }
        let start = reports()
        XCTAssertEqual(start.count, 1, "one report at session start, before the app attaches")
        XCTAssertEqual(start.first?.0, nvHostToolkitSwiftui)
        XCTAssertEqual(start.first?.1, [svg, select].map(\.value).sorted() + presenter)

        registry.registerOverlays([KeyedOverlay(toggle)])
        XCTAssertEqual(reports().last?.1, [svg, select, toggle].map(\.value).sorted() + presenter)
        registry.unregister(tableKey: select)
        XCTAssertEqual(reports().last?.1, [svg, toggle].map(\.value).sorted() + presenter)
        registry.unregister(tableKey: select) // no change, no report
        XCTAssertEqual(reports().count, 3)
        withExtendedLifetime(controller) {}
    }

    func testDisplayCornersPushEncodesAndDeduplicates() throws {
        let controller = try NvSurfaceController(
            surfaceId: 22, getInterface: noApp, runtimeApi: MockRuntime.api, textMeasurer: nil
        )
        let cornerEvents = {
            self.m.pushedEvents.filter { $0.0 == nvServiceWindow && $0.1 == nvEventWindowDisplayCorners }
        }
        // Surface attach emits initial corners once.
        XCTAssertEqual(cornerEvents().count, 1)
        XCTAssertEqual(cornerEvents().first?.2.count, Int(nvWindowDisplayCornersBytes))

        let watch = DisplayCornerRadii.uniform(55, continuous: true)
        XCTAssertTrue(controller.pushDisplayCorners(watch))
        XCTAssertFalse(controller.pushDisplayCorners(watch), "identical payload is deduplicated")
        XCTAssertEqual(cornerEvents().count, 2)
        XCTAssertEqual(cornerEvents().last?.2, NvDisplayCorners.encode(watch))

        // C-ABI NvDisplayCornerRadii overload encodes identically and updates when changed.
        let cCorners = NvDisplayCornerRadii(
            top_left: 0, top_right: 0, bottom_right: 16, bottom_left: 16, continuous: 1
        )
        XCTAssertTrue(controller.pushDisplayCorners(cCorners))
        XCTAssertFalse(controller.pushDisplayCorners(cCorners))
        XCTAssertEqual(cornerEvents().count, 3)
        var reader = WireReader(cornerEvents().last!.2)
        XCTAssertEqual(try reader.readF32(), 0)
        XCTAssertEqual(try reader.readF32(), 0)
        XCTAssertEqual(try reader.readF32(), 16)
        XCTAssertEqual(try reader.readF32(), 16)
        XCTAssertEqual(try reader.readU32(), 1)
        XCTAssertEqual(reader.remaining, 0)
        withExtendedLifetime(controller) {}
    }
}

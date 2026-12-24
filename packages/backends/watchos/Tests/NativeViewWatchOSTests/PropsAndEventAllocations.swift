import CNvAbi
import CNvWatchOSTestAlloc
import NativeViewHost
import NativeViewHostAbi
import XCTest
@testable import NativeViewWatchOS

private struct CardProps: Equatable, NvDirectEncodable {
    var title: String
    var count: Int64
    var directPropCount: Int { 2 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        try builder.write("title", title)
        try builder.write("count", count)
    }
}

/// Heap allocations of the per-event and per-props paths over an inert in-process runtime, so only
/// this package and the host runtime are counted.
final class PropsAndEventAllocationTests: XCTestCase {
    private func perCall(_ body: () throws -> Void) throws -> Double {
        for _ in 0..<16 { try body() }
        guard nv_swiftui_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc_logger on this platform") }
        for _ in 0..<128 { try body() }
        return Double(nv_swiftui_test_alloc_count_end()) / 128
    }

    func testDispatchAndPropsStayWithinTheirBudget() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let controller = try NvSurfaceController(scene: SceneSurface())
        let session = controller.session
        let props = CardProps(title: "a title longer than fifteen bytes", count: 3)
        let dynamic = try DynamicValue(any: ["title": props.title, "count": 3] as [String: Any])

        var batch = EventBatchBuilder()
        let dispatch = try perCall {
            batch.clear()
            batch.pushPress(surface: 1, node: 2, timestamp: 3, x: 4, y: 5)
            _ = try batch.withRawBatch { try session.dispatch($0) }
        }
        XCTAssertEqual(dispatch, 0, "an event reaches the runtime without an allocation")

        // The value tree object, plus its slab where the stack has no room for it.
        let typed = try perCall { try session.setProps(props) }
        XCTAssertLessThanOrEqual(typed, 2)
        let untyped = try perCall { try session.setProps(dynamic) }
        XCTAssertLessThanOrEqual(untyped, 2)

        let controllerPress = try perCall { controller.dispatchBatch { $0.pushPress(surface: 1, node: 2, timestamp: 3, x: 4, y: 5) } }
        let controllerProps = try perCall { controller.setDirectProps(props); controller.setProps(dynamic) }
        let fromAny = try perCall { _ = try DynamicValue(any: ["title": props.title, "count": 3] as [String: Any]) }
        print("[ALLOC] press=\(controllerPress) typed+dynamic push=\(controllerProps) typed=\(typed) dynamic=\(untyped) any->value=\(fromAny)")
        #endif
    }
}

import NveCanvasSwiftUI
import NveStandardSwift
import NveSvgSwiftUI
import NveSwiftUI
import XCTest

final class NveStandardComponentsTests: XCTestCase {
    func testStandardComponentsRegistersSvgAndCanvasPainters() {
        let registry = NveStandardComponents.makeRegistry()
        XCTAssertEqual(registry.count, 2)
        // Re-registering replaces by tableKey without growing the registry.
        NveStandardComponents.register(on: registry)
        XCTAssertEqual(registry.count, 2)
    }
}

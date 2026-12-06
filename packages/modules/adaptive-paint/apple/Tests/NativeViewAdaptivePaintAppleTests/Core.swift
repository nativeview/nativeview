import XCTest
@testable import NativeViewAdaptivePaintApple

final class NativeViewAdaptivePaintAppleTests: XCTestCase {
    func testAdaptivePaintTableSchemaAndValueSets() {
        XCTAssertEqual(NvAdaptivePaintTables.all.count, 1)
        XCTAssertEqual(NvAdaptivePaintTables.all[0].name, "nv.adaptive_paint")
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.words, 4)
        XCTAssertFalse(NvAdaptivePaintTables.AdaptivePaint.dense)
        XCTAssertEqual(NvAdaptivePaintTables.AdaptivePaint.defaults, [0, 0, 0, 0])

        XCTAssertEqual(NvAdaptivePaintTables.Values.SystemColor.allCases.count, 17)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SystemColor.none_.rawValue, 0)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SystemColor.info.rawValue, 16)

        XCTAssertEqual(NvAdaptivePaintTables.Values.SemanticTone.allCases.count, 6)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SemanticTone.default_.rawValue, 0)
        XCTAssertEqual(NvAdaptivePaintTables.Values.SemanticTone.attention.rawValue, 5)
    }
}

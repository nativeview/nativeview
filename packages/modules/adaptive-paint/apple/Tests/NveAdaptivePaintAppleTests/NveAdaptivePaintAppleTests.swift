import XCTest
@testable import NveAdaptivePaintApple

final class NveAdaptivePaintAppleTests: XCTestCase {
    func testAdaptivePaintTableSchemaAndValueSets() {
        XCTAssertEqual(NveAdaptivePaintTables.all.count, 1)
        XCTAssertEqual(NveAdaptivePaintTables.all[0].name, "nve.adaptive_paint")
        XCTAssertEqual(NveAdaptivePaintTables.AdaptivePaint.words, 4)
        XCTAssertFalse(NveAdaptivePaintTables.AdaptivePaint.dense)
        XCTAssertEqual(NveAdaptivePaintTables.AdaptivePaint.defaults, [0, 0, 0, 0])

        XCTAssertEqual(NveAdaptivePaintTables.Values.SystemColor.allCases.count, 17)
        XCTAssertEqual(NveAdaptivePaintTables.Values.SystemColor.none_.rawValue, 0)
        XCTAssertEqual(NveAdaptivePaintTables.Values.SystemColor.info.rawValue, 16)

        XCTAssertEqual(NveAdaptivePaintTables.Values.SemanticTone.allCases.count, 6)
        XCTAssertEqual(NveAdaptivePaintTables.Values.SemanticTone.default_.rawValue, 0)
        XCTAssertEqual(NveAdaptivePaintTables.Values.SemanticTone.attention.rawValue, 5)
    }
}

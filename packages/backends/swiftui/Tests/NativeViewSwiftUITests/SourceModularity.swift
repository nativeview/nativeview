import Foundation
import XCTest

final class NvSwiftUISourceModularityTests: XCTestCase {
    func testSwiftSourcesRemainModularUnder550LinesAfterSplit() throws {
        let sourcesDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // NativeViewSwiftUITests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent() // swiftui
            .appendingPathComponent("Sources/NativeViewSwiftUI")

        let files = (FileManager.default.enumerator(
            at: sourcesDir,
            includingPropertiesForKeys: nil
        )?.compactMap { $0 as? URL } ?? []).filter { $0.pathExtension == "swift" }

        XCTAssertGreaterThanOrEqual(files.count, 8)
        for file in files {
            let content = try String(contentsOf: file, encoding: .utf8)
            let lineCount = content.components(separatedBy: .newlines).count
            XCTAssertLessThan(
                lineCount,
                550,
                "\(file.lastPathComponent) has \(lineCount) lines (expected < 550)"
            )
            if file.lastPathComponent.hasPrefix("NvDirect") {
                XCTAssertLessThan(
                    lineCount,
                    300,
                    "\(file.lastPathComponent) has \(lineCount) lines (expected < 300)"
                )
            }
        }
    }
}

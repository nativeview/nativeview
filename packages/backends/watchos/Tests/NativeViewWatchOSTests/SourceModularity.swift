import Foundation
import XCTest

final class NvSwiftUISourceModularityTests: XCTestCase {
    func testSwiftSourcesRemainModularUnder550LinesAfterSplit() throws {
        let sourcesDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // NativeViewWatchOSTests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent()
            .appendingPathComponent("Sources/NativeViewWatchOS")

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
        }
    }

    func testZeroJsonSerializationAnywhereInNvSwiftUISources() throws {
        let testsDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // NativeViewWatchOSTests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent()
        let sourcesDir = testsDir.appendingPathComponent("Sources/NativeViewWatchOS")

        let files = (FileManager.default.enumerator(
            at: sourcesDir,
            includingPropertiesForKeys: nil
        )?.compactMap { $0 as? URL } ?? []).filter { $0.pathExtension == "swift" }

        XCTAssertFalse(files.isEmpty, "Expected Swift source files under Sources/NativeViewWatchOS")
        for file in files {
            let content = try String(contentsOf: file, encoding: .utf8)
            XCTAssertFalse(
                content.contains("JSONSerialization"),
                "\(file.lastPathComponent) must not use JSONSerialization"
            )
            XCTAssertFalse(
                content.contains("JSONDecoder"),
                "\(file.lastPathComponent) must not use JSONDecoder"
            )
            XCTAssertFalse(
                content.contains("JSONEncoder"),
                "\(file.lastPathComponent) must not use JSONEncoder"
            )
        }
    }
}

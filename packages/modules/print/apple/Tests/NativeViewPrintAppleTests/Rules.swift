import Foundation
import XCTest

@testable import NativeViewPrintApple

/// Replays the validation vectors every print host shares.
final class PrintRulesTests: XCTestCase {
    private func options(_ fields: String) throws -> PrintOptions {
        let n = try fields.split(separator: " ").map { try XCTUnwrap(Double($0), "\($0)") }
        return try PrintOptions(
            jobName: "", paperSize: XCTUnwrap(PaperSize(rawValue: UInt8(n[1]))), customWidthPt: n[2], customHeightPt: n[3],
            orientation: XCTUnwrap(Orientation(rawValue: UInt8(n[4]))), colorMode: .color, duplex: .none,
            margins: PageMargins(topPt: n[5], rightPt: n[6], bottomPt: n[7], leftPt: n[8]),
            copies: UInt32(n[0]), printBackgrounds: true, pageRanges: "")
    }

    func testSharedVectors() throws {
        let module = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        let vectors = try String(contentsOf: module.appendingPathComponent("tests/fixtures/validation.tsv"), encoding: .utf8)
        var checked = 0
        for line in vectors.split(separator: "\n") where !line.hasPrefix("#") {
            let columns = line.split(separator: "\t", omittingEmptySubsequences: false)
            var input = String(columns[1])
            while let escape = input.firstMatch(of: /\\u\{([0-9A-F]+)\}/) {
                let scalar = try XCTUnwrap(UInt32(escape.1, radix: 16).flatMap(Unicode.Scalar.init))
                input.replaceSubrange(escape.range, with: String(scalar))
            }
            let accepted = switch columns[0] {
            case "pdf": PrintRules.accepts(pdf: Array(input.utf8))
            case "html": PrintRules.accepts(html: input)
            case "ranges": PrintRules.accepts(pageRanges: input)
            default: try PrintRules.accepts(options(input))
            }
            XCTAssertEqual(accepted, columns[2] == "ok", String(line))
            checked += 1
        }
        XCTAssertGreaterThan(checked, 90)
    }

    func testPayloadsAreBounded() {
        var pdf = Array("%PDF-1.4\n".utf8) + [UInt8](repeating: 10, count: 64 * 1024 * 1024 - 9)
        XCTAssertTrue(PrintRules.accepts(pdf: pdf))
        pdf.append(10)
        XCTAssertFalse(PrintRules.accepts(pdf: pdf))
        XCTAssertTrue(PrintRules.accepts(html: String(repeating: "a", count: 16 * 1024 * 1024)))
        XCTAssertFalse(PrintRules.accepts(html: String(repeating: "a", count: 16 * 1024 * 1024 + 1)))
    }
}

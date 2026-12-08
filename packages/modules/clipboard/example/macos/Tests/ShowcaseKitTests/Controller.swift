import AppKit
import CNvAbi
import Darwin
import Foundation
import NativeViewClipboardApple
import NativeViewHost
import ShowcaseKit
import XCTest

@MainActor
final class ClipboardShowcaseControllerTests: XCTestCase {
    func testInMemoryPlainTextRichPngFilesAndClear() {
        let host = InMemoryClipboardHost()
        let controller = ClipboardShowcaseController(
            host: host,
            mode: .inMemory,
            memoryHost: host
        )

        // Initial empty state.
        controller.refreshAll()
        XCTAssertFalse(controller.hasText)
        XCTAssertNil(controller.lastPlainText)
        XCTAssertNil(controller.lastRich)
        XCTAssertNil(controller.lastPngBytes)
        XCTAssertNil(controller.lastFiles)

        // Plain text write / read / hasText.
        controller.writePlainText("Hello, Native View! 🚀")
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.validationErrors.isEmpty)
        XCTAssertTrue(controller.hasText)
        XCTAssertEqual(controller.formatPresence[.plainText], true)
        XCTAssertEqual(controller.formatPresence[.html], false)
        controller.readPlainText()
        XCTAssertEqual(controller.lastPlainText, "Hello, Native View! 🚀")

        // Rich text (plain + HTML + RTF) write / read / hasFormat.
        let rich = RichClipboardPayload(
            plainText: "Release Notes v0.1",
            html: "<h2>Release Notes v0.1</h2>",
            rtf: #"{\rtf1\ansi Release Notes v0.1}"#
        )
        controller.writeRich(rich)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.formatPresence[.plainText], true)
        XCTAssertEqual(controller.formatPresence[.html], true)
        XCTAssertEqual(controller.formatPresence[.rtf], true)
        XCTAssertEqual(controller.formatPresence[.imagePng], false)
        controller.readRich()
        XCTAssertEqual(controller.lastRich, rich)

        // PNG image write / read + cached NSImage verification.
        let samplePng = makeSamplePngBytes()
        XCTAssertEqual(Array(samplePng.prefix(8)), ClipboardPolicyLimits.pngSignature)
        XCTAssertNotNil(NSImage(data: Data(samplePng)))
        controller.writeSamplePng()
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.formatPresence[.imagePng], true)
        XCTAssertEqual(controller.formatPresence[.plainText], false)
        let cachedImage = controller.lastPngImage
        XCTAssertNotNil(cachedImage)
        controller.readPng()
        XCTAssertEqual(controller.lastPngBytes, samplePng)
        XCTAssertTrue(controller.lastPngImage === cachedImage, "Identical PNG bytes should keep cached NSImage instance")

        // File list write / read / hasFormat.
        let files = ["/tmp/hello world.txt", "/tmp/caf\u{00E9}/notes.md"]
        controller.writeFiles(files)
        XCTAssertNil(controller.lastError)
        XCTAssertNil(controller.lastPngImage)
        XCTAssertEqual(controller.formatPresence[.fileList], true)
        XCTAssertEqual(controller.formatPresence[.imagePng], false)
        controller.readFiles()
        XCTAssertEqual(controller.lastFiles, files)

        // Clear resets all formats and readouts.
        controller.clearClipboard()
        XCTAssertNil(controller.lastError)
        XCTAssertFalse(controller.hasText)
        for fmt in allClipboardFormats {
            XCTAssertEqual(controller.formatPresence[fmt], false)
        }
        controller.readFiles()
        XCTAssertNil(controller.lastFiles)
    }

    func testPolicyValidationRejectionsPreservePriorClipboardState() {
        let host = InMemoryClipboardHost()
        let controller = ClipboardShowcaseController(
            host: host,
            mode: .inMemory,
            memoryHost: host
        )

        controller.writePlainText("preserved-value")
        XCTAssertNil(controller.lastError)

        for probe in InvalidPayloadCase.allCases {
            controller.runInvalidPayloadProbe(probe)
            XCTAssertFalse(
                controller.validationErrors.isEmpty,
                "Expected validation feedback for \(probe)"
            )
            XCTAssertTrue(
                controller.lastError?.contains("Invalid Argument") == true,
                "Expected Invalid Argument error for \(probe), got \(String(describing: controller.lastError))"
            )
        }

        // Prior clipboard value must remain intact after all rejected probes.
        controller.readPlainText()
        XCTAssertEqual(controller.lastPlainText, "preserved-value")
        XCTAssertNil(controller.lastError)
    }

    func testIsolatedNamedAppleClipboardHostIntegration() {
        // Uses an isolated named NSPasteboard so `swift test` never touches NSPasteboard.general.
        let pbName = "io.github.nativeview.clipboard.showcase.test.\(getpid()).\(UUID().uuidString)"
        let isolatedApple = AppleClipboardHost(pasteboardName: pbName)
        let controller = ClipboardShowcaseController(
            host: isolatedApple,
            mode: .appleHost,
            appleHost: isolatedApple
        )

        controller.clearClipboard()
        XCTAssertFalse(controller.hasText)

        controller.writePlainText("Apple named pasteboard UTF-8 🚀")
        XCTAssertNil(controller.lastError)
        XCTAssertTrue(controller.hasText)
        controller.readPlainText()
        XCTAssertEqual(controller.lastPlainText, "Apple named pasteboard UTF-8 🚀")

        let rich = RichClipboardPayload(
            plainText: "Rich Apple",
            html: "<b>Rich Apple</b>",
            rtf: #"{\rtf1\ansi Rich Apple}"#
        )
        controller.writeRich(rich)
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.formatPresence[.html], true)
        XCTAssertEqual(controller.formatPresence[.rtf], true)
        controller.readRich()
        XCTAssertEqual(controller.lastRich, rich)

        controller.writeSamplePng()
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.formatPresence[.imagePng], true)
        controller.readPng()
        XCTAssertEqual(controller.lastPngBytes, makeSamplePngBytes())

        controller.writeFiles(["/tmp/apple showcase file.txt"])
        XCTAssertNil(controller.lastError)
        XCTAssertEqual(controller.formatPresence[.fileList], true)
        controller.readFiles()
        XCTAssertEqual(controller.lastFiles, ["/tmp/apple showcase file.txt"])

        // Real AppleClipboardHost enforces policy rejections too.
        controller.runInvalidPayloadProbe(.badPngSignature)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)
        controller.runInvalidPayloadProbe(.tooManyFiles)
        XCTAssertTrue(controller.lastError?.contains("Invalid Argument") == true)

        controller.clearClipboard()
        XCTAssertFalse(controller.hasText)
    }
}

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

    func testSwitchModePreservesStatusAndDefersPasteboardReadsOnIOSPolicy() throws {
        let appleSpy = SpyClipboardHost()
        try appleSpy.writeText(surface: NvSurfaceToken(surface_id: 1, reload_gen: 1), text: "System Pasteboard Value")

        let memoryHost = InMemoryClipboardHost()
        let macController = ClipboardShowcaseController(
            mode: .inMemory,
            appleHost: appleSpy,
            memoryHost: memoryHost,
            deferSystemPasteboardReads: false
        )
        macController.writePlainText("Memory Value")
        XCTAssertEqual(macController.lastPlainText, "Memory Value")

        // On macOS (non-deferred), switching to .appleHost refreshes readouts and keeps the switch status.
        macController.switchMode(.appleHost)
        XCTAssertEqual(macController.mode, .appleHost)
        XCTAssertEqual(macController.lastPlainText, "System Pasteboard Value")
        XCTAssertEqual(macController.lastOperation, "Switched to \(ClipboardBackendMode.appleHost.rawValue)")
        XCTAssertNil(macController.lastError)
        XCTAssertEqual(appleSpy.readCallCount, 4)

        // On iOS (deferred), switching to .appleHost clears cached readouts, probes metadata only,
        // never triggers payload reads (avoiding iOS 16+ "Allow Paste" prompts), and keeps the status.
        appleSpy.resetReadCounts()
        let iosController = ClipboardShowcaseController(
            mode: .inMemory,
            appleHost: appleSpy,
            memoryHost: memoryHost,
            deferSystemPasteboardReads: true
        )
        iosController.writePlainText("Memory Value")
        iosController.writeRich(RichClipboardPayload(plainText: "Rich", html: "<b>Rich</b>", rtf: nil))
        iosController.writeSamplePng()
        iosController.writeFiles(["/tmp/example.txt"])
        XCTAssertEqual(iosController.lastFiles, ["/tmp/example.txt"])

        iosController.switchMode(.appleHost)
        XCTAssertEqual(iosController.mode, .appleHost)
        XCTAssertEqual(iosController.lastOperation, "Switched to \(ClipboardBackendMode.appleHost.rawValue)")
        XCTAssertNil(iosController.lastError)
        XCTAssertNil(iosController.lastPlainText)
        XCTAssertNil(iosController.lastRich)
        XCTAssertNil(iosController.lastPngBytes)
        XCTAssertNil(iosController.lastPngImage)
        XCTAssertNil(iosController.lastFiles)
        XCTAssertTrue(iosController.hasText)
        XCTAssertEqual(iosController.formatPresence[.plainText], true)
        XCTAssertEqual(appleSpy.readCallCount, 0, "iOS switchMode(.appleHost) must not read pasteboard payloads")
        XCTAssertGreaterThan(appleSpy.probeCallCount, 0)

        // Switching back to .inMemory refreshes in-memory payloads and preserves the switch status.
        iosController.switchMode(.inMemory)
        XCTAssertEqual(iosController.mode, .inMemory)
        XCTAssertEqual(iosController.lastOperation, "Switched to \(ClipboardBackendMode.inMemory.rawValue)")
        XCTAssertEqual(iosController.lastFiles, ["/tmp/example.txt"])
        XCTAssertNil(iosController.lastError)
    }

    func testSwitchModeClearsStaleReadoutsWhenTargetHostThrowsDuringRefreshAll() {
        enum FailingRead {
            case readText, readRich, readImagePng, readFiles
        }

        for failure in [FailingRead.readText, .readRich, .readImagePng, .readFiles] {
            let failingApple = SpyClipboardHost()
            switch failure {
            case .readText: failingApple.throwOnReadText = DirectError.status(ModStatus.ioError.rawValue)
            case .readRich: failingApple.throwOnReadRich = DirectError.status(ModStatus.ioError.rawValue)
            case .readImagePng: failingApple.throwOnReadImagePng = DirectError.status(ModStatus.ioError.rawValue)
            case .readFiles: failingApple.throwOnReadFiles = DirectError.status(ModStatus.ioError.rawValue)
            }

            let memoryHost = InMemoryClipboardHost()
            let controller = ClipboardShowcaseController(
                mode: .inMemory,
                appleHost: failingApple,
                memoryHost: memoryHost,
                deferSystemPasteboardReads: false
            )

            // Populate cached readouts on the source backend before switching.
            switch failure {
            case .readText:
                controller.writePlainText("Memory Secret")
                XCTAssertEqual(controller.lastPlainText, "Memory Secret")
            case .readRich:
                controller.writeRich(RichClipboardPayload(plainText: "Memory Rich", html: "<b>Rich</b>", rtf: nil))
                XCTAssertNotNil(controller.lastRich)
            case .readImagePng:
                controller.writeSamplePng()
                XCTAssertNotNil(controller.lastPngBytes)
                XCTAssertNotNil(controller.lastPngImage)
            case .readFiles:
                controller.writeFiles(["/tmp/memory-only.txt"])
                XCTAssertEqual(controller.lastFiles, ["/tmp/memory-only.txt"])
            }

            controller.switchMode(.appleHost)
            XCTAssertEqual(controller.mode, .appleHost)
            XCTAssertNotNil(controller.lastError, "Expected refresh error for \(failure)")
            XCTAssertNil(controller.lastPlainText, "Stale plain text leaked across switchMode on \(failure)")
            XCTAssertNil(controller.lastRich, "Stale rich payload leaked across switchMode on \(failure)")
            XCTAssertNil(controller.lastPngBytes, "Stale PNG bytes leaked across switchMode on \(failure)")
            XCTAssertNil(controller.lastPngImage, "Stale PNG image leaked across switchMode on \(failure)")
            XCTAssertNil(controller.lastFiles, "Stale files leaked across switchMode on \(failure)")
        }
    }
}

private final class SpyClipboardHost: HybridClipboardHost, @unchecked Sendable {
    private let inner = InMemoryClipboardHost()
    private let lock = NSLock()
    private var _readCallCount = 0
    private var _probeCallCount = 0
    var throwOnReadText: Error?
    var throwOnReadRich: Error?
    var throwOnReadImagePng: Error?
    var throwOnReadFiles: Error?

    var readCallCount: Int { lock.withLock { _readCallCount } }
    var probeCallCount: Int { lock.withLock { _probeCallCount } }

    func resetReadCounts() {
        lock.withLock {
            _readCallCount = 0
            _probeCallCount = 0
        }
    }

    func readText(surface: NvSurfaceToken) throws -> String? {
        lock.withLock { _readCallCount += 1 }
        if let err = throwOnReadText { throw err }
        return try inner.readText(surface: surface)
    }

    func writeText(surface: NvSurfaceToken, text: String) throws {
        try inner.writeText(surface: surface, text: text)
    }

    func clear(surface: NvSurfaceToken) throws {
        try inner.clear(surface: surface)
    }

    func hasText(surface: NvSurfaceToken) throws -> Bool {
        lock.withLock { _probeCallCount += 1 }
        return try inner.hasText(surface: surface)
    }

    func readRich(surface: NvSurfaceToken) throws -> RichClipboardPayload? {
        lock.withLock { _readCallCount += 1 }
        if let err = throwOnReadRich { throw err }
        return try inner.readRich(surface: surface)
    }

    func writeRich(surface: NvSurfaceToken, payload: RichClipboardPayload) throws {
        try inner.writeRich(surface: surface, payload: payload)
    }

    func readImagePng(surface: NvSurfaceToken) throws -> [UInt8]? {
        lock.withLock { _readCallCount += 1 }
        if let err = throwOnReadImagePng { throw err }
        return try inner.readImagePng(surface: surface)
    }

    func writeImagePng(surface: NvSurfaceToken, png: [UInt8]) throws {
        try inner.writeImagePng(surface: surface, png: png)
    }

    func readFiles(surface: NvSurfaceToken) throws -> [String]? {
        lock.withLock { _readCallCount += 1 }
        if let err = throwOnReadFiles { throw err }
        return try inner.readFiles(surface: surface)
    }

    func writeFiles(surface: NvSurfaceToken, paths: [String]) throws {
        try inner.writeFiles(surface: surface, paths: paths)
    }

    func hasFormat(surface: NvSurfaceToken, format: ClipboardFormat) throws -> Bool {
        lock.withLock { _probeCallCount += 1 }
        return try inner.hasFormat(surface: surface, format: format)
    }

    func readTextAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<String?, DirectError>) -> Void
    ) {
        lock.withLock { _readCallCount += 1 }
        inner.readTextAsync(surface: surface, requestId: requestId, completion: completion)
    }

    func writeTextAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        text: String,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        inner.writeTextAsync(surface: surface, requestId: requestId, text: text, completion: completion)
    }

    func readRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<RichClipboardPayload?, DirectError>) -> Void
    ) {
        lock.withLock { _readCallCount += 1 }
        inner.readRichAsync(surface: surface, requestId: requestId, completion: completion)
    }

    func writeRichAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        payload: RichClipboardPayload,
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        inner.writeRichAsync(surface: surface, requestId: requestId, payload: payload, completion: completion)
    }

    func readImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[UInt8]?, DirectError>) -> Void
    ) {
        lock.withLock { _readCallCount += 1 }
        inner.readImagePngAsync(surface: surface, requestId: requestId, completion: completion)
    }

    func writeImagePngAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        png: [UInt8],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        inner.writeImagePngAsync(surface: surface, requestId: requestId, png: png, completion: completion)
    }

    func readFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        completion: @escaping @Sendable (Result<[String]?, DirectError>) -> Void
    ) {
        lock.withLock { _readCallCount += 1 }
        inner.readFilesAsync(surface: surface, requestId: requestId, completion: completion)
    }

    func writeFilesAsync(
        surface: NvSurfaceToken,
        requestId: UInt64,
        paths: [String],
        completion: @escaping @Sendable (Result<Void, DirectError>) -> Void
    ) {
        inner.writeFilesAsync(surface: surface, requestId: requestId, paths: paths, completion: completion)
    }
}

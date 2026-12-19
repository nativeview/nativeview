import CNvAbi
import Darwin
import Foundation
#if os(macOS)
import AppKit
#endif
import NativeViewClipboardApple
import NativeViewHost
import XCTest

final class AppleClipboardHostTests: XCTestCase {
    private let surface = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testNamedPasteboardRoundTripLargeUtf8EmptyNulAndAsync() throws {
        let pbName = "io.github.nativeview.test.clipboard.apple.\(getpid()).\(UUID().uuidString)"
        let host = AppleClipboardHost(pasteboardName: pbName)

        try host.clear(surface: surface)
        XCTAssertFalse(try host.hasText(surface: surface))
        XCTAssertNil(try host.readText(surface: surface))

        // >20 KiB UTF-8 + emoji + BOM round-trip through the canonical C/ObjC core.
        let large = String(repeating: "A", count: 20_480) + "-apple-core-🚀-\u{FEFF}"
        try host.writeText(surface: surface, text: large)
        XCTAssertTrue(try host.hasText(surface: surface))
        XCTAssertEqual(try host.readText(surface: surface), large)

        // Empty string: readText returns Some(""), hasText returns false on macOS.
        try host.writeText(surface: surface, text: "")
        XCTAssertEqual(try host.readText(surface: surface), "")
        #if os(macOS)
        XCTAssertFalse(try host.hasText(surface: surface))
        #endif

        // Embedded NUL byte rejected with ModStatus.invalidArg.
        XCTAssertThrowsError(try host.writeText(surface: surface, text: "abc\0def")) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        // Async writeTextAsync + readTextAsync round-trip.
        final class WriteBox: @unchecked Sendable { var result: Result<Void, DirectError>? }
        final class ReadBox: @unchecked Sendable { var result: Result<String?, DirectError>? }
        let writeBox = WriteBox()
        let writeExp = expectation(description: "writeTextAsync")
        host.writeTextAsync(surface: surface, requestId: 10, text: "async-write-ok-🚀") { res in
            writeBox.result = res
            writeExp.fulfill()
        }
        wait(for: [writeExp], timeout: 2.0)
        if case .failure(let err) = writeBox.result {
            XCTFail("writeTextAsync failed: \(err)")
        }

        let readBox = ReadBox()
        let readExp = expectation(description: "readTextAsync")
        host.readTextAsync(surface: surface, requestId: 11) { res in
            readBox.result = res
            readExp.fulfill()
        }
        wait(for: [readExp], timeout: 2.0)
        if case .success(let got) = readBox.result {
            XCTAssertEqual(got, "async-write-ok-🚀")
        } else {
            XCTFail("readTextAsync failed: \(String(describing: readBox.result))")
        }

        // Async writeTextAsync rejects embedded NUL via completion(.failure(.status(invalidArg))).
        let badWriteBox = WriteBox()
        let badWriteExp = expectation(description: "writeTextAsync NUL")
        host.writeTextAsync(surface: surface, requestId: 12, text: "bad\0nul") { res in
            badWriteBox.result = res
            badWriteExp.fulfill()
        }
        wait(for: [badWriteExp], timeout: 2.0)
        if case .failure(.status(let code)) = badWriteBox.result {
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        } else {
            XCTFail("Expected invalidArg, got \(String(describing: badWriteBox.result))")
        }

        // Tombstone cancellation suppresses both readTextAsync and writeTextAsync.
        final class FlagBox: @unchecked Sendable { var called = false }
        let flag = FlagBox()
        host.cancel(surface: surface, requestId: 77)
        host.writeTextAsync(surface: surface, requestId: 77, text: "cancelled") { _ in flag.called = true }
        host.cancel(surface: surface, requestId: 78)
        host.readTextAsync(surface: surface, requestId: 78) { _ in flag.called = true }
        XCTAssertFalse(flag.called)
        XCTAssertEqual(try host.readText(surface: surface), "async-write-ok-🚀")

        try host.clear(surface: surface)
        XCTAssertFalse(try host.hasText(surface: surface))
        XCTAssertNil(try host.readText(surface: surface))

        // Rich multi-format round-trip (plain text + HTML + RTF) on named pasteboard.
        let rich = RichClipboardPayload(
            plainText: "Hello café 🚀",
            html: "<b>Hello caf\u{00E9} 🚀</b>",
            rtf: #"{\rtf1\ansi Hello}"#
        )
        try host.writeRich(surface: surface, payload: rich)
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .plainText))
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .html))
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .rtf))
        XCTAssertEqual(try host.readRich(surface: surface), rich)
        XCTAssertEqual(try host.readText(surface: surface), "Hello café 🚀")

        // HTML-only representation.
        let htmlOnly = RichClipboardPayload(plainText: nil, html: "<em>Only HTML</em>", rtf: nil)
        try host.writeRich(surface: surface, payload: htmlOnly)
        XCTAssertFalse(try host.hasFormat(surface: surface, format: .plainText))
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .html))
        XCTAssertFalse(try host.hasFormat(surface: surface, format: .rtf))
        XCTAssertEqual(try host.readRich(surface: surface), htmlOnly)

        try host.clear(surface: surface)
        XCTAssertNil(try host.readRich(surface: surface))

        // ImagePng round-trip + invalid PNG rejection + async.
        let samplePng: [UInt8] = [
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53, 0xDE,
        ]
        XCTAssertThrowsError(try host.writeImagePng(surface: surface, png: [1, 2, 3])) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
        try host.writeImagePng(surface: surface, png: samplePng)
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .imagePng))
        XCTAssertFalse(try host.hasFormat(surface: surface, format: .fileList))
        XCTAssertEqual(try host.readImagePng(surface: surface), samplePng)

        final class PngBox: @unchecked Sendable { var result: Result<[UInt8]?, DirectError>? }
        let pngBox = PngBox()
        let pngExp = expectation(description: "readImagePngAsync")
        host.readImagePngAsync(surface: surface, requestId: 30) { res in
            pngBox.result = res
            pngExp.fulfill()
        }
        wait(for: [pngExp], timeout: 2.0)
        if case .success(let got) = pngBox.result {
            XCTAssertEqual(got, samplePng)
        } else {
            XCTFail("readImagePngAsync failed: \(String(describing: pngBox.result))")
        }

        // FileList round-trip (spaces + Unicode) + empty list rejection + async.
        let files = ["/tmp/hello world.txt", "/tmp/caf\u{00E9}/doc.pdf"]
        XCTAssertThrowsError(try host.writeFiles(surface: surface, paths: [])) { err in
            guard case DirectError.status(let code) = err else {
                XCTFail("Expected DirectError.status, got \(err)")
                return
            }
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }
        try host.writeFiles(surface: surface, paths: files)
        XCTAssertTrue(try host.hasFormat(surface: surface, format: .fileList))
        XCTAssertFalse(try host.hasFormat(surface: surface, format: .imagePng))
        XCTAssertEqual(try host.readFiles(surface: surface), files)

        final class FilesBox: @unchecked Sendable { var result: Result<[String]?, DirectError>? }
        let filesBox = FilesBox()
        let filesExp = expectation(description: "readFilesAsync")
        host.readFilesAsync(surface: surface, requestId: 31) { res in
            filesBox.result = res
            filesExp.fulfill()
        }
        wait(for: [filesExp], timeout: 2.0)
        if case .success(let got) = filesBox.result {
            XCTAssertEqual(got, files)
        } else {
            XCTFail("readFilesAsync failed: \(String(describing: filesBox.result))")
        }

        // Malformed file://, remote-host file://, and %00 file:// rejected on write with invalidArg.
        for bad in [
            "file:///tmp/unencoded space.txt",
            "FILE:///tmp/unencoded space.txt",
            "file://evil.host/etc/passwd",
            "file:///tmp/bad%00.txt",
        ] {
            XCTAssertThrowsError(try host.writeFiles(surface: surface, paths: [bad])) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("Expected DirectError.status for \(bad), got \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
            }
        }

        // Valid localhost file:// URI is accepted and round-trips to its local path.
        try host.writeFiles(surface: surface, paths: ["FILE://LOCALHOST/tmp/ok%20file.txt"])
        XCTAssertEqual(try host.readFiles(surface: surface), ["/tmp/ok file.txt"])

        #if os(macOS)
        // Remote-host and %00 file URLs placed directly on NSPasteboard are rejected on read with codec.
        let rawPb = NSPasteboard(name: NSPasteboard.Name(pbName))
        if let remoteUrl = URL(string: "file://evil.host/etc/passwd") {
            rawPb.clearContents()
            rawPb.writeObjects([remoteUrl as NSURL])
            XCTAssertThrowsError(try host.readFiles(surface: surface)) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("Expected DirectError.status for remote host, got \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.codec.rawValue)
            }
        }
        if let nulUrl = URL(string: "file:///tmp/bad%00.txt") {
            rawPb.clearContents()
            rawPb.writeObjects([nulUrl as NSURL])
            XCTAssertThrowsError(try host.readFiles(surface: surface)) { err in
                guard case DirectError.status(let code) = err else {
                    XCTFail("Expected DirectError.status for %00 URL, got \(err)")
                    return
                }
                XCTAssertEqual(code, ModStatus.codec.rawValue)
            }
        }
        #endif

        try host.clear(surface: surface)
        XCTAssertFalse(try host.hasFormat(surface: surface, format: .fileList))
        XCTAssertNil(try host.readFiles(surface: surface))
    }

    func testClipboardValidationReadsNvClipboardPolicy() {
        XCTAssertEqual(ClipboardValidation.pngSignature, NvClipboardPolicy.clipboardPngSignature.map(UInt8.init))
        XCTAssertEqual(ClipboardValidation.maxImagePngBytes, NvClipboardPolicy.clipboardMaxImagePngBytes)
        XCTAssertEqual(ClipboardValidation.maxFileListCount, NvClipboardPolicy.clipboardMaxFileListCount)

        XCTAssertNil(ClipboardValidation.validatePlainText("ok"))
        XCTAssertNotNil(ClipboardValidation.validatePlainText("bad\0nul"))
        XCTAssertFalse(
            ClipboardValidation.validateRichPayload(
                RichClipboardPayload(plainText: nil, html: nil, rtf: nil)
            ).isEmpty
        )
        XCTAssertNil(ClipboardValidation.validatePngBytes(ClipboardValidation.pngSignature))
        XCTAssertNotNil(ClipboardValidation.validatePngBytes([0x47, 0x49, 0x46, 0x38, 0x39, 0x61, 0x00, 0x00]))
        XCTAssertNotNil(ClipboardValidation.validateFilePaths([]))
        XCTAssertNil(ClipboardValidation.validateFilePaths(["/tmp/file.txt"]))
        XCTAssertNotNil(ClipboardValidation.validateFilePaths(["file://evil.host/etc/passwd"]))
        XCTAssertNotNil(ClipboardValidation.validateFilePaths(["file:///tmp/bad%00.txt"]))
    }

    func testWritePngAndRtfZeroCopySurvivesCallerBufferPoison() throws {
        let pbName = "io.github.nativeview.test.clipboard.zerocopy.\(getpid()).\(UUID().uuidString)"
        let host = AppleClipboardHost(pasteboardName: pbName)
        defer { try? host.clear(surface: surface) }

        var png = ClipboardValidation.pngSignature
        png.append(contentsOf: (0..<1024).map { UInt8($0 & 0xFF) })
        let expectedPng = png
        try host.writeImagePng(surface: surface, png: png)
        // Mutate caller buffer immediately; NSPasteboard must have serialized synchronously.
        for i in 0..<png.count { png[i] = 0xDE }
        XCTAssertEqual(try host.readImagePng(surface: surface), expectedPng)

        let rtf = #"{\rtf1\ansi Zero-copy macOS pasteboard payload}"#
        try host.writeRich(surface: surface, payload: RichClipboardPayload(plainText: nil, html: nil, rtf: rtf))
        XCTAssertEqual(try host.readRich(surface: surface)?.rtf, rtf)
    }
}

import Darwin
import Foundation
import XCTest

import NativeViewAssetsAppleCore

/// The Apple `asset://` core (`nv_asset_path.h` + `nv_asset_apple.h`, shared with the Apple image
/// leaf): the shared policy vectors and every read edge case.
final class AssetsAppleCoreTests: XCTestCase {
    private var tmp: URL!

    override func setUpWithError() throws {
        tmp = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv_assets_apple_\(getpid())_\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmp.appendingPathComponent("root/icons"), withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: tmp)
    }

    private var root: URL { tmp.appendingPathComponent("root") }

    private func write(_ rel: String, _ bytes: [UInt8]) throws {
        try Data(bytes).write(to: tmp.appendingPathComponent(rel))
    }

    private final class Sink { var bytes: [UInt8]? }

    /// `(status, bytes, size)` of `nv_assets_apple_read(root, uri, max)`.
    private func read(_ uri: String, root: URL? = nil, max: UInt64 = UInt64(NV_ASSET_DEFAULT_MAX_BYTES))
        -> (NvAssetStatus, [UInt8]?, UInt64)
    {
        let sink = Sink()
        var size: UInt64 = 0
        let base = (root ?? self.root).path
        let rc = base.withCString { rootPtr in
            uri.withCString { uriPtr in
                nv_assets_apple_read(
                    rootPtr, strlen(rootPtr), uriPtr, strlen(uriPtr), max, &size,
                    { ctx, ptr, len in
                        let sink = Unmanaged<Sink>.fromOpaque(ctx!).takeUnretainedValue()
                        sink.bytes = len == 0 ? [] : Array(UnsafeBufferPointer(start: ptr, count: len))
                    },
                    Unmanaged.passUnretained(sink).toOpaque())
            }
        }
        return (NvAssetStatus(rawValue: UInt32(bitPattern: rc)), sink.bytes, size)
    }

    func testSharedPolicyVectors() throws {
        let fixture = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
            .appendingPathComponent("tests/fixtures/relative_paths.tsv")
        let lines = try String(contentsOf: fixture, encoding: .utf8).split(separator: "\n", omittingEmptySubsequences: true)
        var checked = 0
        for line in lines where !line.hasPrefix("#") {
            let parts = line.split(separator: "\t", maxSplits: 1, omittingEmptySubsequences: false)
            let rel = String(parts[0]), expected = String(parts[1])
            var out = [CChar](repeating: 0, count: rel.utf8.count + 1)
            let status = rel.withCString { nv_asset_decode_relative($0, strlen($0), &out, out.count) }
            let actual: String
            switch status {
            case NV_ASSET_OK:
                actual = "ok:" + String(decoding: out.prefix { $0 != 0 }.map { UInt8(bitPattern: $0) }, as: UTF8.self)
            case NV_ASSET_INVALID_URI: actual = "invalid_uri"
            case NV_ASSET_INVALID_ENCODING: actual = "invalid_encoding"
            case NV_ASSET_PATH_TRAVERSAL: actual = "traversal"
            default: actual = "status \(status.rawValue)"
            }
            XCTAssertEqual(actual, expected, "rel \(rel.debugDescription)")
            checked += 1
        }
        XCTAssertGreaterThanOrEqual(checked, 30)
    }

    private static let fixtures = URL(fileURLWithPath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appendingPathComponent("tests/fixtures")

    /// Expands the fixture's `\u{HEX}` code-point escapes.
    private static func unescape(_ s: Substring) -> String {
        var out = ""
        var rest = s[...]
        while let at = rest.range(of: "\\u{") {
            out += rest[..<at.lowerBound]
            let end = rest[at.upperBound...].firstIndex(of: "}")!
            out.unicodeScalars.append(Unicode.Scalar(UInt32(rest[at.upperBound..<end], radix: 16)!)!)
            rest = rest[rest.index(after: end)...]
        }
        return out + rest
    }

    func testSharedSchemeVectors() throws {
        let text = try String(contentsOf: Self.fixtures.appendingPathComponent("asset_uris.tsv"), encoding: .utf8)
        var checked = 0
        for line in text.split(separator: "\n", omittingEmptySubsequences: true) where !line.hasPrefix("#") {
            let parts = line.split(separator: "\t", maxSplits: 1, omittingEmptySubsequences: false)
            let uri = Self.unescape(parts[0]), expected = Self.unescape(parts[1])
            var n = 0
            let utf8 = Array(uri.utf8)
            let actual: String = utf8.withUnsafeBufferPointer { buf in
                buf.withMemoryRebound(to: CChar.self) { chars in
                    guard let p = nv_asset_strip_scheme(chars.baseAddress, chars.count, &n) else { return "none" }
                    return String(decoding: UnsafeRawBufferPointer(start: p, count: n), as: UTF8.self)
                }
            }
            XCTAssertEqual(actual, expected, "uri \(uri.debugDescription)")
            checked += 1
        }
        XCTAssertGreaterThanOrEqual(checked, 18)
    }

    func testReadsFilesCaseInsensitiveSchemeAndRejectsOtherSchemes() throws {
        try write("root/icons/mark.bin", Array("hello".utf8))
        try write("root/a b.bin", [1, 2])
        XCTAssertEqual(read("asset://icons/mark.bin").1, Array("hello".utf8))
        XCTAssertEqual(read("  ASSET://icons/mark.bin\n").1, Array("hello".utf8))
        XCTAssertEqual(read("asset://a%20b.bin").1, [1, 2])
        for other in ["file:///etc/passwd", "assets://a", "asset:/a", ""] {
            XCTAssertEqual(read(other).0, NV_ASSET_NOT_HANDLED, other)
        }
    }

    func testTraversalInEveryEncoding() throws {
        try write("secret.bin", [9])
        for uri in [
            "asset://../secret.bin", "asset://icons/../../secret.bin", "asset:///etc/passwd",
            "asset://%2Fetc%2Fpasswd", "asset://icons\\x", "asset://%5Cx", "asset://%2e%2e/secret.bin",
            "asset://%2E%2E%2Fsecret.bin", "asset://x%00.png", "asset://C:/x",
        ] {
            XCTAssertEqual(read(uri).0, NV_ASSET_PATH_TRAVERSAL, uri)
        }
        XCTAssertEqual(read("asset://%zz").0, NV_ASSET_INVALID_URI)
        XCTAssertEqual(read("asset://%ff").0, NV_ASSET_INVALID_ENCODING)
    }

    func testSymlinksStayInsideRoot() throws {
        let fm = FileManager.default
        try write("secret.bin", [9])
        try write("root/icons/real.bin", [7])
        try fm.createSymbolicLink(at: root.appendingPathComponent("escape.bin"), withDestinationURL: tmp.appendingPathComponent("secret.bin"))
        try fm.createSymbolicLink(at: root.appendingPathComponent("up"), withDestinationURL: tmp)
        try fm.createSymbolicLink(at: root.appendingPathComponent("alias.bin"), withDestinationURL: root.appendingPathComponent("icons/real.bin"))
        try fm.createDirectory(at: tmp.appendingPathComponent("root-evil"), withIntermediateDirectories: true)
        try write("root-evil/x.bin", [6])
        try fm.createSymbolicLink(at: root.appendingPathComponent("prefix.bin"), withDestinationURL: tmp.appendingPathComponent("root-evil/x.bin"))
        XCTAssertEqual(read("asset://escape.bin").0, NV_ASSET_PATH_TRAVERSAL)
        XCTAssertEqual(read("asset://up/secret.bin").0, NV_ASSET_PATH_TRAVERSAL)
        XCTAssertEqual(read("asset://prefix.bin").0, NV_ASSET_PATH_TRAVERSAL)
        XCTAssertEqual(read("asset://alias.bin").1, [7])
        let linkedRoot = tmp.appendingPathComponent("linked-root")
        try fm.createSymbolicLink(at: linkedRoot, withDestinationURL: root)
        XCTAssertEqual(read("asset://icons/real.bin", root: linkedRoot).1, [7])
    }

    func testMissingDirectoriesFifosAndByteCap() throws {
        try write("root/exact.bin", [UInt8](repeating: 1, count: 32))
        try write("root/big.bin", [UInt8](repeating: 1, count: 33))
        try write("root/empty.bin", [])
        XCTAssertEqual(read("asset://missing.bin").0, NV_ASSET_NOT_FOUND)
        XCTAssertEqual(read("asset://icons/x.bin", root: tmp.appendingPathComponent("nope")).0, NV_ASSET_NOT_FOUND)
        XCTAssertEqual(read("asset://icons").0, NV_ASSET_NOT_REGULAR_FILE)
        XCTAssertEqual(mkfifo(root.appendingPathComponent("pipe").path, 0o600), 0)
        XCTAssertEqual(read("asset://pipe").0, NV_ASSET_NOT_REGULAR_FILE)
        XCTAssertEqual(read("asset://exact.bin", max: 32).1?.count, 32)
        XCTAssertEqual(read("asset://empty.bin", max: 0).1, [])
        let big = read("asset://big.bin", max: 32)
        XCTAssertEqual(big.0, NV_ASSET_TOO_LARGE)
        XCTAssertEqual(big.2, 33)
    }

    func testRootIsBundleResourcesOrExecutableAssets() throws {
        final class Box { var value: String? }
        let box = Box()
        let rc = nv_assets_apple_root({ ctx, ptr, len in
            let box = Unmanaged<Box>.fromOpaque(ctx!).takeUnretainedValue()
            box.value = String(decoding: UnsafeBufferPointer(start: ptr, count: len), as: UTF8.self)
        }, Unmanaged.passUnretained(box).toOpaque())
        XCTAssertEqual(rc, Int32(NV_ASSET_OK.rawValue))
        let root = try XCTUnwrap(box.value)
        XCTAssertTrue(root.hasPrefix("/"), root)
        if Bundle.main.bundlePath.lowercased().hasSuffix(".app") {
            #if os(macOS)
            XCTAssertEqual(root, Bundle.main.resourcePath)
            #else
            XCTAssertEqual(root, (Bundle.main.resourcePath ?? "") + "/assets")
            #endif
        } else {
            XCTAssertTrue(root.hasSuffix("/assets"), root)
        }
    }
}

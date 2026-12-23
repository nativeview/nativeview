import CNvAbi
import Foundation
import NativeViewHost
import XCTest

@testable import NativeViewFilesystemApple

final class AppleFilesystemHostTests: XCTestCase {
    private let surf = NvSurfaceToken(surface_id: 1, reload_gen: 1)

    func testStandardPathsResolveNonEmptyAbsolutePaths() throws {
        let host = AppleFilesystemHost()
        for kind in [StandardPathKind.data, .cache, .config, .temp, .documents, .downloads] {
            #if os(macOS)
            let p = try host.standardPath(surface: surf, kind: kind)
            XCTAssertTrue(p.hasPrefix("/"), "expected absolute path for \(kind), got \(p)")
            XCTAssertFalse(p.count > 1 && p.hasSuffix("/"), "trailing slash must be stripped: \(p)")
            #else
            if kind == .downloads {
                XCTAssertThrowsError(try host.standardPath(surface: surf, kind: kind))
            } else {
                let p = try host.standardPath(surface: surf, kind: kind)
                XCTAssertTrue(p.hasPrefix("/"))
            }
            #endif
        }
    }

    func testFilterExtensionSanitization() {
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension("png"), "png")
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension(".jpg"), "jpg")
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension("  *.webp\t"), "webp")
        XCTAssertEqual(AppleFilesystemHost.sanitizeExtension("...tar.gz"), "tar.gz")
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension(""))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("*."))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("bad/ext"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("a\\b"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("a;b"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("a*b"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("a?b"))
        XCTAssertNil(AppleFilesystemHost.sanitizeExtension("bad ext"))
    }

    func testCancelBeforePresentAndDestroyHeadlessSafety() {
        final class Box: @unchecked Sendable {
            var count = 0
            var status: Int32 = 0
        }

        let host = AppleFilesystemHost()

        // 1. pickFiles cancelled synchronously before main queue presents any panel.
        let pickBox = Box()
        host.pickFiles(
            surface: surf,
            requestId: 101,
            opts: FilePickerOptions(
                title: "Headless Pick",
                filters: [
                    FileFilter(name: "Images", extensions: ["*.png", ".jpg", "image/webp", "bad/ext"]),
                ],
                allowMultiple: true
            )
        ) { res in
            pickBox.count += 1
            if case .failure(.status(let code)) = res { pickBox.status = code }
        }
        host.cancel(surface: surf, requestId: 101)
        XCTAssertEqual(pickBox.count, 1)
        XCTAssertEqual(pickBox.status, ModStatus.cancelled.rawValue)

        // 2. saveFile cancelled synchronously before main queue presents any panel.
        let saveBox = Box()
        host.saveFile(
            surface: surf,
            requestId: 102,
            opts: SaveFileOptions(
                title: "Headless Save",
                defaultName: "scene.nv",
                filters: [FileFilter(name: "NV", extensions: ["nv"])]
            )
        ) { res in
            saveBox.count += 1
            if case .failure(.status(let code)) = res { saveBox.status = code }
        }
        host.cancel(surface: surf, requestId: 102)
        XCTAssertEqual(saveBox.count, 1)
        XCTAssertEqual(saveBox.status, ModStatus.cancelled.rawValue)

        // 3. Reusing an active requestId cleanly cancels the displaced request, and deinit cancels remaining.
        let displacedBox = Box()
        let deinitBox = Box()
        do {
            let transient = AppleFilesystemHost()
            transient.pickFiles(surface: surf, requestId: 200, opts: FilePickerOptions()) { res in
                displacedBox.count += 1
                if case .failure(.status(let code)) = res { displacedBox.status = code }
            }
            transient.pickFiles(surface: surf, requestId: 200, opts: FilePickerOptions()) { res in
                deinitBox.count += 1
                if case .failure(.status(let code)) = res { deinitBox.status = code }
            }
            XCTAssertEqual(displacedBox.count, 1)
            XCTAssertEqual(displacedBox.status, ModStatus.cancelled.rawValue)
            XCTAssertEqual(deinitBox.count, 0)
        }
        XCTAssertEqual(deinitBox.count, 1)
        XCTAssertEqual(deinitBox.status, ModStatus.cancelled.rawValue)

        // Pump main runloop briefly to ensure cancelled main-queue blocks drop silently without UI.
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
        XCTAssertEqual(pickBox.count, 1)
        XCTAssertEqual(saveBox.count, 1)
        XCTAssertEqual(displacedBox.count, 1)
        XCTAssertEqual(deinitBox.count, 1)
    }

    func testWithPackedFiltersPacksIntoSingleContiguousSlab() {
        let filters = [
            FileFilter(name: "Images", extensions: ["png", "jpg", "webp"]),
            FileFilter(name: "Documents", extensions: ["pdf", "txt", "md"]),
            FileFilter(name: "", extensions: ["json"]),
            FileFilter(name: "EmptyExts", extensions: []),
        ]
        withPackedFilters(filters) { ptr, count in
            XCTAssertEqual(count, filters.count)
            guard let base = ptr else {
                XCTFail("expected non-null packed filter pointer")
                return
            }
            let baseAddr = UInt(bitPattern: base)
            let maxSpan: UInt = 4096
            for (i, expected) in filters.enumerated() {
                let cFilter = base[i]
                XCTAssertEqual(cFilter.name_len, expected.name.utf8.count)
                if expected.name.isEmpty {
                    XCTAssertNil(cFilter.name)
                } else {
                    let namePtr = cFilter.name!
                    let nameAddr = UInt(bitPattern: namePtr)
                    XCTAssertGreaterThanOrEqual(nameAddr, baseAddr)
                    XCTAssertLessThan(nameAddr - baseAddr, maxSpan, "name bytes must reside in single slab")
                    let gotName = String(
                        decoding: UnsafeBufferPointer(
                            start: UnsafeRawPointer(namePtr).assumingMemoryBound(to: UInt8.self),
                            count: cFilter.name_len
                        ),
                        as: UTF8.self
                    )
                    XCTAssertEqual(gotName, expected.name)
                }
                XCTAssertEqual(cFilter.extension_count, expected.extensions.count)
                if expected.extensions.isEmpty {
                    XCTAssertNil(cFilter.extensions)
                    XCTAssertNil(cFilter.extension_lens)
                } else {
                    let extPtrsAddr = UInt(bitPattern: cFilter.extensions!)
                    let extLensAddr = UInt(bitPattern: cFilter.extension_lens!)
                    XCTAssertGreaterThanOrEqual(extPtrsAddr, baseAddr)
                    XCTAssertLessThan(extPtrsAddr - baseAddr, maxSpan)
                    XCTAssertGreaterThanOrEqual(extLensAddr, baseAddr)
                    XCTAssertLessThan(extLensAddr - baseAddr, maxSpan)
                    for (j, expExt) in expected.extensions.enumerated() {
                        let ePtr = cFilter.extensions![j]!
                        let eLen = cFilter.extension_lens![j]
                        let eAddr = UInt(bitPattern: ePtr)
                        XCTAssertGreaterThanOrEqual(eAddr, baseAddr)
                        XCTAssertLessThan(eAddr - baseAddr, maxSpan, "extension bytes must reside in single slab")
                        XCTAssertEqual(eLen, expExt.utf8.count)
                        let gotExt = String(
                            decoding: UnsafeBufferPointer(
                                start: UnsafeRawPointer(ePtr).assumingMemoryBound(to: UInt8.self),
                                count: eLen
                            ),
                            as: UTF8.self
                        )
                        XCTAssertEqual(gotExt, expExt)
                    }
                }
            }
        }
        // Empty filters passes (nil, 0) with 0 allocations.
        withPackedFilters([]) { ptr, count in
            XCTAssertNil(ptr)
            XCTAssertEqual(count, 0)
        }
    }

    func testCapabilitiesFileIoAndSecurityScopedGrants() async throws {
        let host = AppleFilesystemHost()
        let client = FilesystemClient(provider: host, surface: surf)

        let caps = try client.capabilities()
        XCTAssertTrue(caps.supportsAppStorage)
        XCTAssertTrue(caps.supportsFileIo)
        XCTAssertTrue(caps.supportsPersistableGrants)
        XCTAssertTrue(caps.supportsRawPaths)

        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-fs-apple-v2-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let fileURL = tmpDir.appendingPathComponent("sample.bin")
        let path = fileURL.path
        let payload: [UInt8] = [0x4E, 0x56, 0x00, 0x01, 0xFE, 0xFF]

        // Missing file -> notFound; invalid empty/NUL -> invalidArg.
        do {
            _ = try await client.readFile(path)
            XCTFail("expected notFound")
        } catch DirectError.status(let code) {
            XCTAssertEqual(code, ModStatus.notFound.rawValue)
        }
        do {
            try await client.writeFile(uri: "", data: payload)
            XCTFail("expected invalidArg")
        } catch DirectError.status(let code) {
            XCTAssertEqual(code, ModStatus.invalidArg.rawValue)
        }

        // Write + read round-trip via raw path and file:// URL.
        try await client.writeFile(uri: path, data: payload)
        let readRaw = try await client.readFile(path)
        XCTAssertEqual(readRaw, payload)
        let readUri = try await client.readFile(fileURL.absoluteString)
        XCTAssertEqual(readUri, payload)

        // Grant check/request/persist/resolve/release lifecycle.
        let rwGrant = try await client.checkGrant(uri: path, mode: .readWrite)
        XCTAssertEqual(rwGrant, .granted)
        let reqGrant = try await client.requestGrant(uri: fileURL.absoluteString, mode: .read)
        XCTAssertEqual(reqGrant, .granted)
        let token = try await client.persistGrant(uri: path, mode: .readWrite)
        XCTAssertFalse(token.isEmpty)
        let resolved = try await client.resolveGrant(token)
        XCTAssertEqual(
            URL(fileURLWithPath: resolved).resolvingSymlinksInPath().path,
            fileURL.resolvingSymlinksInPath().path
        )
        try await client.releaseGrant(token)

        // Delete and verify missing afterward.
        try await client.deleteFile(path)
        let afterDeleteGrant = try await client.checkGrant(uri: path, mode: .read)
        XCTAssertEqual(afterDeleteGrant, .denied)
    }
}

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
}

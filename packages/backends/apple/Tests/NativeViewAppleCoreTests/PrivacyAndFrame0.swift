import Foundation
import NativeViewAppleSurface
import XCTest

final class PrivacyAndFrame0Tests: XCTestCase {
    private var tempDirs: [URL] = []

    override func tearDown() {
        nv_apple_privacy_veil_reset()
        for dir in tempDirs { try? FileManager.default.removeItem(at: dir) }
        tempDirs.removeAll()
        super.tearDown()
    }

    private func makeTempDir() -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-apple-privacy-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        tempDirs.append(dir)
        return dir
    }

    func testDisableFrame0CacheFlagSkipsPathAndPurgesStaleSnapshotFiles() throws {
        let caches = makeTempDir()
        let bundleId = "io.github.nativeview.privacy.test"
        let bundleDir = caches.appendingPathComponent(bundleId, isDirectory: true)
        try FileManager.default.createDirectory(at: bundleDir, withIntermediateDirectories: true)
        let f0 = bundleDir.appendingPathComponent("frame0.nv02")
        let snap = bundleDir.appendingPathComponent("frame0.nv02.snap")
        try Data("cached-frame".utf8).write(to: f0)
        try Data("cached-snap".utf8).write(to: snap)

        // Default (unset / false) preserves cache path and files.
        XCTAssertEqual(nv_apple_resolve_frame0_path(bundleId, caches.path, nil), f0.path)
        XCTAssertEqual(nv_apple_resolve_frame0_path(bundleId, caches.path, ["NvDisableFrame0Cache": false]), f0.path)
        XCTAssertTrue(FileManager.default.fileExists(atPath: f0.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: snap.path))

        // `NvDisableFrame0Cache = true` returns nil and removes both `frame0.nv02` and `.snap`.
        XCTAssertNil(nv_apple_resolve_frame0_path(bundleId, caches.path, ["NvDisableFrame0Cache": true]))
        XCTAssertFalse(FileManager.default.fileExists(atPath: f0.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: snap.path))

        // String `"YES"` is also accepted; empty bundle id returns nil cleanly.
        try Data("stale".utf8).write(to: f0)
        XCTAssertNil(nv_apple_resolve_frame0_path(bundleId, caches.path, ["NvDisableFrame0Cache": "YES"]))
        XCTAssertFalse(FileManager.default.fileExists(atPath: f0.path))
        XCTAssertNil(nv_apple_resolve_frame0_path("", caches.path, nil))
    }

    func testFrame0PathRejectsTraversalSymlinksAndNeverRecursesIntoDirectories() throws {
        let root = makeTempDir()
        let caches = root.appendingPathComponent("caches", isDirectory: true)
        let outside = root.appendingPathComponent("outside", isDirectory: true)
        try FileManager.default.createDirectory(at: caches, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: outside, withIntermediateDirectories: true)
        let outsideFile = outside.appendingPathComponent("frame0.nv02")
        try Data("keep-me".utf8).write(to: outsideFile)

        // Path traversal and multi-segment bundle ids must be rejected without touching outside files.
        for bad in [".", "..", "../outside", "a/b", "a\\b", "id\u{0}evil"] {
            XCTAssertNil(nv_apple_resolve_frame0_path(bad, caches.path, nil), "bad=\(bad)")
            XCTAssertNil(nv_apple_resolve_frame0_path(bad, caches.path, ["NvDisableFrame0Cache": true]), "bad=\(bad)")
        }
        XCTAssertTrue(FileManager.default.fileExists(atPath: outsideFile.path))

        // Symlinked parent directory under caches_dir must be rejected without unlinking target files.
        let symDir = caches.appendingPathComponent("com.sym.bundle")
        try FileManager.default.createSymbolicLink(at: symDir, withDestinationURL: outside)
        XCTAssertNil(nv_apple_resolve_frame0_path("com.sym.bundle", caches.path, nil))
        XCTAssertNil(nv_apple_resolve_frame0_path("com.sym.bundle", caches.path, ["NvDisableFrame0Cache": true]))
        XCTAssertTrue(FileManager.default.fileExists(atPath: outsideFile.path))

        // A directory planted at frame0.nv02 must never be recursively deleted by unlink(2).
        let plantedDir = caches.appendingPathComponent("com.dir.bundle/frame0.nv02", isDirectory: true)
        try FileManager.default.createDirectory(at: plantedDir, withIntermediateDirectories: true)
        let inner = plantedDir.appendingPathComponent("keep.txt")
        try Data("precious".utf8).write(to: inner)
        XCTAssertNil(nv_apple_resolve_frame0_path("com.dir.bundle", caches.path, ["NvDisableFrame0Cache": true]))
        XCTAssertTrue(FileManager.default.fileExists(atPath: inner.path))
    }

    func testPrivacyScreenPlistParsingAndMultiSceneVeilLifecycle() {
        XCTAssertFalse(nv_apple_privacy_screen_plist_enabled([:]))
        XCTAssertFalse(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": false]))
        XCTAssertTrue(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": true]))
        XCTAssertTrue(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": NSNumber(value: true)]))
        XCTAssertTrue(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": "true"]))
        XCTAssertTrue(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": "YES"]))
        XCTAssertFalse(nv_apple_privacy_screen_plist_enabled(["NvPrivacyScreen": "no"]))

        nv_apple_privacy_veil_reset()
        XCTAssertFalse(nv_apple_privacy_veil_is_enabled())
        // Disabled by default: resignActive / enterBackground create zero veils.
        XCTAssertFalse(nv_apple_privacy_veil_scene_resign_active(1))
        XCTAssertFalse(nv_apple_privacy_veil_scene_enter_background(1))
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 0)

        // Enable: covers every active multi-window UIWindowScene idempotently.
        nv_apple_privacy_veil_set_enabled(true)
        XCTAssertTrue(nv_apple_privacy_veil_is_enabled())
        XCTAssertTrue(nv_apple_privacy_veil_scene_resign_active(101))
        XCTAssertFalse(nv_apple_privacy_veil_scene_enter_background(101), "second show on same scene is idempotent")
        XCTAssertTrue(nv_apple_privacy_veil_scene_resign_active(202))
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 2)
        XCTAssertTrue(nv_apple_privacy_veil_is_scene_veiled(101))
        XCTAssertTrue(nv_apple_privacy_veil_is_scene_veiled(202))

        // Rapid foreground/background toggling on scene 101 leaves scene 202 veiled and leaks zero windows.
        XCTAssertTrue(nv_apple_privacy_veil_scene_become_active(101))
        XCTAssertFalse(nv_apple_privacy_veil_scene_become_active(101), "duplicate hide is a clean no-op")
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 1)
        XCTAssertFalse(nv_apple_privacy_veil_is_scene_veiled(101))
        XCTAssertTrue(nv_apple_privacy_veil_is_scene_veiled(202))

        XCTAssertTrue(nv_apple_privacy_veil_scene_resign_active(101))
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 2)

        // Disconnecting a veiled scene tears down its veil cleanly.
        XCTAssertTrue(nv_apple_privacy_veil_scene_disconnect(202))
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 1)
        XCTAssertFalse(nv_apple_privacy_veil_is_scene_veiled(202))

        // Disabling clears all remaining veils immediately.
        nv_apple_privacy_veil_set_enabled(false)
        XCTAssertEqual(nv_apple_privacy_veil_active_count(), 0)
        XCTAssertFalse(nv_apple_privacy_veil_is_scene_veiled(101))
    }
}

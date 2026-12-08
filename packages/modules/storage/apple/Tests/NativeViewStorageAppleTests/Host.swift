import Foundation
import NativeViewHost
import NativeViewStorageApple
import XCTest

final class AppleStorageHostTests: XCTestCase {
    private var suiteNames: [String] = []
    private var tempDirs: [URL] = []

    override func tearDown() {
        for suite in suiteNames {
            UserDefaults().removePersistentDomain(forName: suite)
        }
        suiteNames.removeAll()
        for dir in tempDirs {
            try? FileManager.default.removeItem(at: dir)
        }
        tempDirs.removeAll()
        super.tearDown()
    }

    private func makeIsolatedSuite() -> String {
        let suite = "io.github.nativeview.storage.test.\(UUID().uuidString)"
        suiteNames.append(suite)
        return suite
    }

    private func makeTempDir() -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("nv-storage-apple-test-\(UUID().uuidString)", isDirectory: true)
        tempDirs.append(dir)
        return dir
    }

    func testUserDefaultsHostCrudPrefixBatchAndReloadPersistence() throws {
        let suite = makeIsolatedSuite()
        let host = try AppleStorageHost(suiteName: suite)

        XCTAssertEqual(StorageDirectConstants.serviceId, 0x0018)
        XCTAssertEqual(StorageDirectConstants.method_get, 1)
        XCTAssertEqual(StorageDirectConstants.method_put, 2)
        XCTAssertEqual(StorageDirectConstants.method_delete, 3)

        let ns = "showcase_kv"
        XCTAssertNil(try host.get(namespace: ns, key: Array("missing".utf8)))
        XCTAssertFalse(try host.delete(namespace: ns, key: Array("missing".utf8)))

        try host.put(namespace: ns, key: Array("theme_pref".utf8), value: Array("dark-ocean".utf8))
        try host.put(namespace: ns, key: Array("draft_note".utf8), value: Array("café 🚀".utf8))
        try host.put(namespace: ns, key: Array("counter_bytes".utf8), value: [0x01, 0x00, 0x00, 0x00])
        try host.put(namespace: ns, key: Array("empty_val".utf8), value: [])

        XCTAssertEqual(try host.get(namespace: ns, key: Array("theme_pref".utf8)), Array("dark-ocean".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: Array("draft_note".utf8)), Array("café 🚀".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: Array("counter_bytes".utf8)), [0x01, 0x00, 0x00, 0x00])
        XCTAssertEqual(try host.get(namespace: ns, key: Array("empty_val".utf8)), [])

        // Prefix scan returns entries in lexicographical byte order.
        let prefixed = try host.scanPrefix(namespace: ns, prefix: Array("d".utf8), limit: 16)
        XCTAssertEqual(prefixed.map(\.key), [Array("draft_note".utf8)])

        // Namespace isolation.
        try host.put(namespace: "other_ns", key: Array("theme_pref".utf8), value: Array("light-sand".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: Array("theme_pref".utf8)), Array("dark-ocean".utf8))

        // Reload via fresh host instance sharing the same isolated suite verifies real persistence.
        let reloaded = try AppleStorageHost(suiteName: suite)
        XCTAssertEqual(try reloaded.get(namespace: ns, key: Array("draft_note".utf8)), Array("café 🚀".utf8))
        XCTAssertEqual(try reloaded.listKeys(namespace: ns).count, 4)

        // Atomic batch commit.
        try reloaded.commitBatch(namespace: ns, ops: [
            .put(key: Array("theme_pref".utf8), value: Array("high-contrast".utf8)),
            .delete(key: Array("empty_val".utf8)),
        ])
        XCTAssertEqual(try reloaded.get(namespace: ns, key: Array("theme_pref".utf8)), Array("high-contrast".utf8))
        XCTAssertNil(try reloaded.get(namespace: ns, key: Array("empty_val".utf8)))

        // Clear affects only the target namespace.
        XCTAssertEqual(try reloaded.clear(namespace: ns), 3)
        XCTAssertTrue(try reloaded.listKeys(namespace: ns).isEmpty)
        XCTAssertEqual(try reloaded.get(namespace: "other_ns", key: Array("theme_pref".utf8)), Array("light-sand".utf8))
    }

    func testFileStorageHostPersistenceAndValidation() throws {
        let dir = makeTempDir()
        let host = AppleFileStorageHost(rootDirectory: dir)

        try host.put(namespace: "disk_ns", key: [0x00, 0xFF, 0x10], value: [0xDE, 0xAD, 0x00, 0xBE, 0xEF])
        let reopened = AppleFileStorageHost(rootDirectory: dir)
        XCTAssertEqual(try reopened.get(namespace: "disk_ns", key: [0x00, 0xFF, 0x10]), [0xDE, 0xAD, 0x00, 0xBE, 0xEF])

        // Invalid namespace and key checks match nativeview-storage rules.
        for badNs in ["", ".", "..", "a..b", "bad.", "bad/ns", "CON", "com1", String(repeating: "a", count: 129)] {
            XCTAssertThrowsError(try reopened.put(namespace: badNs, key: [1], value: [2])) { err in
                XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue), "badNs=\(badNs)")
            }
        }
        XCTAssertThrowsError(try reopened.put(namespace: "disk_ns", key: [], value: [1])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        let oversizedKey = [UInt8](repeating: 0x41, count: StorageLimits.maxKeyLength + 1)
        XCTAssertThrowsError(try reopened.put(namespace: "disk_ns", key: oversizedKey, value: [1])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }

        // Batch validation rejects atomically before mutating any key.
        XCTAssertThrowsError(try reopened.commitBatch(namespace: "disk_ns", ops: [
            .put(key: Array("should_not_commit".utf8), value: Array("nope".utf8)),
            .put(key: [], value: [1]),
        ])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.invalidArg.rawValue))
        }
        XCTAssertNil(try reopened.get(namespace: "disk_ns", key: Array("should_not_commit".utf8)))
    }
}

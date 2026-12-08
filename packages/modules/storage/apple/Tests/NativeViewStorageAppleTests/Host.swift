import Darwin
import Foundation
import NativeViewHost
@testable import NativeViewStorageApple
import StorageHybridAbi
import XCTest

@_silgen_name("nv_mod_storage_swift_abi_service_id")
private func nvModStorageSwiftAbiServiceId() -> UInt32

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

        XCTAssertEqual(nvModStorageSwiftAbiServiceId(), 0x0018)

        // Regression guard for P0-1: StorageHybridAbi must never export weak nv_mod_storage_* stubs.
        let rtldDefault = UnsafeMutableRawPointer(bitPattern: -2)
        for symbol in [
            "nv_mod_storage_abi_version",
            "nv_mod_storage_schema_hash",
            "nv_mod_storage_create",
            "nv_mod_storage_destroy",
            "nv_mod_storage_get",
            "nv_mod_storage_put",
            "nv_mod_storage_delete",
            "nv_mod_storage_submit_batch",
        ] {
            XCTAssertNil(dlsym(rtldDefault, symbol), "unexpected weak/stub symbol exported: \(symbol)")
        }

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

    func testUserDefaultsHostStrictlyIsolatesFromGlobalAndArgumentDomains() throws {
        let suite = makeIsolatedSuite()
        let host = try AppleStorageHost(suiteName: suite)
        let ns = "iso_ns"
        let leakedKey = Array("leaked_from_outer_domain".utf8)
        let encodedLeakedKey = try StorageKeyCodec.encodeKey(namespace: ns, key: leakedKey)
        let leakedPayload = Data("should-not-leak".utf8)

        // Inject the exact encoded key into both UserDefaults.standard and NSArgumentDomain.
        let standard = UserDefaults.standard
        let priorArgDomain = standard.volatileDomain(forName: UserDefaults.argumentDomain)
        standard.set(leakedPayload, forKey: encodedLeakedKey)
        var argDomain = priorArgDomain
        argDomain[encodedLeakedKey] = leakedPayload
        standard.setVolatileDomain(argDomain, forName: UserDefaults.argumentDomain)
        defer {
            standard.removeObject(forKey: encodedLeakedKey)
            standard.setVolatileDomain(priorArgDomain, forName: UserDefaults.argumentDomain)
        }

        // Verify the outer search list really contains the key on a raw suite handle...
        let rawSuite = try XCTUnwrap(UserDefaults(suiteName: suite))
        XCTAssertEqual(rawSuite.object(forKey: encodedLeakedKey) as? Data, leakedPayload)

        // ...while AppleStorageHost stays strictly isolated to persistentDomain(forName: suiteName).
        XCTAssertNil(try host.get(namespace: ns, key: leakedKey))
        XCTAssertFalse(try host.delete(namespace: ns, key: leakedKey))
        XCTAssertTrue(try host.scanPrefix(namespace: ns, prefix: [], limit: 16).isEmpty)
        XCTAssertEqual(try host.clear(namespace: ns), 0)

        // Writing a real key to this suite works and clear only counts suite-owned entries.
        let ownKey = Array("suite_owned".utf8)
        try host.put(namespace: ns, key: ownKey, value: Array("ok".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: ownKey), Array("ok".utf8))
        XCTAssertEqual(try host.scanPrefix(namespace: ns, prefix: [], limit: 16).map(\.key), [ownKey])
        XCTAssertEqual(try host.clear(namespace: ns), 1)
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

    func testFileStorageHostSupportsLongAndMaxLengthKeys() throws {
        let dir = makeTempDir()
        let host = AppleFileStorageHost(rootDirectory: dir)
        let ns = "long_keys_ns"

        // 256-byte key (previously failed with ENAMETOOLONG under hex filenames > 255 bytes).
        var key256 = Array("long_prefix:".utf8)
        key256.append(contentsOf: [UInt8](repeating: 0xAB, count: 256 - key256.count))
        let val256 = Array("value-256".utf8)

        // Exact maxKeyLength (65,536-byte) key with embedded 0x00 and 0xFF bytes.
        var keyMax = Array("long_prefix:".utf8)
        keyMax.append(contentsOf: (0..<(StorageLimits.maxKeyLength - keyMax.count)).map { UInt8($0 & 0xFF) })
        XCTAssertEqual(keyMax.count, StorageLimits.maxKeyLength)
        let valMax: [UInt8] = [0x00, 0x42, 0xFF, 0x13, 0x37]

        try host.put(namespace: ns, key: key256, value: val256)
        try host.put(namespace: ns, key: keyMax, value: valMax)

        XCTAssertEqual(try host.get(namespace: ns, key: key256), val256)
        XCTAssertEqual(try host.get(namespace: ns, key: keyMax), valMax)

        // Prefix scan returns both in lexicographical order.
        let scanned = try host.scanPrefix(namespace: ns, prefix: Array("long_prefix:".utf8), limit: 16)
        XCTAssertEqual(scanned.count, 2)
        XCTAssertEqual(scanned[0], StorageEntry(key: keyMax, value: valMax)) // 0x00 < 0xAB
        XCTAssertEqual(scanned[1], StorageEntry(key: key256, value: val256))

        // Reopen verifies durability of full raw keys.
        let reopened = AppleFileStorageHost(rootDirectory: dir)
        XCTAssertEqual(try reopened.get(namespace: ns, key: key256), val256)
        XCTAssertEqual(try reopened.get(namespace: ns, key: keyMax), valMax)

        // Delete removes exact long keys cleanly.
        XCTAssertTrue(try reopened.delete(namespace: ns, key: keyMax))
        XCTAssertNil(try reopened.get(namespace: ns, key: keyMax))
        XCTAssertFalse(try reopened.delete(namespace: ns, key: keyMax))
        XCTAssertEqual(try reopened.get(namespace: ns, key: key256), val256)
        XCTAssertTrue(try reopened.delete(namespace: ns, key: key256))
        XCTAssertTrue(try reopened.scanPrefix(namespace: ns, prefix: [], limit: 16).isEmpty)
    }

    func testFileStorageHostCommitBatchRollsBackAtomicallyOnMidBatchFailure() throws {
        let dir = makeTempDir()
        let host = AppleFileStorageHost(rootDirectory: dir)
        let ns = "atomic_ns"

        let existingKey = Array("existing".utf8)
        let deletedKey = Array("to_delete".utf8)
        let insertedKey = Array("new_insert".utf8)
        let failingKey = Array("boom_key".utf8)

        try host.put(namespace: ns, key: existingKey, value: Array("original-v1".utf8))
        try host.put(namespace: ns, key: deletedKey, value: Array("keep-me".utf8))

        // Force failure at op index 3 AFTER ops 0 (overwrite), 1 (delete), and 2 (new insert) hit disk.
        var executedOps: [Int] = []
        host.onBeforeBatchMutation = { opIndex, _ in
            executedOps.append(opIndex)
            if opIndex == 3 {
                throw NSError(domain: NSPOSIXErrorDomain, code: Int(EIO))
            }
        }

        XCTAssertThrowsError(try host.commitBatch(namespace: ns, ops: [
            .put(key: existingKey, value: Array("mutated-v2".utf8)),
            .delete(key: deletedKey),
            .put(key: insertedKey, value: Array("should-be-rolled-back".utf8)),
            .put(key: failingKey, value: Array("never-committed".utf8)),
        ])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.ioError.rawValue))
        }
        host.onBeforeBatchMutation = nil

        // Confirm ops 0..3 actually ran before rollback triggered.
        XCTAssertEqual(executedOps, [0, 1, 2, 3])

        // Reopen from disk to prove zero partial mutations survived.
        let reopened = AppleFileStorageHost(rootDirectory: dir)
        XCTAssertEqual(try reopened.get(namespace: ns, key: existingKey), Array("original-v1".utf8))
        XCTAssertEqual(try reopened.get(namespace: ns, key: deletedKey), Array("keep-me".utf8))
        XCTAssertNil(try reopened.get(namespace: ns, key: insertedKey))
        XCTAssertNil(try reopened.get(namespace: ns, key: failingKey))
        XCTAssertEqual(try reopened.listKeys(namespace: ns).count, 2)
    }
}

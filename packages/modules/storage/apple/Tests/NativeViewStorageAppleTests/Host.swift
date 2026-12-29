import CryptoKit
import Darwin
import Foundation
import NativeViewHost
@testable import NativeViewStorageApple
import NativeViewStorageDirect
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

        XCTAssertEqual(nvModStorageSwiftAbiServiceId(), StorageDirectConstants.serviceId)
        XCTAssertGreaterThanOrEqual(StorageDirectConstants.serviceId, 0x1000_0000)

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
        XCTAssertNil(try host.get(namespace: ns, key: "missing"))
        XCTAssertFalse(try host.delete(namespace: ns, key: "missing"))

        try host.put(namespace: ns, key: "theme_pref", value: "dark-ocean")
        try host.put(namespace: ns, key: "draft_note", value: "café 🚀")
        try host.put(namespace: ns, key: "counter_bytes", value: [0x01, 0x00, 0x00, 0x00])
        try host.put(namespace: ns, key: "empty_val", value: [])

        XCTAssertEqual(try host.get(namespace: ns, key: "theme_pref"), Array("dark-ocean".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: "draft_note"), Array("café 🚀".utf8))
        XCTAssertEqual(try host.get(namespace: ns, key: "counter_bytes"), [0x01, 0x00, 0x00, 0x00])
        XCTAssertEqual(try host.get(namespace: ns, key: "empty_val"), [])

        // Prefix scan returns entries in lexicographical byte order.
        let prefixed = try host.scanPrefix(namespace: ns, prefix: "d", limit: 16)
        XCTAssertEqual(prefixed.map(\.key), [Array("draft_note".utf8)])

        // Namespace isolation.
        try host.put(namespace: "other_ns", key: "theme_pref", value: "light-sand")
        XCTAssertEqual(try host.get(namespace: ns, key: "theme_pref"), Array("dark-ocean".utf8))

        // Reload via fresh host instance sharing the same isolated suite verifies real persistence.
        let reloaded = try AppleStorageHost(suiteName: suite)
        XCTAssertEqual(try reloaded.get(namespace: ns, key: "draft_note"), Array("café 🚀".utf8))
        XCTAssertEqual(try reloaded.listKeys(namespace: ns).count, 4)

        // Atomic batch commit.
        try reloaded.commitBatch(namespace: ns, ops: [
            .put(key: Array("theme_pref".utf8), value: Array("high-contrast".utf8)),
            .delete(key: Array("empty_val".utf8)),
        ])
        XCTAssertEqual(try reloaded.get(namespace: ns, key: "theme_pref"), Array("high-contrast".utf8))
        XCTAssertNil(try reloaded.get(namespace: ns, key: "empty_val"))

        // Clear affects only the target namespace.
        XCTAssertEqual(try reloaded.clear(namespace: ns), 3)
        XCTAssertTrue(try reloaded.listKeys(namespace: ns).isEmpty)
        XCTAssertEqual(try reloaded.get(namespace: "other_ns", key: "theme_pref"), Array("light-sand".utf8))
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
        try host.put(namespace: ns, key: ownKey, value: "ok")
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
        let scanned = try host.scanPrefix(namespace: ns, prefix: "long_prefix:", limit: 16)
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

        try host.put(namespace: ns, key: existingKey, value: "original-v1")
        try host.put(namespace: ns, key: deletedKey, value: "keep-me")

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

    func testFileStorageHostHashCollisionChainProbeDeleteShiftAndBatchRollback() throws {
        func makeRecordData(key: [UInt8], value: [UInt8]) -> Data {
            var bytes: [UInt8] = [0x4E, 0x56, 0x4B, 0x56, 0x01] // "NVKV" v1
            let kl = UInt32(key.count)
            let vl = UInt32(value.count)
            bytes.append(contentsOf: [
                UInt8(kl & 0xFF), UInt8((kl >> 8) & 0xFF), UInt8((kl >> 16) & 0xFF), UInt8((kl >> 24) & 0xFF),
                UInt8(vl & 0xFF), UInt8((vl >> 8) & 0xFF), UInt8((vl >> 16) & 0xFF), UInt8((vl >> 24) & 0xFF),
            ])
            bytes.append(contentsOf: key)
            bytes.append(contentsOf: value)
            return Data(bytes)
        }

        let dir = makeTempDir()
        let host = AppleFileStorageHost(rootDirectory: dir)
        let ns = "collision_ns"
        let nsDir = dir.appendingPathComponent(ns, isDirectory: true)
        try FileManager.default.createDirectory(at: nsDir, withIntermediateDirectories: true)

        let keyA = Array("colliding_slot0".utf8)
        let valA = Array("val_slot0".utf8)
        let keyB = Array("colliding_slot1_probe".utf8)
        let valB = Array("val_slot1".utf8)
        let keyC = Array("colliding_slot2_tail".utf8)
        let valC = Array("val_slot2".utf8)

        let hashB = StorageKeyCodec.encodeHex(Array(SHA256.hash(data: keyB)))
        let slot0URL = nsDir.appendingPathComponent("\(hashB).rec")
        let slot1URL = nsDir.appendingPathComponent("\(hashB)_1.rec")
        let slot2URL = nsDir.appendingPathComponent("\(hashB)_2.rec")

        // 1. Seed slot 0 at <sha256(keyB)>.rec with keyA, then put(keyB) -> probes into _1.rec.
        try makeRecordData(key: keyA, value: valA).write(to: slot0URL, options: .atomic)
        try host.put(namespace: ns, key: keyB, value: valB)

        XCTAssertTrue(FileManager.default.fileExists(atPath: slot1URL.path), "expected keyB to probe into _1.rec")
        XCTAssertEqual(try host.get(namespace: ns, key: keyB), valB)

        // Seed slot 2 at <sha256(keyB)>_2.rec with keyC so the collision chain has 3 dense slots.
        try makeRecordData(key: keyC, value: valC).write(to: slot2URL, options: .atomic)

        // 2. Collision batch rollback: overwrite + delete keyB in the collision chain, then fail on op 2.
        let failingKey = Array("trigger_rollback".utf8)
        host.onBeforeBatchMutation = { opIndex, _ in
            if opIndex == 2 {
                throw NSError(domain: NSPOSIXErrorDomain, code: Int(EIO))
            }
        }
        XCTAssertThrowsError(try host.commitBatch(namespace: ns, ops: [
            .put(key: keyB, value: Array("mutated_b".utf8)),
            .delete(key: keyB),
            .put(key: failingKey, value: Array("never".utf8)),
        ])) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.ioError.rawValue))
        }
        host.onBeforeBatchMutation = nil

        // Rollback must restore all 3 slots intact with original keyB value.
        XCTAssertEqual(try host.get(namespace: ns, key: keyB), valB)
        XCTAssertTrue(FileManager.default.fileExists(atPath: slot0URL.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: slot1URL.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: slot2URL.path))

        // 3. Tail-shift delete on keyB (slot 1) shifts slot 2 (keyC) into _1.rec and removes _2.rec.
        XCTAssertTrue(try host.delete(namespace: ns, key: keyB))
        XCTAssertNil(try host.get(namespace: ns, key: keyB))
        XCTAssertTrue(FileManager.default.fileExists(atPath: slot0URL.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: slot1URL.path))
        XCTAssertFalse(FileManager.default.fileExists(atPath: slot2URL.path))

        let remaining = try host.scanPrefix(namespace: ns, prefix: "colliding_", limit: 16)
        XCTAssertEqual(remaining, [
            StorageEntry(key: keyA, value: valA),
            StorageEntry(key: keyC, value: valC),
        ])

        // 4. Corrupt header lengths (0xFFFF_FFFF) throw ModStatus.codec without trapping.
        let corruptKey = Array("corrupt_len_key".utf8)
        let corruptHash = StorageKeyCodec.encodeHex(Array(SHA256.hash(data: corruptKey)))
        let corruptURL = nsDir.appendingPathComponent("\(corruptHash).rec")
        let corruptBytes: [UInt8] = [0x4E, 0x56, 0x4B, 0x56, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]
        try Data(corruptBytes).write(to: corruptURL, options: .atomic)
        XCTAssertThrowsError(try host.get(namespace: ns, key: corruptKey)) { err in
            XCTAssertEqual(err as? DirectError, .status(ModStatus.codec.rawValue))
        }
    }

    func testFileHostExcludeFromBackupFlagMarksRootNamespaceAndRecordFilesAndReadsInfoPlist() throws {
        // Non-existent path must return false gracefully without crashing or throwing.
        let missing = makeTempDir().appendingPathComponent("does_not_exist.rec")
        XCTAssertFalse(AppleFileStorageHost.applyBackupExclusion(to: missing))

        // Explicit `excludeFromBackup: true` marks root dir, namespace dir, and newly created `.rec` files.
        let excludedDir = makeTempDir()
        let excludedHost = AppleFileStorageHost(rootDirectory: excludedDir, excludeFromBackup: true)
        try excludedHost.put(namespace: "offline_cache", key: "k1", value: "v1")
        let rootValues = try excludedDir.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertEqual(rootValues.isExcludedFromBackup, true)
        let nsDir = excludedDir.appendingPathComponent("offline_cache", isDirectory: true)
        XCTAssertEqual(try nsDir.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
        let recFiles = try FileManager.default.contentsOfDirectory(at: nsDir, includingPropertiesForKeys: [.isExcludedFromBackupKey])
            .filter { $0.pathExtension == "rec" }
        XCTAssertEqual(recFiles.count, 1)
        XCTAssertEqual(try recFiles[0].resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)

        // Batch commits also mark root dir, namespace dir, and newly written record files.
        let batchDir = makeTempDir()
        let batchHost = AppleFileStorageHost(rootDirectory: batchDir, excludeFromBackup: true)
        try batchHost.commitBatch(namespace: "batch_cache", ops: [
            .put(key: Array("k2".utf8), value: Array("v2".utf8)),
        ])
        XCTAssertEqual(try batchDir.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)
        let batchNsDir = batchDir.appendingPathComponent("batch_cache", isDirectory: true)
        let batchRecs = try FileManager.default.contentsOfDirectory(at: batchNsDir, includingPropertiesForKeys: [.isExcludedFromBackupKey])
            .filter { $0.pathExtension == "rec" }
        XCTAssertEqual(batchRecs.count, 1)
        XCTAssertEqual(try batchRecs[0].resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)

        // Declarative `Info.plist` key `NvStorageExcludeFromBackup` resolution.
        XCTAssertFalse(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: nil))
        XCTAssertFalse(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [:]))
        XCTAssertFalse(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: false]))
        XCTAssertTrue(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: true]))
        XCTAssertTrue(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: NSNumber(value: true)]))
        XCTAssertTrue(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: "YES"]))
        XCTAssertTrue(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: "1"]))
        XCTAssertFalse(AppleFileStorageHost.resolveDefaultExcludeFromBackup(infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: "false"]))

        let plistDir = makeTempDir()
        let plistHost = AppleFileStorageHost(
            rootDirectory: plistDir,
            infoDictionary: [AppleFileStorageHost.infoPlistExcludeFromBackupKey: true]
        )
        XCTAssertTrue(plistHost.excludeFromBackup)
        try plistHost.put(namespace: "plist_ns", key: "k4", value: "v4")
        XCTAssertEqual(try plistDir.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)

        // Default `excludeFromBackup: false` leaves root, namespace, and record files unset.
        let defaultDir = makeTempDir()
        let defaultHost = AppleFileStorageHost(rootDirectory: defaultDir)
        XCTAssertFalse(defaultHost.excludeFromBackup)
        try defaultHost.put(namespace: "default_ns", key: "k3", value: "v3")
        let defaultValues = try defaultDir.resourceValues(forKeys: [.isExcludedFromBackupKey])
        XCTAssertNotEqual(defaultValues.isExcludedFromBackup, true)
        let defaultRecs = try FileManager.default.contentsOfDirectory(
            at: defaultDir.appendingPathComponent("default_ns", isDirectory: true),
            includingPropertiesForKeys: [.isExcludedFromBackupKey]
        ).filter { $0.pathExtension == "rec" }
        XCTAssertEqual(defaultRecs.count, 1)
        XCTAssertNotEqual(try defaultRecs[0].resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true)

        // Tail-shift delete and commitBatch rollback must preserve backup exclusion on rewritten `.rec` files.
        func makeRec(key: [UInt8], value: [UInt8]) -> Data {
            var b: [UInt8] = [0x4E, 0x56, 0x4B, 0x56, 0x01]
            let kl = UInt32(key.count), vl = UInt32(value.count)
            b.append(contentsOf: [UInt8(kl & 0xFF), UInt8((kl >> 8) & 0xFF), UInt8((kl >> 16) & 0xFF), UInt8((kl >> 24) & 0xFF)])
            b.append(contentsOf: [UInt8(vl & 0xFF), UInt8((vl >> 8) & 0xFF), UInt8((vl >> 16) & 0xFF), UInt8((vl >> 24) & 0xFF)])
            b.append(contentsOf: key); b.append(contentsOf: value)
            return Data(b)
        }
        let colDir = makeTempDir()
        let colHost = AppleFileStorageHost(rootDirectory: colDir, excludeFromBackup: true)
        let colNs = colDir.appendingPathComponent("col_ns", isDirectory: true)
        try FileManager.default.createDirectory(at: colNs, withIntermediateDirectories: true)
        let kA = Array("shift_a".utf8), kB = Array("shift_b".utf8), kC = Array("shift_c".utf8)
        let hB = StorageKeyCodec.encodeHex(Array(SHA256.hash(data: kB)))
        let s0 = colNs.appendingPathComponent("\(hB).rec")
        let s1 = colNs.appendingPathComponent("\(hB)_1.rec")
        let s2 = colNs.appendingPathComponent("\(hB)_2.rec")
        try makeRec(key: kA, value: [1]).write(to: s0, options: .atomic)
        try colHost.put(namespace: "col_ns", key: kB, value: [2])
        try makeRec(key: kC, value: [3]).write(to: s2, options: .atomic)
        colHost.onBeforeBatchMutation = { idx, _ in if idx == 1 { throw NSError(domain: NSPOSIXErrorDomain, code: Int(EIO)) } }
        XCTAssertThrowsError(try colHost.commitBatch(namespace: "col_ns", ops: [.put(key: kB, value: [9]), .put(key: Array("boom".utf8), value: [0])]))
        colHost.onBeforeBatchMutation = nil
        XCTAssertEqual(try s1.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true, "rollback must re-apply backup exclusion")
        XCTAssertTrue(try colHost.delete(namespace: "col_ns", key: kB))
        XCTAssertEqual(try s1.resourceValues(forKeys: [.isExcludedFromBackupKey]).isExcludedFromBackup, true, "tail-shift delete must re-apply backup exclusion")
    }
}

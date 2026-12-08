import Foundation
import NativeViewHost
import NativeViewStorageApple
import ShowcaseKit
import XCTest

@MainActor
final class StorageShowcaseControllerTests: XCTestCase {
    private func registerCleanup(_ pool: StorageDriverPool) {
        addTeardownBlock {
            pool.teardownIsolatedStorage()
        }
    }

    private func makeController(mode: DriverMode) throws -> (StorageShowcaseController, StorageDriverPool) {
        let loc = StorageDriverPool.makeEphemeralTestLocation()
        let pool = try StorageDriverPool(suiteName: loc.suiteName, storageDirectory: loc.directory)
        registerCleanup(pool)
        let controller = StorageShowcaseController(pool: pool, initialMode: mode)
        return (controller, pool)
    }

    func testRoundTripSetGetOverwriteDeleteAndClearAcrossBothRealBackends() throws {
        for mode in DriverMode.allCases {
            let (controller, _) = try makeController(mode: mode)
            XCTAssertEqual(controller.keyCount, 0, "mode=\(mode)")

            // Missing key read.
            controller.keyText = "missing_key"
            XCTAssertNil(controller.getValue(), "mode=\(mode)")
            XCTAssertEqual(controller.formattedLastRead, "<not found>", "mode=\(mode)")

            // Put + Get UTF-8.
            controller.keyText = "session_key"
            controller.valueText = "value-v1"
            controller.putUtf8()
            XCTAssertNil(controller.lastError, "mode=\(mode)")
            XCTAssertEqual(controller.keyCount, 1, "mode=\(mode)")
            XCTAssertEqual(controller.getValue(), Array("value-v1".utf8), "mode=\(mode)")

            // Overwrite keeps key count at 1.
            controller.valueText = "value-v2-updated"
            controller.putUtf8()
            XCTAssertEqual(controller.keyCount, 1, "mode=\(mode)")
            XCTAssertEqual(controller.getValue(), Array("value-v2-updated".utf8), "mode=\(mode)")

            // Delete existing returns true, second delete returns false.
            XCTAssertTrue(controller.deleteKey(), "mode=\(mode)")
            XCTAssertEqual(controller.keyCount, 0, "mode=\(mode)")
            XCTAssertNil(controller.getValue(), "mode=\(mode)")
            XCTAssertFalse(controller.deleteKey(), "mode=\(mode)")

            // Batch seed + clear namespace.
            controller.batchSeed()
            XCTAssertEqual(controller.keyCount, 3, "mode=\(mode)")
            XCTAssertEqual(controller.counterValue, 1, "mode=\(mode)")
            XCTAssertEqual(controller.clearNamespace(), 3, "mode=\(mode)")
            XCTAssertEqual(controller.keyCount, 0, "mode=\(mode)")
        }
    }

    func testPresetsPrefixEnumerationAndNamespaceIsolation() throws {
        for mode in DriverMode.allCases {
            let (controller, _) = try makeController(mode: mode)

            controller.saveThemePref()
            XCTAssertEqual(controller.themePref, "dark-ocean", "mode=\(mode)")
            controller.saveThemePref()
            XCTAssertEqual(controller.themePref, "light-sand", "mode=\(mode)")

            controller.saveDraftNote()
            XCTAssertEqual(controller.draftNote, "WAL checkpoint #1", "mode=\(mode)")
            controller.saveDraftNote()
            XCTAssertEqual(controller.draftNote, "Offline draft #2 — café 🚀", "mode=\(mode)")

            controller.incrementCounter()
            controller.incrementCounter()
            XCTAssertEqual(controller.counterValue, 2, "mode=\(mode)")
            XCTAssertEqual(controller.counterRaw, [0x02, 0x00, 0x00, 0x00], "mode=\(mode)")

            // Prefix enumeration returns sorted matching keys only.
            controller.prefixFilter = "draft_"
            controller.reload(label: "Prefix Filter")
            XCTAssertEqual(controller.entries.map(\.keyText), ["draft_note"], "mode=\(mode)")

            controller.prefixFilter = ""
            controller.reload(label: "All Keys")
            XCTAssertEqual(
                controller.entries.map(\.keyText),
                ["counter_bytes", "draft_note", "theme_pref"],
                "mode=\(mode)"
            )

            // Namespace isolation: switching namespace hides prior keys and clear is scoped.
            controller.switchNamespace(ShowcasePresets.secondaryNamespace)
            XCTAssertEqual(controller.keyCount, 0, "mode=\(mode)")
            controller.keyText = "other_key"
            controller.valueText = "isolated-val"
            controller.putUtf8()
            XCTAssertEqual(controller.keyCount, 1, "mode=\(mode)")

            controller.switchNamespace(ShowcasePresets.defaultNamespace)
            XCTAssertEqual(controller.keyCount, 3, "mode=\(mode)")
            XCTAssertEqual(controller.clearNamespace(), 3, "mode=\(mode)")

            controller.switchNamespace(ShowcasePresets.secondaryNamespace)
            XCTAssertEqual(controller.keyCount, 1, "mode=\(mode)")
            controller.keyText = "other_key"
            XCTAssertEqual(controller.getValue(), Array("isolated-val".utf8), "mode=\(mode)")
        }
    }

    func testUnicodeEmptyBinaryAndOversizeEdgeCases() throws {
        for mode in DriverMode.allCases {
            let (controller, _) = try makeController(mode: mode)

            // Unicode key + value (emoji, CJK, combining accents).
            controller.keyText = "clé_日本語_🔑"
            controller.valueText = "héllo 世界 🚀"
            controller.putUtf8()
            XCTAssertNil(controller.lastError, "mode=\(mode)")
            XCTAssertEqual(controller.getValue(), Array("héllo 世界 🚀".utf8), "mode=\(mode)")

            // Empty value round-trip (distinct from absent nil).
            controller.keyText = "empty_payload"
            controller.valueText = ""
            controller.putUtf8()
            XCTAssertNil(controller.lastError, "mode=\(mode)")
            XCTAssertEqual(controller.getValue(), [], "mode=\(mode)")
            XCTAssertEqual(controller.formattedLastRead, "(empty, 0 B)", "mode=\(mode)")

            // Binary payload with embedded 0x00 and high bytes.
            controller.keyText = "binary_blob"
            controller.putBinarySample()
            XCTAssertNil(controller.lastError, "mode=\(mode)")
            XCTAssertEqual(controller.getValue(), ShowcasePresets.binarySample, "mode=\(mode)")
            XCTAssertTrue(controller.formattedLastRead.hasPrefix("hex: 00 01 7F 80 FE FF 2A"), "mode=\(mode)")

            // Oversize value (>16 MiB) fails with invalidArg and does not store anything.
            let oversizedValue = [UInt8](repeating: 0x5A, count: StorageLimits.maxValueLength + 1)
            controller.putRaw(key: Array("too_big".utf8), value: oversizedValue, label: "Oversize Value")
            XCTAssertEqual(controller.lastErrorStatus, ModStatus.invalidArg.rawValue, "mode=\(mode)")
            XCTAssertNil(controller.getRaw(key: Array("too_big".utf8)), "mode=\(mode)")
        }
    }

    func testPersistenceAcrossFreshControllerAndHostReloads() throws {
        for mode in DriverMode.allCases {
            let loc = StorageDriverPool.makeEphemeralTestLocation()
            let pool1 = try StorageDriverPool(suiteName: loc.suiteName, storageDirectory: loc.directory)
            registerCleanup(pool1)

            let controller1 = StorageShowcaseController(pool: pool1, initialMode: mode)
            controller1.batchSeed()
            controller1.saveDraftNote()
            controller1.incrementCounter()
            XCTAssertEqual(controller1.counterValue, 2, "mode=\(mode)")

            // 1. Reopen host in-place.
            controller1.reopenStore()
            XCTAssertEqual(controller1.keyCount, 3, "mode=\(mode)")
            XCTAssertEqual(controller1.counterValue, 2, "mode=\(mode)")
            XCTAssertEqual(controller1.draftNote, "Offline draft #2 — café 🚀", "mode=\(mode)")

            // 2. Construct an entirely fresh pool + controller bound to the same suite/directory.
            let pool2 = try StorageDriverPool(suiteName: loc.suiteName, storageDirectory: loc.directory)
            let controller2 = StorageShowcaseController(pool: pool2, initialMode: mode)
            XCTAssertEqual(controller2.keyCount, 3, "mode=\(mode)")
            XCTAssertEqual(controller2.themePref, "dark-ocean", "mode=\(mode)")
            XCTAssertEqual(controller2.draftNote, "Offline draft #2 — café 🚀", "mode=\(mode)")
            XCTAssertEqual(controller2.counterValue, 2, "mode=\(mode)")
        }
    }

    func testValidationProbesAndErrorHandling() throws {
        for mode in DriverMode.allCases {
            let (controller, _) = try makeController(mode: mode)

            controller.probeInvalidNamespace("", label: "empty namespace")
            XCTAssertEqual(controller.lastProbeStatus, .invalidArg, "mode=\(mode)")
            XCTAssertNil(controller.lastError, "passing probe must clear lastError (mode=\(mode))")
            XCTAssertNil(controller.lastErrorStatus, "mode=\(mode)")
            XCTAssertTrue(controller.statusMessage.contains("Validation probe passed"), "mode=\(mode)")

            controller.probeInvalidNamespace("bad..ns", label: "traversal namespace")
            XCTAssertEqual(controller.lastProbeStatus, .invalidArg, "mode=\(mode)")
            XCTAssertNil(controller.lastError, "mode=\(mode)")

            controller.probeInvalidNamespace("CON", label: "reserved namespace")
            XCTAssertEqual(controller.lastProbeStatus, .invalidArg, "mode=\(mode)")
            XCTAssertNil(controller.lastError, "mode=\(mode)")

            controller.probeEmptyKey()
            XCTAssertEqual(controller.lastProbeStatus, .invalidArg, "mode=\(mode)")
            XCTAssertNil(controller.lastError, "mode=\(mode)")

            controller.probeOversizedKey()
            XCTAssertEqual(controller.lastProbeStatus, .invalidArg, "mode=\(mode)")
            XCTAssertNil(controller.lastError, "mode=\(mode)")

            // Event log is bounded and clearable.
            for idx in 0..<(StorageShowcaseController.maxLogEntries + 10) {
                _ = controller.getRaw(key: Array("missing_\(idx)".utf8))
            }
            XCTAssertEqual(controller.logs.count, StorageShowcaseController.maxLogEntries, "mode=\(mode)")
            controller.clearLogs()
            XCTAssertTrue(controller.logs.isEmpty, "mode=\(mode)")
        }
    }

    func testPresetsDirectGetBeyondScanLimitNamespaceInputStagingAndCounterFormatting() throws {
        let (controller, _) = try makeController(mode: .fileDirectory)

        // Seed 260 keys that sort lexicographically BEFORE "theme_pref" / "draft_note" / "counter_bytes".
        var batchOps: [StorageWriteOp] = (0..<260).map { idx in
            let name = String(format: "000_pad_%03d", idx)
            return .put(key: Array(name.utf8), value: Array("pad".utf8))
        }
        let highCounter: UInt32 = 0x01020304 // no 0x00 bytes
        batchOps.append(.put(key: Array(ShowcasePresets.keyThemePref.utf8), value: Array("high-contrast".utf8)))
        batchOps.append(.put(key: Array(ShowcasePresets.keyDraftNote.utf8), value: Array("deep-note".utf8)))
        batchOps.append(.put(key: Array(ShowcasePresets.keyCounterBytes.utf8), value: ShowcasePresets.encodeCounterBytes(highCounter)))
        try controller.pool.store(for: .fileDirectory).commitBatch(namespace: controller.namespace, ops: batchOps)

        controller.reload(label: "Reload >256 keys")
        XCTAssertEqual(controller.entries.count, StorageShowcaseController.defaultScanLimit)
        XCTAssertEqual(controller.themePref, "high-contrast")
        XCTAssertEqual(controller.draftNote, "deep-note")
        XCTAssertEqual(controller.counterValue, highCounter)

        // Counter formatting uses key name (not heuristic bytes.contains(0)).
        XCTAssertEqual(
            ShowcasePresets.formatDisplayValue(ShowcasePresets.encodeCounterBytes(highCounter), key: ShowcasePresets.keyCounterBytes),
            "\(highCounter) [04 03 02 01]"
        )
        XCTAssertEqual(
            ShowcasePresets.formatDisplayValue([0x00, 0x01, 0x02, 0x03], key: "raw_blob"),
            "hex: 00 01 02 03"
        )
        XCTAssertEqual(controller.getRaw(key: Array(ShowcasePresets.keyCounterBytes.utf8)), ShowcasePresets.encodeCounterBytes(highCounter))
        XCTAssertEqual(controller.formattedLastRead, "\(highCounter) [04 03 02 01]")

        // Typing into namespaceInput does not change active namespace or entries until applyNamespaceInput().
        controller.namespaceInput = ShowcasePresets.secondaryNamespace
        XCTAssertEqual(controller.namespace, ShowcasePresets.defaultNamespace)
        XCTAssertEqual(controller.entries.count, StorageShowcaseController.defaultScanLimit)
        controller.applyNamespaceInput()
        XCTAssertEqual(controller.namespace, ShowcasePresets.secondaryNamespace)
        XCTAssertEqual(controller.entries.count, 0)

        // Applying an invalid namespace records error and preserves active namespace + entries.
        controller.namespaceInput = "bad..ns"
        controller.applyNamespaceInput()
        XCTAssertEqual(controller.namespace, ShowcasePresets.secondaryNamespace)
        XCTAssertEqual(controller.lastErrorStatus, ModStatus.invalidArg.rawValue)
    }
}

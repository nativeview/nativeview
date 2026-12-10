import CNvAbi
import Foundation
import NativeViewHost
import NativeViewLinkingTables
import NativeViewWidgetsHostApple
import NativeViewWidgetsProviderApple
import NativeViewWidgetsSharedApple
import XCTest
#if canImport(SwiftUI)
import SwiftUI
#endif

// MARK: - Per-Region Live Activity Mock C Backend

private final class LiveActivityMockBackend: @unchecked Sendable {
    static let shared = LiveActivityMockBackend()

    private let lock = NSLock()
    var unsupportedFamilies: Set<UInt8> = []
    var recordedFamilies: [UInt8] = []
    var recordedConfigs: [[UInt8]] = []
    var recordedStateBytes: [[UInt8]] = []
    var activeBatches = 0
    var maxActiveBatches = 0

    // Per-batch backing storage so each region renders its own text label & node_key.
    private final class FixtureBox {
        let family: UInt8
        let rows: UnsafeMutablePointer<NvNodeRow>
        let rects: UnsafeMutablePointer<NvLayoutRect>
        let textBuf: UnsafeMutablePointer<UInt8>
        let textWords: UnsafeMutablePointer<UInt32>
        let textOwners: UnsafeMutablePointer<UInt32>
        let styleWords: UnsafeMutablePointer<UInt32>
        let styleOwners: UnsafeMutablePointer<UInt32>
        let dir: UnsafeMutablePointer<UInt32>
        let pages: UnsafeMutablePointer<UInt32>
        let tables: UnsafeMutablePointer<NvTableView>
        let facts: SceneFactsTable<NvSceneFact>
        let view: UnsafeMutablePointer<NvSceneView>

        init(family: UInt8, label: String, nodeKey: UInt64) {
            self.family = family

            rows = UnsafeMutablePointer<NvNodeRow>.allocate(capacity: 2)
            rows.initialize(repeating: NvNodeRow(), count: 2)
            rows[1].flags = nodeRowFlagLive
            rows[1].primary_slot = primarySlotNone
            rows[1].table_set.0 = (1 << 0) | (1 << 1)

            rects = UnsafeMutablePointer<NvLayoutRect>.allocate(capacity: 2)
            rects.initialize(repeating: NvLayoutRect(), count: 2)

            let utf8 = Array(label.utf8)
            textBuf = UnsafeMutablePointer<UInt8>.allocate(capacity: max(1, utf8.count))
            for i in 0..<utf8.count { textBuf[i] = utf8[i] }

            textWords = UnsafeMutablePointer<UInt32>.allocate(capacity: NvTables.Text.words)
            textWords.initialize(repeating: 0, count: NvTables.Text.words)
            textWords[0] = 0
            textWords[1] = UInt32(utf8.count)
            textOwners = UnsafeMutablePointer<UInt32>.allocate(capacity: 1)
            textOwners[0] = NodeId.root.raw

            var styleArr = NvWidgetsTables.WidgetStyle.defaults
            TestWidgetSceneBuilder.setField(&styleArr, NvWidgetsTables.WidgetStyle.styleFlags, raw: NvWidgetStyleFlags.accentable)
            TestWidgetSceneBuilder.setU64(&styleArr, NvWidgetsTables.WidgetStyle.nodeKey, value: nodeKey)
            styleWords = UnsafeMutablePointer<UInt32>.allocate(capacity: styleArr.count)
            for i in 0..<styleArr.count { styleWords[i] = styleArr[i] }
            styleOwners = UnsafeMutablePointer<UInt32>.allocate(capacity: 1)
            styleOwners[0] = NodeId.root.raw

            dir = UnsafeMutablePointer<UInt32>.allocate(capacity: 1)
            dir[0] = 0
            let pageLen = Int(nvRowIndexPageLen)
            pages = UnsafeMutablePointer<UInt32>.allocate(capacity: pageLen)
            pages.initialize(repeating: 0, count: pageLen)
            pages[1] = 1

            tables = UnsafeMutablePointer<NvTableView>.allocate(capacity: 2)
            tables[0] = NvTableView(
                key_lo: NvTables.Text.key.lo, key_hi: NvTables.Text.key.hi, slot: 0,
                words: UInt32(NvTables.Text.words), row_count: 1, dirty_count: 0, detached_count: 0,
                row_index_dir_len: 1, row_index_page_count: 1, _pad0: 0,
                rows: UnsafePointer(textWords), owners: UnsafePointer(textOwners),
                dirty_owners: nil, detached_owners: nil,
                row_index_dir: UnsafePointer(dir), row_index_pages: UnsafePointer(pages)
            )
            tables[1] = NvTableView(
                key_lo: NvWidgetsTables.WidgetStyle.key.lo, key_hi: NvWidgetsTables.WidgetStyle.key.hi, slot: 1,
                words: UInt32(NvWidgetsTables.WidgetStyle.words), row_count: 1, dirty_count: 0, detached_count: 0,
                row_index_dir_len: 1, row_index_page_count: 1, _pad0: 0,
                rows: UnsafePointer(styleWords), owners: UnsafePointer(styleOwners),
                dirty_owners: nil, detached_owners: nil,
                row_index_dir: UnsafePointer(dir), row_index_pages: UnsafePointer(pages)
            )

            facts = SceneFactsTable<NvSceneFact>(nodeCapacity: 2) {
                NvSceneFact(fact_id: $0, stride: $1, count: $2, data: $3)
            }

            view = UnsafeMutablePointer<NvSceneView>.allocate(capacity: 1)
            var v = NvSceneView()
            v.schema_hash = NV_RUNTIME_SCHEMA_HASH
            v.frame_id = UInt64(family) + 1
            v.node_capacity = 2
            v.text_slab_len = UInt32(utf8.count)
            v.table_count = 2
            v.scene_epoch = 1
            v.rows = UnsafePointer(rows)
            v.rects = UnsafePointer(rects)
            v.text_slab = UnsafePointer(textBuf)
            v.tables = UnsafePointer(tables)
            v.facts = UnsafePointer(facts.entries.baseAddress)
            v.fact_count = facts.count
            view.initialize(to: v)
        }

        deinit {
            view.deallocate()
            tables.deallocate()
            pages.deallocate()
            dir.deallocate()
            styleOwners.deallocate()
            styleWords.deallocate()
            textOwners.deallocate()
            textWords.deallocate()
            textBuf.deallocate()
            rects.deallocate()
            rows.deallocate()
        }
    }

    private var batchFixtures: [UInt: FixtureBox] = [:]

    func reset() {
        lock.lock()
        unsupportedFamilies.removeAll()
        recordedFamilies.removeAll()
        recordedConfigs.removeAll()
        recordedStateBytes.removeAll()
        activeBatches = 0
        maxActiveBatches = 0
        batchFixtures.removeAll()
        lock.unlock()
    }

    func withLock<R>(_ body: (LiveActivityMockBackend) -> R) -> R {
        lock.lock()
        defer { lock.unlock() }
        return body(self)
    }

    func beginBatch(family: UInt8, config: [UInt8]) -> (OpaquePointer?, Int32) {
        lock.lock()
        defer { lock.unlock() }
        recordedFamilies.append(family)
        recordedConfigs.append(config)
        if unsupportedFamilies.contains(family) {
            return (nil, NvWidgetRuntimeStatus.unsupported.rawValue)
        }
        activeBatches += 1
        maxActiveBatches = max(maxActiveBatches, activeBatches)
        let handle = UInt(family) + 0x2000
        return (OpaquePointer(bitPattern: handle), NvWidgetRuntimeStatus.ok.rawValue)
    }

    func renderBatch(handle: OpaquePointer?, stateBytes: [UInt8]) -> UnsafePointer<NvSceneView>? {
        guard let handle else { return nil }
        let raw = UInt(bitPattern: handle)
        let family = UInt8(raw - 0x2000)
        lock.lock()
        defer { lock.unlock() }
        recordedStateBytes.append(stateBytes)
        let stateTag = String(bytes: stateBytes, encoding: .utf8) ?? ""
        let fixture = FixtureBox(
            family: family,
            label: "region-\(family):\(stateTag)",
            nodeKey: 0x1000_0000_0000_0000 | UInt64(family)
        )
        batchFixtures[raw] = fixture
        return UnsafePointer(fixture.view)
    }

    func endBatch(handle: OpaquePointer?) {
        guard let handle else { return }
        let raw = UInt(bitPattern: handle)
        lock.lock()
        batchFixtures.removeValue(forKey: raw)
        activeBatches -= 1
        lock.unlock()
    }

    static func makeFunctions() -> NvWidgetCFunctions {
        NvWidgetCFunctions(
            configureContainer: { _ in NvWidgetRuntimeStatus.ok.rawValue },
            getTimeline: { _, _, _, _, _ in NvWidgetRuntimeStatus.unsupported.rawValue },
            dispatchAction: { _, _, _ in NvWidgetRuntimeStatus.unsupported.rawValue },
            completeHttpAction: { _, _, _ in NvWidgetRuntimeStatus.unsupported.rawValue },
            listConfigOptions: { _, _, _ in NvWidgetRuntimeStatus.unsupported.rawValue },
            freeBuffer: { _ in },
            batchBegin: { _, family, cfgPtr, cfgLen, outStatus in
                let cfg = (cfgLen > 0 && cfgPtr != nil)
                    ? Array(UnsafeBufferPointer(start: cfgPtr!, count: Int(cfgLen)))
                    : []
                let (ptr, status) = LiveActivityMockBackend.shared.beginBatch(family: family, config: cfg)
                outStatus?.pointee = status
                return ptr
            },
            batchRender: { batch, _, statePtr, stateLen, outStatus in
                let state = (stateLen > 0 && statePtr != nil)
                    ? Array(UnsafeBufferPointer(start: statePtr!, count: Int(stateLen)))
                    : []
                guard let view = LiveActivityMockBackend.shared.renderBatch(handle: batch, stateBytes: state) else {
                    outStatus?.pointee = NvWidgetRuntimeStatus.invalidArg.rawValue
                    return nil
                }
                outStatus?.pointee = NvWidgetRuntimeStatus.ok.rawValue
                return view
            },
            batchResourcePayload: { _, _, _, _ in NvWidgetRuntimeStatus.notFound.rawValue },
            batchEnd: { batch in
                LiveActivityMockBackend.shared.endBatch(handle: batch)
            }
        )
    }
}

final class NvLiveActivityAndIdentityTests: XCTestCase {
    override func setUp() {
        super.setUp()
        LiveActivityMockBackend.shared.reset()
    }

    func testWidgetFamilyDiscriminantsCoverAll8LiveActivityRegions() {
        XCTAssertEqual(NvWidgetFamily.liveActivityLockScreen.rawValue, 7)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandCompactLeading.rawValue, 8)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandCompactTrailing.rawValue, 9)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandMinimal.rawValue, 10)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandExpandedLeading.rawValue, 11)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandExpandedTrailing.rawValue, 12)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandExpandedCenter.rawValue, 13)
        XCTAssertEqual(NvWidgetFamily.liveActivityDynamicIslandExpandedBottom.rawValue, 14)
        XCTAssertEqual(NvWidgetFamily.allLiveActivityRegions.count, 8)
        XCTAssertEqual(NvWidgetFamily.allDynamicIslandRegions.count, 7)
        XCTAssertEqual(NvWidgetFamily.allCases.count, 15)

        let compactMinimal: Set<NvWidgetFamily> = [
            .liveActivityDynamicIslandCompactLeading,
            .liveActivityDynamicIslandCompactTrailing,
            .liveActivityDynamicIslandMinimal,
        ]
        for fam in NvWidgetFamily.allLiveActivityRegions {
            XCTAssertTrue(fam.isLiveActivity)
            XCTAssertEqual(fam.isDynamicIsland, fam != .liveActivityLockScreen)
            XCTAssertEqual(fam.hoistsLinkToWidgetURL, compactMinimal.contains(fam))
            XCTAssertGreaterThan(fam.defaultSizePt.width, 0)
            XCTAssertGreaterThan(fam.defaultSizePt.height, 0)
        }
        XCTAssertFalse(NvWidgetFamily.systemMedium.isLiveActivity)
        XCTAssertFalse(NvWidgetFamily.systemMedium.isDynamicIsland)
        XCTAssertFalse(NvWidgetFamily.accessoryInline.isLiveActivity)
    }

    func testTargetedLockScreenAndDynamicIslandBuildersAvoidDuplicateBatches() throws {
        let bridge = NvWidgetCBridge(functions: LiveActivityMockBackend.makeFunctions())
        let builder = NvWidgetTimelineBatchBuilder(bridge: bridge)
        let stateB64 = try NvLiveActivityPayload.encodeStateB64(Array("rev-9".utf8))

        // 1. Lock Screen helper renders ONLY `.liveActivityLockScreen` (1 FFI batch).
        let lockScreen = try builder.buildLockScreenScene(
            kind: "daytime",
            instanceId: "sun-01",
            effectiveEpochS: 1_700_000_123,
            stateB64: stateB64
        )
        XCTAssertEqual(lockScreen.family, .liveActivityLockScreen)
        if case let .text(label, _, _) = lockScreen.root {
            XCTAssertEqual(label, "region-7:rev-9")
        } else {
            XCTFail("expected lockScreen text, got \(lockScreen.root)")
        }
        let lockRecorded = LiveActivityMockBackend.shared.withLock {
            ($0.recordedFamilies, $0.activeBatches, $0.maxActiveBatches)
        }
        XCTAssertEqual(lockRecorded.0, [7])
        XCTAssertEqual(lockRecorded.1, 0)
        XCTAssertEqual(lockRecorded.2, 1)

        // 2. Dynamic Island helper renders ONLY the 7 Dynamic Island slots (`8...14`, 7 FFI batches).
        LiveActivityMockBackend.shared.reset()
        let island = try builder.buildDynamicIslandSnapshot(
            kind: "daytime",
            instanceId: "sun-01",
            rev: 9,
            effectiveEpochS: 1_700_000_123,
            stateB64: stateB64
        )
        XCTAssertEqual(island.kind, "daytime")
        XCTAssertEqual(island.instanceId, "sun-01")
        XCTAssertEqual(island.rev, 9)
        XCTAssertNil(island.scene(for: .liveActivityLockScreen))
        for fam in NvWidgetFamily.allDynamicIslandRegions {
            let scene = try XCTUnwrap(island.scene(for: fam))
            XCTAssertEqual(scene.family, fam)
            if case let .text(label, _, _) = scene.root {
                XCTAssertEqual(label, "region-\(fam.rawValue):rev-9")
            } else {
                XCTFail("expected text for \(fam), got \(scene.root)")
            }
        }
        let islandRecorded = LiveActivityMockBackend.shared.withLock {
            ($0.recordedFamilies, $0.activeBatches, $0.maxActiveBatches)
        }
        XCTAssertEqual(islandRecorded.0, [8, 9, 10, 11, 12, 13, 14])
        XCTAssertEqual(islandRecorded.1, 0)
        XCTAssertEqual(islandRecorded.2, 1)

        // Total across Lock Screen + Dynamic Island: 1 + 7 = 8 batches (zero duplicate renders).
        XCTAssertEqual(lockRecorded.0.count + islandRecorded.0.count, 8)
    }

    func testDynamicIslandCompactMinimalHoistWidgetURLAndPropagateToSnapshot() throws {
        let b = TestWidgetSceneBuilder()
        let linkNode = b.addChild(to: b.rootNode)
        let hrefSpan = b.internText("nv://celestial/detail")
        b.setRow(
            node: linkNode,
            key: NvLinkingTables.Link.key,
            words: NvLinkingTables.Link.words,
            defaults: NvLinkingTables.Link.defaults
        ) { row in
            TestWidgetSceneBuilder.setStr(&row, NvLinkingTables.Link.href, span: hrefSpan)
        }
        let textSpan = b.internText("Sun")
        b.setRow(
            node: linkNode,
            key: NvTables.Text.key,
            words: NvTables.Text.words,
            defaults: NvTables.Text.defaults
        ) { row in
            TestWidgetSceneBuilder.setStr(&row, NvTables.Text.text, span: textSpan)
        }

        let lowerer = NvWidgetSceneLowerer()

        // Compact & minimal slots hoist first Link URL to `scene.widgetURL` and strip inner `linkURL`.
        for family in [
            NvWidgetFamily.liveActivityDynamicIslandCompactLeading,
            .liveActivityDynamicIslandCompactTrailing,
            .liveActivityDynamicIslandMinimal,
        ] {
            let scene = try b.withSceneReader { reader, resources in
                lowerer.lower(reader: reader, family: family, resources: resources)
            }
            XCTAssertEqual(scene.widgetURL?.absoluteString, "nv://celestial/detail", "family \(family)")
            XCTAssertNil(scene.root.nodeStyle?.linkURL, "inner linkURL must be stripped on \(family)")
        }

        // Expanded & Lock Screen preserve inner `linkURL` and do not strip it.
        for family in [
            NvWidgetFamily.liveActivityLockScreen,
            .liveActivityDynamicIslandExpandedLeading,
            .liveActivityDynamicIslandExpandedTrailing,
            .liveActivityDynamicIslandExpandedCenter,
            .liveActivityDynamicIslandExpandedBottom,
        ] {
            let scene = try b.withSceneReader { reader, resources in
                lowerer.lower(reader: reader, family: family, resources: resources)
            }
            XCTAssertNil(scene.widgetURL, "family \(family)")
            XCTAssertEqual(scene.root.nodeStyle?.linkURL?.absoluteString, "nv://celestial/detail", "family \(family)")
        }

        // Propagates through `NvDynamicIslandSnapshot.widgetURL` and `NvLiveActivitySnapshot.widgetURL`.
        let compactScene = try b.withSceneReader { reader, resources in
            lowerer.lower(reader: reader, family: .liveActivityDynamicIslandCompactLeading, resources: resources)
        }
        let island = NvDynamicIslandSnapshot(
            kind: "daytime",
            instanceId: "sun-01",
            rev: 1,
            compactLeading: compactScene,
            compactTrailing: NvWidgetScene(family: .liveActivityDynamicIslandCompactTrailing, root: .empty),
            minimal: NvWidgetScene(family: .liveActivityDynamicIslandMinimal, root: .empty),
            expandedLeading: NvWidgetScene(family: .liveActivityDynamicIslandExpandedLeading, root: .empty),
            expandedTrailing: NvWidgetScene(family: .liveActivityDynamicIslandExpandedTrailing, root: .empty),
            expandedCenter: NvWidgetScene(family: .liveActivityDynamicIslandExpandedCenter, root: .empty),
            expandedBottom: NvWidgetScene(family: .liveActivityDynamicIslandExpandedBottom, root: .empty)
        )
        XCTAssertEqual(island.widgetURL?.absoluteString, "nv://celestial/detail")

        let full = NvLiveActivitySnapshot(
            lockScreen: NvWidgetScene(family: .liveActivityLockScreen, root: .empty),
            dynamicIsland: island
        )
        XCTAssertEqual(full.widgetURL?.absoluteString, "nv://celestial/detail")
    }

    func testLiveActivitySnapshotLowersAll8RegionsAndDecodesBase64Payload() throws {
        let bridge = NvWidgetCBridge(functions: LiveActivityMockBackend.makeFunctions())
        let builder = NvWidgetTimelineBatchBuilder(bridge: bridge)

        let rawState = Array("moon-phase-3".utf8)
        let stateB64 = try NvLiveActivityPayload.encodeStateB64(rawState)

        let snapshot = try builder.buildLiveActivitySnapshot(
            kind: "daytime",
            instanceId: "sun-01",
            rev: 7,
            effectiveEpochS: 1_700_000_000,
            stateB64: stateB64
        )

        XCTAssertEqual(snapshot.kind, "daytime")
        XCTAssertEqual(snapshot.instanceId, "sun-01")
        XCTAssertEqual(snapshot.rev, 7)

        // All 8 regions were rendered cleanly with distinct families, decoded stateBytes, and nodeKey.
        for family in NvWidgetFamily.allLiveActivityRegions {
            let scene = try XCTUnwrap(snapshot.scene(for: family))
            XCTAssertEqual(scene.family, family)
            XCTAssertEqual(scene.effectiveEpochS, 1_700_000_000)
            guard case let .text(text, _, style) = scene.root else {
                XCTFail("expected .text for \(family), got \(scene.root)")
                return
            }
            XCTAssertEqual(text, "region-\(family.rawValue):moon-phase-3")
            XCTAssertTrue(style.accentable)
            XCTAssertEqual(style.nodeKey, 0x1000_0000_0000_0000 | UInt64(family.rawValue))
        }

        // Batches were opened/closed strictly sequentially (max 1 active, 0 leaked) with instanceId config.
        let recorded = LiveActivityMockBackend.shared.withLock {
            ($0.recordedFamilies, $0.recordedConfigs, $0.recordedStateBytes, $0.activeBatches, $0.maxActiveBatches)
        }
        XCTAssertEqual(recorded.0, [7, 8, 9, 10, 11, 12, 13, 14])
        XCTAssertEqual(recorded.1.count, 8)
        XCTAssertTrue(recorded.1.allSatisfy { $0 == Array("sun-01".utf8) })
        XCTAssertTrue(recorded.2.allSatisfy { $0 == rawState })
        XCTAssertEqual(recorded.3, 0)
        XCTAssertEqual(recorded.4, 1)
    }

    func testLiveActivitySnapshotGracefullyHandlesUnsupportedRegionsAndRejectsInvalidPayload() throws {
        let bridge = NvWidgetCBridge(functions: LiveActivityMockBackend.makeFunctions())
        let builder = NvWidgetTimelineBatchBuilder(bridge: bridge)

        // Mark expandedCenter and minimal as unsupported by the producer.
        LiveActivityMockBackend.shared.withLock {
            $0.unsupportedFamilies = [
                NvWidgetFamily.liveActivityDynamicIslandMinimal.rawValue,
                NvWidgetFamily.liveActivityDynamicIslandExpandedCenter.rawValue,
            ]
        }

        let snapshot = try builder.buildLiveActivitySnapshot(
            kind: "daytime",
            instanceId: "sun-02",
            rev: 2,
            stateB64: ""
        )
        XCTAssertEqual(snapshot.minimal.root, .empty)
        XCTAssertEqual(snapshot.expandedCenter.root, .empty)
        if case let .text(label, _, _) = snapshot.lockScreen.root {
            XCTAssertEqual(label, "region-7:")
        } else {
            XCTFail("expected rendered lockScreen scene, got \(snapshot.lockScreen.root)")
        }

        // Invalid Base64 throws `.status(.invalidArg)`.
        XCTAssertThrowsError(
            try builder.buildLiveActivitySnapshot(kind: "daytime", stateB64: "%%%not-base64%%%")
        ) { err in
            XCTAssertEqual(err as? NvWidgetBridgeError, .status(.invalidArg))
        }

        // Oversized > 2,400 B Base64 payload throws `.status(.invalidArg)`.
        let oversizedB64 = Data(repeating: 0xAB, count: NvLiveActivityPayload.maxStateBytes + 1).base64EncodedString()
        XCTAssertThrowsError(
            try builder.buildLiveActivitySnapshot(kind: "daytime", stateB64: oversizedB64)
        ) { err in
            XCTAssertEqual(err as? NvWidgetBridgeError, .status(.invalidArg))
        }
    }

    func testWidgetStyleNodeKeyLowersAndPreventsTransparentWrapperElision() throws {
        let b = TestWidgetSceneBuilder()
        // Wrapper whose ONLY non-default property is `node_key` MUST NOT be elided.
        let keyedWrapper = b.addChild(to: b.rootNode)
        let keyValue: UInt64 = 0xDEAD_BEEF_CAFE_0042
        b.setRow(
            node: keyedWrapper,
            key: NvWidgetsTables.WidgetStyle.key,
            words: NvWidgetsTables.WidgetStyle.words,
            defaults: NvWidgetsTables.WidgetStyle.defaults
        ) { r in
            TestWidgetSceneBuilder.setU64(&r, NvWidgetsTables.WidgetStyle.nodeKey, value: keyValue)
        }

        let textChild = b.addChild(to: keyedWrapper)
        let span = b.internText("Moon")
        b.setRow(node: textChild, key: NvTables.Text.key, words: NvTables.Text.words, defaults: NvTables.Text.defaults) { r in
            TestWidgetSceneBuilder.setStr(&r, NvTables.Text.text, span: span)
        }
        let childKey: UInt64 = 0x1111_2222_3333_4444
        b.setRow(
            node: textChild,
            key: NvWidgetsTables.WidgetStyle.key,
            words: NvWidgetsTables.WidgetStyle.words,
            defaults: NvWidgetsTables.WidgetStyle.defaults
        ) { r in
            TestWidgetSceneBuilder.setU64(&r, NvWidgetsTables.WidgetStyle.nodeKey, value: childKey)
        }

        let scene = try b.withSceneReader { reader, resources in
            NvWidgetSceneLowerer().lower(reader: reader, family: .liveActivityLockScreen, resources: resources)
        }
        guard case let .vStack(_, _, kids, _, wrapperStyle) = scene.root else {
            XCTFail("expected keyed wrapper .vStack to be preserved, got \(scene.root)")
            return
        }
        XCTAssertEqual(wrapperStyle.nodeKey, keyValue)
        XCTAssertEqual(scene.root.nodeKey, keyValue)
        XCTAssertEqual(kids.count, 1)
        XCTAssertEqual(kids[0].nodeKey, childKey)
    }

    #if canImport(SwiftUI)
    @MainActor
    func testConcreteNodeViewStableChildIdentitiesAndLiveActivityRender() throws {
        let k1: UInt64 = 0xAAAA_0001
        let k2: UInt64 = 0xBBBB_0002
        let children: [NvWidgetNode] = [
            .text("A", textStyle: .default, style: NvWidgetNodeStyle(nodeKey: k1)),
            .text("Unkeyed", textStyle: .default, style: .empty),
            .text("B", textStyle: .default, style: NvWidgetNodeStyle(nodeKey: k2)),
            .text("DupA", textStyle: .default, style: NvWidgetNodeStyle(nodeKey: k1)),
        ]
        let ids = NvWidgetNodeView.childIdentities(for: children)
        XCTAssertEqual(ids, [
            .keyed(k1, occurrence: 0),
            .positional(kind: 5, index: 1),
            .keyed(k2, occurrence: 0),
            .keyed(k1, occurrence: 1),
        ])

        // Reordering keyed children preserves their exact `.keyed(k, occurrence: 0)` IDs.
        let reordered: [NvWidgetNode] = [children[2], children[0]]
        let reorderedIds = NvWidgetNodeView.childIdentities(for: reordered)
        XCTAssertEqual(reorderedIds, [
            .keyed(k2, occurrence: 0),
            .keyed(k1, occurrence: 0),
        ])

        // Verify concrete NvWidgetRootView renders a Live Activity scene with animationRev cleanly.
        let scene = NvWidgetScene(
            family: .liveActivityLockScreen,
            rootBackground: NvWidgetRootBackground(
                background: .fixed(Rgba(r: 16, g: 24, b: 48, a: 255)),
                padding: NvWidgetEdgeInsets(top: 8, leading: 12, bottom: 8, trailing: 12)
            ),
            root: .hStack(
                alignment: .center,
                spacing: 8,
                children: reordered,
                overlays: [],
                style: NvWidgetNodeStyle(nodeKey: 0x9999)
            )
        )
        let renderer = ImageRenderer(
            content: NvWidgetRootView(
                scene: scene,
                renderInlineContainerBackground: true,
                animationRev: 4
            ).frame(width: 360, height: 120)
        )
        renderer.scale = 1
        XCTAssertNotNil(renderer.cgImage)
    }

    func testInteractiveLiveActivityPreservesLiveTimerProgressWhileHomeWidgetFreezesSnapshot() {
        let action = NvWidgetActionDescriptor(actionId: 1, schemaHash: 2)
        let interactiveRoot = NvWidgetNode.vStack(
            alignment: .leading,
            spacing: 4,
            children: [
                .text("Pause", textStyle: .default, style: NvWidgetNodeStyle(action: action)),
            ],
            overlays: [],
            style: .empty
        )
        let staticRoot = NvWidgetNode.text("Static", textStyle: .default, style: .empty)

        // Home-screen interactive widget uses snapshotEpochS workaround for iOS 27 WidgetRenderer_Default.
        let interactiveWidget = NvWidgetScene(
            family: .systemMedium,
            root: interactiveRoot,
            effectiveEpochS: 1_700_000_500
        )
        XCTAssertEqual(
            NvWidgetRootView.resolvedTimerProgressSnapshotEpochS(for: interactiveWidget, fallbackNowEpochS: 999),
            1_700_000_500
        )

        // Home-screen non-interactive widget keeps live timer progress (`nil`).
        let staticWidget = NvWidgetScene(
            family: .systemMedium,
            root: staticRoot,
            effectiveEpochS: 1_700_000_500
        )
        XCTAssertNil(NvWidgetRootView.resolvedTimerProgressSnapshotEpochS(for: staticWidget, fallbackNowEpochS: 999))

        // Interactive Live Activities (Lock Screen + all 7 Dynamic Island slots) keep live ticking bars (`nil`).
        for family in NvWidgetFamily.allLiveActivityRegions {
            let liveScene = NvWidgetScene(
                family: family,
                root: interactiveRoot,
                effectiveEpochS: 1_700_000_500
            )
            XCTAssertNil(
                NvWidgetRootView.resolvedTimerProgressSnapshotEpochS(for: liveScene, fallbackNowEpochS: 999),
                "interactive Live Activity \(family) must not freeze timer progress"
            )
        }
    }
    #endif
}

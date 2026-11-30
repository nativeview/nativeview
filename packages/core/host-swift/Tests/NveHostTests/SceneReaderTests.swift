import CNveHostTestABI
import NveHost
import XCTest

final class SceneReaderTests: XCTestCase {
    private let schema = Key64(0xF00D_FACE_C0FF_EE11)

    private func scene() throws -> SceneReader<NveTestSceneView> {
        try SceneReader.open(testScene(), expectedSchema: schema)
    }

    private func assertRejects(_ v: NveTestSceneView, _ expected: SceneError, line: UInt = #line) {
        XCTAssertThrowsError(try SceneReader.open(v, expectedSchema: schema), line: line) {
            XCTAssertEqual($0 as? SceneError, expected, line: line)
        }
    }

    func testNodeIdPacking() {
        let id = NodeId(index: 0x12_3456, generation: 0xAB)
        XCTAssertEqual(id.raw, 0xAB12_3456)
        XCTAssertEqual(id.index, 0x12_3456)
        XCTAssertEqual(id.generation, 0xAB)
        XCTAssertEqual(NodeId(index: 0xFFFF_FFFF, generation: 1).raw, 0x01FF_FFFF)  // masked like Rust
        XCTAssertEqual(NodeId.root.index, 1)
        XCTAssertEqual(NodeId.root.generation, 0)
        XCTAssertTrue(NodeId.null.isNull)
        XCTAssertFalse(NodeId.root.isNull)
        XCTAssertEqual(NodeId(raw: 0x0200_0003).description, "NodeId(3v2)")
    }

    func testRowsRectsAndIdentity() throws {
        let s = try scene()
        XCTAssertEqual(s.frameId, 7)
        XCTAssertEqual(s.sceneEpoch, 5)
        XCTAssertEqual(Array(s.dirtyResources), [3, 9])
        XCTAssertEqual(Array(s.movedIndices), [2])
        XCTAssertEqual(s.nodeCapacity, 4)
        XCTAssertFalse(s.isLive(0))  // reserved null slot
        XCTAssertTrue(s.isLive(1))
        XCTAssertTrue(s.isLive(2))
        XCTAssertFalse(s.isLive(3))
        XCTAssertFalse(s.isLive(4))
        XCTAssertFalse(s.isLive(-1))
        XCTAssertNil(s.row(4))
        XCTAssertNil(s.rect(-1))
        XCTAssertEqual(s.nodeId(at: 1), .root)
        XCTAssertEqual(s.nodeId(at: 2), NodeId(index: 2, generation: 1))
        XCTAssertNil(s.nodeId(at: 3))
        XCTAssertNil(s.nodeId(at: 0))
        XCTAssertEqual(s.index(of: .root), 1)
        XCTAssertEqual(s.index(of: NodeId(index: 2, generation: 1)), 2)
        XCTAssertNil(s.index(of: NodeId(index: 2, generation: 0)))  // stale generation
        XCTAssertNil(s.index(of: NodeId(raw: 0x0200_0003)))  // dead slot
        XCTAssertNil(s.index(of: .null))
        XCTAssertNil(s.index(of: NodeId(index: NodeId.maxIndex, generation: 0)))
        let leaf = try XCTUnwrap(s.row(2))
        XCTAssertEqual(leaf.parentId, .root)
        XCTAssertEqual(leaf.primary_slot, 5)
        XCTAssertEqual(leaf.effects, 4)
        XCTAssertEqual(s.row(1)?.primary_slot, primarySlotNone)
        let r = try XCTUnwrap(s.rect(2))
        XCTAssertEqual([r.x, r.y, r.width, r.height], [10, 20, 100, 50])
        XCTAssertEqual(s.rect(1)?.width, 320)
    }

    func testTableBitset() throws {
        let s = try scene()
        XCTAssertTrue(s.hasTable(2, slot: 5))
        XCTAssertTrue(s.hasTable(2, slot: 33))
        XCTAssertTrue(s.hasTable(2, slot: 127))
        XCTAssertFalse(s.hasTable(2, slot: 32))
        XCTAssertFalse(s.hasTable(2, slot: 64))
        XCTAssertFalse(s.hasTable(2, slot: 128))
        XCTAssertFalse(s.hasTable(2, slot: 255))
        XCTAssertFalse(s.hasTable(9, slot: 5))
        XCTAssertTrue(s.hasTable(1, slot: 5))
        XCTAssertFalse(s.hasTable(1, slot: 6))
        // Primary-slot lookup resolves the realizing table without knowing its key.
        let primary = try XCTUnwrap(s.row(2)?.primary_slot)
        XCTAssertEqual(s.table(slot: primary)?.key, Key64.of("nve.visual"))
        XCTAssertNil(s.table(slot: 0))
        XCTAssertNil(s.table(slot: primarySlotNone))
    }

    func testTextChildrenDirtyRemoved() throws {
        let s = try scene()
        XCTAssertEqual(s.text(offset: 0, len: 3), "hé")
        XCTAssertEqual(s.text(StrSpan(offset: 3, len: 4)), "🚀")
        XCTAssertNil(s.text(offset: 2, len: 1))  // splits "é"
        XCTAssertNil(s.text(offset: 4, len: 3))  // starts mid-rocket
        XCTAssertNil(s.text(offset: 7, len: 1))
        XCTAssertEqual(s.text(offset: 7, len: 0), "")
        XCTAssertNil(s.text(offset: .max, len: .max))
        XCTAssertNil(s.text(offset: 1, len: .max))
        XCTAssertEqual(s.children(of: 1).map(Array.init), [0x0100_0002, 0x0200_0003])
        XCTAssertEqual(s.children(of: 2).map(Array.init), [])
        XCTAssertNil(s.children(of: 7))
        XCTAssertNil(s.children(offset: 1, count: 2))
        XCTAssertNil(s.children(offset: .max, count: .max))
        // Child ids resolve through generations: the dead child drops out.
        let live = try XCTUnwrap(s.children(of: 1)).compactMap { s.index(of: NodeId(raw: $0)) }
        XCTAssertEqual(live, [2])
        var visited: [Int] = []
        s.forEachDirty { index, row, rect in
            XCTAssertTrue(row.isLive)
            XCTAssertEqual(rect.width, s.rect(index)?.width)
            visited.append(index)
        }
        XCTAssertEqual(visited, [1, 2])
        XCTAssertEqual(s.removedIds.map(NodeId.init(raw:)), [NodeId(index: 3, generation: 2)])
        XCTAssertEqual(s.scrollOffset(for: .root).y, 12.5)
        XCTAssertEqual(s.scrollOffset(for: NodeId(index: 2, generation: 1)).y, 0, "no scroll entry")
    }

    func testRejectsHostileViews() throws {
        XCTAssertThrowsError(try SceneReader<NveTestSceneView>.open(nil, expectedSchema: schema)) {
            XCTAssertEqual($0 as? SceneError, .nullView)
        }
        XCTAssertThrowsError(try SceneReader.open(testScene(), expectedSchema: Key64(1))) {
            XCTAssertEqual($0 as? SceneError, .schemaMismatch(expected: Key64(1), actual: schema))
        }
        let base = testScene()
        var v = base
        v.rows = nil
        assertRejects(v, .nullSlab)
        v = base
        v.rects = nil
        assertRejects(v, .nullSlab)
        v = base
        v.children_slab = nil
        assertRejects(v, .nullSlab)
        v = base
        v.dirty_indices = nil
        assertRejects(v, .nullSlab)
        v = base
        v.removed_ids = nil
        assertRejects(v, .nullSlab)
        v = base
        v.tables = nil
        assertRejects(v, .nullSlab)
        v = base
        v.scroll_offsets = nil
        assertRejects(v, .nullSlab)
        v = base
        v.dirty_resources = nil
        assertRejects(v, .nullSlab)
        v = base
        XCTAssertGreaterThan(v.moved_count, 0)
        v.moved_indices = nil
        assertRejects(v, .nullSlab)
        // Counts past the address space are refused before a span is formed.
        v = base
        v.node_capacity = .max
        let fits = UInt64(UInt32.max) <= UInt64(Int.max / MemoryLayout<NveTestNodeRow>.stride)
        if !fits { assertRejects(v, .nullSlab) }
        // Empty views are valid with null pointers, but never without the scene facts.
        var empty = NveTestSceneView()
        empty.schema_hash = schema.value
        assertRejects(empty, .invalidSceneFact(.missing))
        let facts0 = testFacts(nodeCapacity: 0)
        empty.bind(facts0)
        let e = try SceneReader.open(empty, expectedSchema: schema)
        XCTAssertEqual(e.nodeCapacity, 0)
        XCTAssertNil(e.nodeId(at: 1))
        XCTAssertNil(e.children(of: 1))
        e.forEachDirty { _, _, _ in XCTFail("no dirty rows") }
    }

    func testRejectsMisalignedSlabs() throws {
        let base = testScene()
        let words: [UInt32] = [0, 0, 0]
        try words.withUnsafeBytes { raw in
            let odd = try XCTUnwrap(raw.baseAddress).advanced(by: 1)
            var v = base
            v.children_slab = odd.assumingMemoryBound(to: UInt32.self)
            assertRejects(v, .misalignedSlab)
            v = base
            v.dirty_indices = odd.assumingMemoryBound(to: UInt32.self)
            v.dirty_count = 1
            assertRejects(v, .misalignedSlab)
            v = base
            v.moved_indices = odd.assumingMemoryBound(to: UInt32.self)
            v.moved_count = 1
            assertRejects(v, .misalignedSlab)
            v = base
            v.dirty_resources = odd.assumingMemoryBound(to: UInt32.self)
            v.dirty_resource_count = 1
            assertRejects(v, .misalignedSlab)
        }
    }

    func testRejectsInvalidUtf8AndTables() throws {
        let base = testScene()
        let bad: [UInt8] = [0xC0, 0xAF]
        bad.withUnsafeBufferPointer { bp in
            var v = base
            v.text_slab = bp.baseAddress
            v.text_slab_len = 2
            assertRejects(v, .invalidUtf8)
        }
        var badTable = try XCTUnwrap(base.tables).pointee
        badTable.words = 40
        withUnsafePointer(to: badTable) { tp in
            var v = base
            v.tables = tp
            assertRejects(v, .invalidTable(index: 0))
        }
        // Slots are `0..<128` and unique per frame.
        var outOfRange = try XCTUnwrap(base.tables).pointee
        outOfRange.slot = 128
        withUnsafePointer(to: outOfRange) { tp in
            var v = base
            v.tables = tp
            assertRejects(v, .invalidTable(index: 0))
        }
        let twin = try XCTUnwrap(base.tables).pointee
        [twin, twin].withUnsafeBufferPointer { tp in
            var v = base
            v.tables = tp.baseAddress
            v.table_count = 2
            assertRejects(v, .invalidTable(index: 1))
        }
    }

    /// Open is O(changed + tables): dirty / moved indices are bounds-checked, scroll offsets and
    /// dirty resources must be strictly ascending (scroll lookups binary-search them).
    func testRejectsOutOfRangeIndicesAndUnsortedIds() throws {
        let base = testScene()
        let past: [UInt32] = [base.node_capacity]
        past.withUnsafeBufferPointer { p in
            var v = base
            v.dirty_indices = p.baseAddress
            v.dirty_count = 1
            assertRejects(v, .nodeIndexOutOfRange)
            v = base
            v.moved_indices = p.baseAddress
            v.moved_count = 1
            assertRejects(v, .nodeIndexOutOfRange)
        }
        let resources: [UInt32] = [9, 3]
        resources.withUnsafeBufferPointer { p in
            var v = base
            v.dirty_resources = p.baseAddress
            assertRejects(v, .unsortedIds)
        }
        let scrolls = [NveTestScrollOffset(node_id: 2, x: 0, y: 1), NveTestScrollOffset(node_id: 2, x: 0, y: 2)]
        scrolls.withUnsafeBufferPointer { p in
            var v = base
            v.scroll_offsets = p.baseAddress
            v.scroll_count = 2
            assertRejects(v, .unsortedIds)
        }
        let sorted = (1...9).map { NveTestScrollOffset(node_id: UInt32($0) * 2, x: Float($0), y: 0) }
        try sorted.withUnsafeBufferPointer { p in
            var v = base
            v.scroll_offsets = p.baseAddress
            v.scroll_count = UInt32(p.count)
            let s = try SceneReader.open(v, expectedSchema: schema)
            for id in 1...19 {
                XCTAssertEqual(s.scrollOffset(for: NodeId(raw: UInt32(id))).x, id % 2 == 0 ? Float(id / 2) : 0, "id \(id)")
            }
        }
    }

    func testReadsAreAllocationFree() throws {
        #if DEBUG
        try XCTSkipIf(true, "allocation counts are only meaningful in optimized builds (swift test -c release)")
        #endif
        let s = try scene()
        var sum: UInt64 = 0
        func pass(_ iterations: Int) {
            for _ in 0..<iterations {
                s.forEachDirty { index, row, rect in sum &+= UInt64(index) &+ UInt64(row.child_len) &+ UInt64(rect.width) }
                for raw in s.children(of: 1) ?? UnsafeBufferPointer(start: nil, count: 0) {
                    sum &+= UInt64(s.index(of: NodeId(raw: raw)) ?? 0)
                }
                sum &+= UInt64(s.textBytes(offset: 0, len: 3)?.count ?? 0)
                sum &+= s.hasTable(2, slot: 127) ? 1 : 0
                sum &+= UInt64(s.table(slot: 5)?.rowCount ?? 0)
            }
        }
        pass(2)  // warm up first-use runtime metadata
        guard nve_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc hook on this platform") }
        pass(64)
        let allocs = nve_test_alloc_count_end()
        XCTAssertGreaterThan(sum, 0)
        XCTAssertEqual(allocs, 0, "SceneReader reads allocated \(allocs) times in 64 passes")
    }

    func testParagraphSpansAndRejections() throws {
        let base = testScene()
        // Live node 2 has NodeId(index: 2, generation: 1).
        let ownerId = NodeId(index: 2, generation: 1).raw
        let paraBytes = Array("hé world".utf8)
        let fontBytes = Array("Inter,hé".utf8)
        let n2p: [UInt32] = [paragraphNone, paragraphNone, 0, paragraphNone]
        var r0 = NveTestTextRun()
        r0.text_off = 0; r0.text_len = 3; r0.node_id = ownerId; r0.font_size = 16; r0.font_weight = 400
        r0.font_family_off = 0; r0.font_family_len = 5
        var r1 = NveTestTextRun()
        r1.text_off = 3; r1.text_len = 6; r1.node_id = ownerId; r1.font_size = 20; r1.font_weight = 700
        let runs = [r0, r1]
        var span = NveTestParagraphSpan()
        span.owner_node_id = ownerId; span.text_off = 0; span.text_len = UInt32(paraBytes.count)
        span.run_off = 0; span.run_len = 2

        try paraBytes.withUnsafeBufferPointer { pt in
            try fontBytes.withUnsafeBufferPointer { ff in
                try n2p.withUnsafeBufferPointer { map in
                    try runs.withUnsafeBufferPointer { rp in
                        try withUnsafePointer(to: span) { sp in
                            var v = base
                            v.text_slab = ff.baseAddress; v.text_slab_len = UInt32(ff.count)
                            v.node_to_paragraph = map.baseAddress
                            v.paragraphs = sp; v.paragraph_count = 1
                            v.paragraph_runs = rp.baseAddress; v.paragraph_run_count = 2
                            v.paragraph_text = pt.baseAddress; v.paragraph_text_len = UInt32(pt.count)

                            let s = try SceneReader.open(v, expectedSchema: schema)
                            let got = try XCTUnwrap(s.paragraphSpan(forNode: 2))
                            XCTAssertEqual(s.paragraphTextString(for: got), "hé world")
                            let gotRuns = try XCTUnwrap(s.paragraphRuns(for: got))
                            XCTAssertEqual(gotRuns.count, 2)
                            XCTAssertEqual(s.runTextString(for: gotRuns[0], in: got), "hé")
                            XCTAssertEqual(s.runTextString(for: gotRuns[1], in: got), " world")
                            XCTAssertEqual(s.runFontFamily(for: gotRuns[0]), "Inter")
                            XCTAssertNil(s.paragraphSpan(forNode: 1))
                            XCTAssertNil(s.paragraphSpan(forNode: 3))  // dead slot

                            // Owner mismatch yields nil from paragraphSpan(forNode:).
                            var wrongOwner = span
                            wrongOwner.owner_node_id = NodeId(index: 2, generation: 9).raw
                            try withUnsafePointer(to: wrongOwner) { wsp in
                                var wv = v; wv.paragraphs = wsp
                                let ws = try SceneReader.open(wv, expectedSchema: schema)
                                XCTAssertNil(ws.paragraphSpan(forNode: 2))
                            }

                            // Out-of-bounds mapping rejected at open.
                            let badMap: [UInt32] = [paragraphNone, paragraphNone, 1, paragraphNone]
                            badMap.withUnsafeBufferPointer { bmp in
                                var bv = v; bv.node_to_paragraph = bmp.baseAddress
                                assertRejects(bv, .invalidParagraph)
                            }
                            // Mid-UTF-8 run split rejected at open.
                            var badRuns = runs
                            badRuns[0].text_len = 2; badRuns[1].text_off = 2; badRuns[1].text_len = 7
                            badRuns.withUnsafeBufferPointer { brp in
                                var bv = v; bv.paragraph_runs = brp.baseAddress
                                assertRejects(bv, .invalidParagraph)
                            }
                            // Gapped runs rejected at open.
                            var gapRuns = runs
                            gapRuns[1].text_off = 4; gapRuns[1].text_len = 5
                            gapRuns.withUnsafeBufferPointer { grp in
                                var bv = v; bv.paragraph_runs = grp.baseAddress
                                assertRejects(bv, .invalidParagraph)
                            }
                            // Mid-UTF-8 font_family slice rejected at open.
                            var badFf = runs
                            badFf[0].font_family_off = 7; badFf[0].font_family_len = 1
                            badFf.withUnsafeBufferPointer { bfp in
                                var bv = v; bv.paragraph_runs = bfp.baseAddress
                                assertRejects(bv, .invalidParagraph)
                            }
                            // Empty text with non-empty runs rejected at open.
                            var emptySpan = span
                            emptySpan.text_len = 0
                            withUnsafePointer(to: emptySpan) { esp in
                                var bv = v; bv.paragraphs = esp
                                assertRejects(bv, .invalidParagraph)
                            }
                        }
                    }
                }
            }
        }
    }

    func testTableCommandsAndRejections() throws {
        let base = testScene()
        let key = Key64.of("nve.web_view")
        let payload: [UInt8] = Array("https://nve.dev".utf8)
        let cmds = [
            NveTestTableCommand(
                table_key_lo: key.lo, table_key_hi: key.hi,
                node: NodeId(index: 2, generation: 1).raw, op: 1,
                payload_off: 0, payload_len: UInt32(payload.count)),
            NveTestTableCommand(
                table_key_lo: key.lo, table_key_hi: key.hi,
                node: NodeId(index: 2, generation: 1).raw, op: 2,
                payload_off: UInt32(payload.count), payload_len: 0),
        ]
        try cmds.withUnsafeBufferPointer { cp in
            try payload.withUnsafeBufferPointer { bp in
                var v = base
                v.command_count = UInt32(cp.count)
                v.command_bytes_len = UInt32(bp.count)
                v.commands = cp.baseAddress
                v.command_bytes = bp.baseAddress
                let s = try SceneReader.open(v, expectedSchema: schema)
                XCTAssertEqual(s.commands.count, 2)
                XCTAssertEqual(s.commands[0].tableKey, key)
                XCTAssertEqual(s.commands[0].op, 1)
                let p0 = try XCTUnwrap(s.commandPayload(for: s.commands[0]))
                XCTAssertEqual(String(decoding: p0, as: UTF8.self), "https://nve.dev")
                XCTAssertEqual(s.commandPayload(for: s.commands[1])?.count, 0)

                // NULL command slabs with non-zero counts rejected.
                var bv = v
                bv.commands = nil
                assertRejects(bv, .nullSlab)
                bv = v
                bv.command_bytes = nil
                assertRejects(bv, .nullSlab)

                // Misaligned commands pointer rejected.
                let rawWords: [UInt32] = [0, 0, 0, 0, 0, 0, 0, 0]
                try rawWords.withUnsafeBytes { raw in
                    let odd = try XCTUnwrap(raw.baseAddress).advanced(by: 1)
                    var mv = v
                    mv.command_count = 1
                    mv.commands = odd.assumingMemoryBound(to: NveTestTableCommand.self)
                    assertRejects(mv, .misalignedSlab)
                }

                // OOB payload_off + payload_len (including u32 overflow) rejected.
                var oob = cmds[0]
                oob.payload_off = UInt32(payload.count)
                oob.payload_len = 1
                withUnsafePointer(to: oob) { oobPtr in
                    var ov = v
                    ov.command_count = 1
                    ov.commands = oobPtr
                    assertRejects(ov, .invalidCommand)
                }
                var wrap = cmds[0]
                wrap.payload_off = UInt32.max
                wrap.payload_len = 2
                withUnsafePointer(to: wrap) { wrapPtr in
                    var wv = v
                    wv.command_count = 1
                    wv.commands = wrapPtr
                    assertRejects(wv, .invalidCommand)
                }
            }
        }
    }

    func testOverlaysAndValidation() throws {
        let flags = UInt16(nveOverlayFlagModal | nveOverlayFlagBackdropScrim | nveOverlayFlagCloseOnEscape)
        let good = NveTestOverlayItem(
            node_id: NodeId(index: 2, generation: 1).raw,
            x: 24, y: 36, width: 220, height: 110,
            flags: flags, layer: UInt8(nveOverlayLayerTooltip), _pad: 0,
            backdrop_color: 0x8C2A_170F, anchor_node_id: NodeId(index: 1, generation: 0).raw
        )
        // Slot 1 hidden (closed overlay root), slot 2 hoisted (the open overlay).
        let facts = testFacts(nodeCapacity: 4)
        facts.topLayerStates[1] = UInt8(nveTopLayerStateHidden)
        facts.topLayerStates[2] = UInt8(nveTopLayerStateHoisted)
        var v = testScene()
        v.bind(facts)
        try withUnsafePointer(to: good) { ptr in
            var ov = v  // `ptr` dies with this closure: never store it in `v`
            ov.overlay_count = 1
            ov.overlays = ptr
            let s = try SceneReader.open(ov, expectedSchema: schema)
            XCTAssertEqual(s.overlays.count, 1)
            let item = try XCTUnwrap(s.overlay(for: NodeId(index: 2, generation: 1)))
            XCTAssertEqual(item.x, 24)
            XCTAssertTrue(item.isModal && item.hasBackdropScrim && !item.lightDismiss && UInt32(item.flags) & nveOverlayFlagCloseOnEscape != 0)
            XCTAssertEqual(item.backdropColor, 0x8C2A_170F)
            XCTAssertEqual(item.anchor_node_id, NodeId(index: 1, generation: 0).raw)
            XCTAssertNil(s.overlay(for: NodeId(raw: 0xDEAD)))
            XCTAssertEqual(s.topLayerState(for: NodeId(index: 2, generation: 1)), .hoisted)
            XCTAssertEqual(s.topLayerState(for: NodeId(index: 1, generation: 0)), .hidden)
            XCTAssertEqual(s.topLayerState(for: NodeId(index: 3, generation: 2)), .none)
            XCTAssertEqual(s.topLayerState(for: NodeId(index: 2, generation: 9)), .none, "stale generation")
            XCTAssertEqual(s.topLayerState(for: NodeId(index: 99, generation: 0)), .none, "out of range")
            XCTAssertEqual(s.facts.closeTarget, 0, "no close target by default")

            // The close target / topmost modal facts read back; a dead one is a fact error, a
            // live one that is no open overlay a top-layer error.
            facts.closeTarget = good.node_id
            facts.topmostModal = good.node_id
            let owned = try SceneReader.open(ov, expectedSchema: schema)
            XCTAssertEqual(owned.facts.closeTarget, good.node_id)
            XCTAssertEqual(owned.facts.topmostModal, good.node_id)
            facts.closeTarget = NodeId(index: 2, generation: 9).raw
            assertRejects(ov, .invalidSceneFact(.value))
            facts.closeTarget = 0
            facts.topmostModal = NodeId(index: 1, generation: 0).raw
            assertRejects(ov, .invalidTopLayerState)
            facts.topmostModal = 0
        }

        // NULL slabs; table shape violations.
        var bv = v
        bv.overlay_count = 1
        bv.overlays = nil
        assertRejects(bv, .nullSlab)
        bv = v
        bv.facts = nil
        assertRejects(bv, .nullSlab)
        bv = v
        bv.fact_count -= 1
        assertRejects(bv, .invalidSceneFact(.missing))
        let entries = Array(facts.entries)
        for (bad, error) in [
            ([entries[0], entries[1], entries[1]], SceneFactError.duplicate),
            ([entries[0], entries[1], entries[2], NveTestSceneFact(fact_id: entries[1].fact_id ^ 1, stride: 4, count: 1,
                                                                   data: entries[1].data)], .unknown),
            ([entries[0], NveTestSceneFact(fact_id: entries[1].fact_id, stride: 2, count: 1, data: entries[1].data),
              entries[2]], .shape),
            ([NveTestSceneFact(fact_id: entries[0].fact_id, stride: 1, count: 3, data: entries[0].data), entries[1],
              entries[2]], .shape),
        ] {
            bad.withUnsafeBufferPointer { bp in
                var mv = v
                mv.facts = bp.baseAddress
                mv.fact_count = UInt32(bp.count)
                assertRejects(mv, .invalidSceneFact(error))
            }
        }

        // Dead slot / stale gen / NaN / negative width / bad layer / unknown flag bits / non-zero pad
        func item(_ id: UInt32, x: Float = 0, width: Float = 10, flags: UInt16 = 0, layer: UInt8 = 1, pad: UInt8 = 0,
                  anchor: UInt32 = 0)
            -> NveTestOverlayItem {
            NveTestOverlayItem(node_id: id, x: x, y: 0, width: width, height: 10, flags: flags, layer: layer,
                               _pad: pad, backdrop_color: 0, anchor_node_id: anchor)
        }
        let bads: [NveTestOverlayItem] = [
            item(good.node_id, anchor: NodeId(index: 3, generation: 2).raw),
            item(good.node_id, anchor: NodeId(index: 99, generation: 0).raw),
            item(NodeId(index: 3, generation: 2).raw),
            item(NodeId(index: 2, generation: 9).raw),
            item(good.node_id, x: .nan),
            item(good.node_id, width: -1),
            item(good.node_id, layer: UInt8(nveOverlayLayerMax) + 1),
            item(good.node_id, flags: 0x80),
            item(good.node_id, flags: UInt16(nveOverlayFlagMask) + 1),
            item(good.node_id, pad: 1),
        ]
        for bad in bads {
            withUnsafePointer(to: bad) { ptr in
                var mv = v
                mv.overlay_count = 1
                mv.overlays = ptr
                assertRejects(mv, .invalidOverlay)
            }
        }

        // An out-of-range state byte, and an overlay item whose slot is not hoisted.
        facts.topLayerStates[1] = UInt8(nveTopLayerStateHidden) + 1
        var mv = v
        mv.overlay_count = 0
        assertRejects(mv, .invalidSceneFact(.value))
        facts.topLayerStates[1] = 0
        facts.topLayerStates[2] = UInt8(nveTopLayerStateHidden)
        withUnsafePointer(to: good) { ptr in
            mv.overlay_count = 1
            mv.overlays = ptr
            assertRejects(mv, .invalidTopLayerState)
        }
    }
}

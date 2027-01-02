import CNvHostTestABI
import NativeViewHost
import XCTest

final class ValidationCacheTests: XCTestCase {
    private let schema = Key64(0xF00D_FACE_C0FF_EE11)

    private func withParagraphFrame(
        _ body: (NvTestSceneView, [UInt8], [UInt8]) throws -> Void
    ) throws {
        var v = testScene()
        v.scene_epoch = 1
        v.text_slab_epoch = 10
        v.paragraph_epoch = 20

        let textCopy = Array(UnsafeBufferPointer(start: v.text_slab, count: Int(v.text_slab_len)))
        let paraText: [UInt8] = Array("hé ok".utf8)
        let paraTextCopy: [UInt8] = [0x68, 0xC3, 0xA9, 0x20, 0x6F, 0x6B]
        let n2p: [UInt32] = [paragraphNone, 0, paragraphNone, paragraphNone]
        let span = NvTestParagraphSpan(
            owner_node_id: NodeId.root.raw,
            text_off: 0,
            text_len: UInt32(paraText.count),
            run_off: 0,
            run_len: 1,
            max_lines: 0,
            text_align: 0,
            white_space: 0,
            word_break: 0,
            overflow_wrap: 0,
            base_direction: 0,
            flags: 0,
            _reserved: 0,
            full_text_off: 0,
            full_text_len: UInt32(paraText.count)
        )
        let run = NvTestTextRun(
            text_off: 0,
            text_len: UInt32(paraText.count),
            node_id: NodeId.root.raw,
            color: 0xFF00_0000,
            background: 0,
            font_size: 14,
            letter_spacing: 0,
            line_height: 0,
            font_family_off: 0,
            font_family_len: 0,
            font_weight: 400,
            line_height_unit: 0,
            font_style: 0,
            text_decoration: 0,
            run_flags: 0,
            text_decoration_style: 0,
            text_decoration_set: 0,
            font_variations: 0,
            font_var_off: 0,
            font_var_len: 0,
            font_features: 0,
            font_feat_off: 0,
            font_feat_len: 0,
            baseline_shift: 0,
            font_family: 0,
            text_decoration_color: 0,
            text_decoration_thickness: 0,
            text_underline_offset: 0
        )

        try n2p.withUnsafeBufferPointer { n2pBuf in
            try [span].withUnsafeBufferPointer { spanBuf in
                try [run].withUnsafeBufferPointer { runBuf in
                    try paraText.withUnsafeBufferPointer { ptBuf in
                        v.node_to_paragraph = n2pBuf.baseAddress
                        v.paragraphs = spanBuf.baseAddress
                        v.paragraph_count = 1
                        v.paragraph_runs = runBuf.baseAddress
                        v.paragraph_run_count = 1
                        v.paragraph_text = ptBuf.baseAddress
                        v.paragraph_text_len = UInt32(ptBuf.count)
                        try body(v, textCopy, paraTextCopy)
                    }
                }
            }
        }
    }

    func testSteadyStateAndInvalidation() throws {
        try withParagraphFrame { v, textCopy, paraTextCopy in
            var cache = SceneValidationCache()

            // 1. Cold miss.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.valid)
            XCTAssertFalse(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)

            // 2. Steady-state hit.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.lastTextSlabCached)
            XCTAssertTrue(cache.lastParagraphCached)

            // 3. Text slab pointer change invalidates both text and paragraph.
            try textCopy.withUnsafeBufferPointer { tb in
                var mv = v
                mv.text_slab = tb.baseAddress
                _ = try SceneReader.open(mv, expectedSchema: schema, cache: &cache)
                XCTAssertFalse(cache.lastTextSlabCached)
                XCTAssertFalse(cache.lastParagraphCached)
                _ = try SceneReader.open(mv, expectedSchema: schema, cache: &cache)
                XCTAssertTrue(cache.lastTextSlabCached)
                XCTAssertTrue(cache.lastParagraphCached)

                // 4. Paragraph text pointer change keeps text cached, re-validates paragraph.
                try paraTextCopy.withUnsafeBufferPointer { pb in
                    var pv = mv
                    pv.paragraph_text = pb.baseAddress
                    _ = try SceneReader.open(pv, expectedSchema: schema, cache: &cache)
                    XCTAssertTrue(cache.lastTextSlabCached)
                    XCTAssertFalse(cache.lastParagraphCached)
                }
            }

            // 5. Text slab length change invalidates both.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            var lenV = v
            lenV.text_slab_len = 3  // "hé"
            _ = try SceneReader.open(lenV, expectedSchema: schema, cache: &cache)
            XCTAssertFalse(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)

            // 6. text_slab_epoch bump invalidates BOTH text and paragraph.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.lastTextSlabCached && cache.lastParagraphCached)
            var tEpochV = v
            tEpochV.text_slab_epoch = 11
            _ = try SceneReader.open(tEpochV, expectedSchema: schema, cache: &cache)
            XCTAssertFalse(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)

            // 7. paragraph_epoch bump keeps text cached, re-validates paragraph.
            _ = try SceneReader.open(tEpochV, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.lastTextSlabCached && cache.lastParagraphCached)
            var pEpochV = tEpochV
            pEpochV.paragraph_epoch = 21
            _ = try SceneReader.open(pEpochV, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)

            // 8. node_capacity change invalidates paragraph while keeping text cached.
            _ = try SceneReader.open(pEpochV, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.lastTextSlabCached && cache.lastParagraphCached)
            var capV = pEpochV
            capV.node_capacity = 3
            let facts = testFacts(nodeCapacity: 3)
            capV.bind(facts)
            let capDirty: [UInt32] = [1, 2]
            try capDirty.withUnsafeBufferPointer { db in
                capV.dirty_indices = db.baseAddress
                capV.dirty_count = 2
                _ = try SceneReader.open(capV, expectedSchema: schema, cache: &cache)
                XCTAssertTrue(cache.lastTextSlabCached)
                XCTAssertFalse(cache.lastParagraphCached)
            }

            // 9. scene_epoch change invalidates both.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            var sEpochV = v
            sEpochV.scene_epoch = 2
            _ = try SceneReader.open(sEpochV, expectedSchema: schema, cache: &cache)
            XCTAssertFalse(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)
        }
    }

    func testHostileZeroEpochAndRejectedFrameReset() throws {
        try withParagraphFrame { v, _, _ in
            var cache = SceneValidationCache()
            let badUtf8: [UInt8] = [0xFF, 0xFE, 0x80]
            try badUtf8.withUnsafeBufferPointer { bb in
                var badV = v
                badV.text_slab_epoch = 0
                badV.paragraph_epoch = 0
                badV.text_slab = bb.baseAddress
                badV.text_slab_len = UInt32(bb.count)
                XCTAssertThrowsError(try SceneReader.open(badV, expectedSchema: schema, cache: &cache)) {
                    XCTAssertEqual($0 as? SceneError, .invalidUtf8)
                }
                XCTAssertFalse(cache.valid)
                XCTAssertFalse(cache.lastTextSlabCached)
                XCTAssertFalse(cache.lastParagraphCached)
            }

            // Warm cache on valid frame.
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.valid && cache.lastTextSlabCached && cache.lastParagraphCached)

            // Rejected frame resets cache so subsequent open with prior key re-validates.
            var badSchema = v
            badSchema.schema_hash ^= 1
            XCTAssertThrowsError(try SceneReader.open(badSchema, expectedSchema: schema, cache: &cache))
            XCTAssertFalse(cache.valid)

            _ = try SceneReader.open(v, expectedSchema: schema, cache: &cache)
            XCTAssertTrue(cache.valid)
            XCTAssertFalse(cache.lastTextSlabCached)
            XCTAssertFalse(cache.lastParagraphCached)
        }
    }
}

import CNvAbi
import NativeViewHost
import NativeViewHostAbi
import XCTest

// The generated C structs satisfy the runtime protocols with empty extensions.
extension NvTableView: TableViewABI {}

/// `nv codegen abi` output against this package's static runtime: generated table keys must be
/// `xxh64(name)`, every field spec must fit its row, and Track 1B-1d event/inheritance/optional
/// constants must agree between pure-Swift `NativeViewHost` and C `CNvAbi`.
final class GeneratedAbiTests: XCTestCase {
    func testGeneratedTablesMatchTheRuntime() {
        XCTAssertEqual(NvTables.all.count, Int(NV_TABLE_COUNT))
        for t in NvTables.all {
            XCTAssertEqual(t.key, Key64.of(t.name), t.name)
            XCTAssertTrue((1...maxTableWords).contains(t.words), t.name)
            if t.eventsWord != noValWord {
                XCTAssertLessThan(Int(t.eventsWord), t.words, t.name)
                XCTAssertFalse(t.inherited, t.name)
            }
            for f in t.fields {
                XCTAssertTrue(f.fits(words: t.words), t.name)
                if t.inherited {
                    XCTAssertLessThan(f.explicitBit, 32, t.name)
                } else {
                    XCTAssertEqual(f.explicitBit, noValWord, t.name)
                    XCTAssertFalse(f.inherits, t.name)
                }
            }
        }
        XCTAssertEqual(NvTables.Layout.key, Key64(NV_TABLE_LAYOUT_KEY))
        XCTAssertEqual(NvTables.Layout.defaults.count, NvTables.Layout.words)
        XCTAssertEqual(NvTables.Layout.eventsWord, 0)
        XCTAssertEqual(NvTables.Interaction.eventsWord, 0)
        XCTAssertEqual(NvTables.Scroll.eventsWord, 0)

        // Typography is #[nv_table(inherited)]: word 0 is __explicit, no separate TypographySet field.
        XCTAssertTrue(NvTables.Typography.inherited)
        XCTAssertEqual(NvTables.Typography.eventsWord, noValWord)
        XCTAssertEqual(NvTables.Typography.color.explicitBit, 0)
        XCTAssertTrue(NvTables.Typography.color.inherits)
        XCTAssertEqual(NvTables.Typography.maxLines.opt, .zeroNiche)
        XCTAssertEqual(NvTables.Layout.aspectRatio.opt, .wideBit)
        XCTAssertEqual(NvTables.Interaction.tabIndex.opt, .bit0Present)
        XCTAssertEqual(NvTables.Accessibility.role.opt, .plusOne)
        XCTAssertEqual(NvTables.GridItem.columnStart.kind, .gridLine)

        // The pure-Swift generated constants match the C ABI header `CNvAbi` imports.
        XCTAssertEqual(nvRowIndexPageLen, UInt32(NV_ROW_INDEX_PAGE_LEN))
        XCTAssertEqual(nvRowIndexPageBits, UInt32(NV_ROW_INDEX_PAGE_BITS))
        XCTAssertEqual(nvRowIndexNoPage, UInt32(NV_ROW_INDEX_NO_PAGE))
        XCTAssertEqual(nvRowIndexPageLen, 1 << nvRowIndexPageBits)

        // Uniform 64 B NvEvent + NvEventBatch ABI parity between Swift and C.
        XCTAssertEqual(nvEventSize, UInt32(NV_EVENT_SIZE))
        XCTAssertEqual(nvEventAlign, UInt32(NV_EVENT_ALIGN))
        XCTAssertEqual(nvEventInlineKeyCap, UInt32(NV_EVENT_INLINE_KEY_CAP))
        XCTAssertEqual(MemoryLayout<CNvAbi.NvEvent>.size, 64)
        XCTAssertEqual(MemoryLayout<CNvAbi.NvEvent>.stride, 64)
        XCTAssertEqual(MemoryLayout<CNvAbi.NvEventBatch>.size, MemoryLayout<Int>.size == 8 ? 24 : 16)
        XCTAssertEqual(nvTableInteraction, UInt64(NV_TABLE_INTERACTION))
        XCTAssertEqual(nvTableScroll, UInt64(NV_TABLE_SCROLL))
        XCTAssertEqual(nvTableLayout, UInt64(NV_TABLE_LAYOUT))
        XCTAssertEqual(nvTableCustom, UInt64(NV_TABLE_CUSTOM))
        XCTAssertEqual(nvEventFlagModMeta, UInt32(NV_EVENT_FLAG_MOD_META))
        XCTAssertEqual(nvEventFlagUtf8Bytes, UInt32(NV_EVENT_FLAG_UTF8_BYTES))
        XCTAssertEqual(nvEventFlagInlineKeyUtf8, UInt32(NV_EVENT_FLAG_INLINE_KEY_UTF8))
        XCTAssertEqual(nvEventFlagCustomNamed, UInt32(NV_EVENT_FLAG_CUSTOM_NAMED))
        XCTAssertEqual(nvEventFlagKeySplitBytes, UInt32(NV_EVENT_FLAG_KEY_SPLIT_BYTES))

        // EventEnum discriminants match generated EventSet bits.
        XCTAssertEqual(InteractionEventId.press.eventBit, NvInteractionEventSet.press)
        XCTAssertEqual(InteractionEventId.wheel.eventBit, NvInteractionEventSet.wheel)
        XCTAssertEqual(ScrollEventId.scroll.eventBit, NvScrollEventSet.scroll)
        XCTAssertEqual(ScrollEventId.snap.eventBit, NvScrollEventSet.snap)
        XCTAssertEqual(ScrollEventId.prepare.eventBit, NvScrollEventSet.prepare)
        XCTAssertEqual(LayoutEventId.layout.eventBit, NvLayoutEventSet.layout)
        XCTAssertEqual(LayoutEventId.resize.eventBit, NvLayoutEventSet.resize)
    }

    func testGeneratedStrAndOptionalFieldsReadCorrectly() throws {
        var row = [UInt32](repeating: 0, count: NvTables.Accessibility.words)
        let label = NvTables.Accessibility.label
        row[Int(label.word)] = 5
        row[Int(label.word) + 1] = 7
        // role (.plusOne): 0 = nil, NvAriaRole.button (0) -> stored as 1.
        row[Int(NvTables.Accessibility.role.word)] |= (NvAriaRole.button.rawValue + 1) << NvTables.Accessibility.role.shift
        // level (.bit0Present): Some(3) -> (3 << 1) | 1 = 7.
        row[Int(NvTables.Accessibility.level.word)] |= ((3 << 1) | 1) << NvTables.Accessibility.level.shift
        // valueNow (.wideBit): presence bit set, valWord = Float(42.5).bitPattern.
        let vn = NvTables.Accessibility.valueNow
        row[Int(vn.word)] |= 1 << vn.shift
        row[Int(vn.valWord)] = Float(42.5).bitPattern

        try row.withUnsafeBufferPointer { rows in
            let table = try XCTUnwrap(TableReader(
                key: NvTables.Accessibility.key, slot: 0, words: rows.count, rowCount: 1, rows: rows))
            XCTAssertEqual(table.str(0, label), StrSpan(offset: 5, len: 7))
            XCTAssertEqual(table.enumValue(0, NvTables.Accessibility.role), NvAriaRole.button.rawValue)
            XCTAssertEqual(table.u32(0, NvTables.Accessibility.level), 3)
            XCTAssertEqual(table.f32(0, vn), 42.5)
            XCTAssertNil(table.f32(0, NvTables.Accessibility.valueMin))
        }
    }

    func testPackRgbaAndRunOnMainHelpers() {
        XCTAssertEqual(Rgba.pack(0x11, 0x22, 0x33, 0x44), 0x4433_2211)
        XCTAssertEqual(Rgba.pack(0x11, 0x22, 0x33), 0xFF33_2211)
        let color = Rgba(r: 0xAA, g: 0xBB, b: 0xCC, a: 0xDD)
        XCTAssertEqual(color.packed, 0xDDCC_BBAA)
        XCTAssertEqual(color.r, 0xAA)
        XCTAssertEqual(color.g, 0xBB)
        XCTAssertEqual(color.b, 0xCC)
        XCTAssertEqual(color.a, 0xDD)

        XCTAssertEqual(runOnMain { Thread.isMainThread }, true)
        let asyncDone = expectation(description: "runOnMainAsync on main")
        runOnMainAsync {
            XCTAssertTrue(Thread.isMainThread)
            asyncDone.fulfill()
        }
        wait(for: [asyncDone], timeout: 2.0)

        let bgSyncDone = expectation(description: "runOnMain from background")
        let bgAsyncDone = expectation(description: "runOnMainAsync from background")
        DispatchQueue.global().async {
            let onMain = runOnMain { Thread.isMainThread }
            XCTAssertTrue(onMain)
            bgSyncDone.fulfill()
            runOnMainAsync {
                XCTAssertTrue(Thread.isMainThread)
                bgAsyncDone.fulfill()
            }
        }
        wait(for: [bgSyncDone, bgAsyncDone], timeout: 2.0)
    }
}

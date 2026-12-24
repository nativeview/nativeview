import CNvAbi
import CNvHostTestABI
import NativeViewHost
import NativeViewHostAbi
import XCTest

private let table = Key64.of("nv.test.modular_table")

/// `BatchEvent`: owned events read back exactly what each `EventBatchBuilder` push wrote.
final class BatchEventTests: XCTestCase {
    /// One event of every kind.
    private func sample() throws -> EventBatchBuilder {
        var b = EventBatchBuilder()
        b.pushFocus(surface: 1, node: 10, timestamp: 100)
        b.pushPress(surface: 1, node: 11, timestamp: 200, x: 12.5, y: 34.25)
        b.pushScroll(surface: 1, node: 12, timestamp: 300, x: 0, y: 145.5, contentWidth: 320, contentHeight: 900)
        b.pushTableEventText(table: table, surface: 1, node: 13, timestamp: 400, event: 0, text: "Typing ✍️")
        b.pushLayout(surface: 1, node: 14, timestamp: 500, x: 4, y: 8, width: 200, height: 100)
        let value = try DynamicValue(any: ["action": "submit", "items": [1, 2]] as [String: Any])
        b.pushCustom(surface: 1, node: 15, timestamp: 600, name: "onFormSubmit", data: value.bytes)
        b.pushCustom(surface: 1, node: 16, timestamp: 700, name: "onRawBytes", data: [0xFF, 0x01] as [UInt8])
        b.pushKeyDown(surface: 1, node: 17, timestamp: 800, key: "Enter", code: "Enter", flags: [.modMeta, .modShift], keyCode: 13)
        b.pushKeyUp(surface: 1, node: 18, timestamp: 850, key: "VeryLongCustomKeyIdentifierName", code: "KeyCustom",
                    flags: [.modCtrl, .composing], keyCode: 99)
        b.pushPointer(surface: 1, node: 19, timestamp: 900, event: .pointerDown, x: 10, y: 20,
                      flags: EventFlags([.modShift, .capture]).withPointerButton(2))
        b.pushWheel(surface: 1, node: 20, timestamp: 950, deltaX: -3.5, deltaY: 12, flags: .modMeta)
        b.pushTableEvent(table: table, surface: 1, node: 21, timestamp: 1000, event: 1, p0: Float(42.5).bitPattern, p1: 7)
        b.pushScrollPrepare(surface: 1, node: 22, timestamp: 1050, x: 10, y: 600, width: 320, height: 900)
        return b
    }

    /// A name is optional on a custom event, and only a custom event has one.
    func testValueAndNameFollowTheTableNotTheNameFlag() throws {
        let value = try DynamicValue(any: ["k": 1] as [String: Any])
        var b = EventBatchBuilder()
        b.pushTableEvent(table: Key64(nvTableCustom), surface: 1, node: 1, timestamp: 1, event: 0, data: value.bytes)
        b.pushTableEvent(table: table, surface: 1, node: 2, timestamp: 2, event: 0, data: value.bytes)
        XCTAssertNil(b.events[0].name)
        XCTAssertEqual(b.events[0].value, value)
        XCTAssertNil(b.events[1].name)
        XCTAssertNil(b.events[1].value, "another table's bytes are not a dynamic value")
    }

    func testEveryKindReadsBack() throws {
        let events = try sample().events
        XCTAssertEqual(events.count, 13)
        XCTAssertEqual(events.map(\.record.node), Array(10...22))
        XCTAssertEqual(events[0].record.interaction, .focus)
        XCTAssertEqual([events[1].record.x, events[1].record.y], [12.5, 34.25])
        XCTAssertEqual(events[2].record.scrollEvent, .scroll)
        XCTAssertEqual([events[2].record.y, events[2].record.width, events[2].record.height], [145.5, 320, 900])
        XCTAssertEqual(events[3].text, "Typing ✍️")
        XCTAssertEqual(events[3].record.table, table)
        XCTAssertEqual(events[4].record.layoutEvent, .layout)

        XCTAssertEqual(events[5].name, "onFormSubmit")
        var action = try XCTUnwrap(try events[5].value?.reader.field("action"))
        XCTAssertEqual(try action.readStr(), "submit")
        XCTAssertEqual(events[6].name, "onRawBytes")
        XCTAssertEqual(events[6].data, [0xFF, 0x01])
        XCTAssertNil(events[6].value, "not an NvBinValue")

        XCTAssertEqual([events[7].key, events[7].code], ["Enter", "Enter"])
        XCTAssertTrue(events[7].record.flags.contains([.modMeta, .modShift]))
        XCTAssertEqual(events[7].record.keyCode, 13)
        XCTAssertEqual([events[8].key, events[8].code], ["VeryLongCustomKeyIdentifierName", "KeyCustom"], "a key over 16 bytes")
        XCTAssertTrue(events[8].record.flags.isComposing)
        XCTAssertEqual(events[9].record.flags.pointerButton, 2)
        XCTAssertTrue(events[9].record.flags.isCapture)
        XCTAssertEqual([events[10].record.deltaX, events[10].record.deltaY], [-3.5, 12])
        XCTAssertEqual([events[11].record.payloadF32(0), Float(events[11].record.p1)], [42.5, 7])
        XCTAssertEqual(events[12].record.scrollEvent, .prepare)

        // Accessors of another kind are nil, never an empty string that looks like a value.
        let press = events[1]
        XCTAssertNil(press.text)
        XCTAssertNil(press.key)
        XCTAssertNil(press.code)
        XCTAssertNil(press.name)
        XCTAssertNil(press.value)
        XCTAssertEqual(press.data, [])
    }

    func testBinaryAndFlaggedTableEventsLoseNothing() throws {
        var b = EventBatchBuilder()
        b.pushTableEvent(table: table, surface: 1, node: 30, timestamp: 1, event: 2, p0: 99, data: [0xDE, 0xAD, 0xBE, 0xEF] as [UInt8])
        b.pushTableEvent(table: table, surface: 1, node: 31, timestamp: 2, event: 2, flags: .noBubble, p0: 100)
        XCTAssertNil(b.events[0].text, "bytes that were not pushed as text")
        XCTAssertEqual(b.events[0].data, [0xDE, 0xAD, 0xBE, 0xEF])
        XCTAssertEqual(b.events[0].record.p0, 99)
        XCTAssertFalse(b.events[1].record.bubbles)
        XCTAssertEqual(b.events[1].record.p0, 100)
    }

    func testEventsOutliveTheBorrowedBatch() throws {
        var source = try sample()
        let kept = try source.withRawBatch { try EventBatchBuilder.copy(from: $0).events }
        let expected = Array(try sample().events)
        source.clear()
        source.pushBlur(surface: 9, node: 9, timestamp: 9)
        XCTAssertEqual(Array(kept), expected)
        let wire = try EventBatchBuilder.decodeWire(try sample().toWireBytes())
        XCTAssertEqual(Array(wire.events), expected)
    }

    func testEqualityIgnoresWhereBytesLie() throws {
        var a = EventBatchBuilder()
        a.pushCustom(surface: 1, node: 1, timestamp: 5, name: "x", data: [1] as [UInt8])
        var b = EventBatchBuilder()
        b.pushTableEventText(table: table, surface: 1, node: 1, timestamp: 1, event: 0, text: "padding")
        b.pushCustom(surface: 1, node: 1, timestamp: 5, name: "x", data: [1] as [UInt8])
        b.pushCustom(surface: 1, node: 1, timestamp: 5, name: "x", data: [2] as [UInt8])
        b.pushCustom(surface: 1, node: 2, timestamp: 5, name: "x", data: [1] as [UInt8])
        XCTAssertEqual(a.events[0], b.events[1])
        XCTAssertNotEqual(a.events[0], b.events[2], "other bytes")
        XCTAssertNotEqual(a.events[0], b.events[3], "another node")
    }

    func testIteratingEventsDoesNotAllocate() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let b = try sample()
        func sum() -> UInt32 {
            var nodes: UInt32 = 0
            for event in b.events { nodes &+= event.record.node }
            return nodes
        }
        let expected = sum()
        guard nv_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc_logger on this platform") }
        var same = true
        for _ in 0..<256 where sum() != expected { same = false }
        let allocations = nv_test_alloc_count_end()  // before the assertion, which allocates itself
        XCTAssertEqual(allocations, 0)
        XCTAssertTrue(same)
        XCTAssertEqual(expected, (10...22).reduce(0, +))
        #endif
    }
}

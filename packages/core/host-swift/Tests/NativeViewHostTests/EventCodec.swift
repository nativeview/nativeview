import CNvAbi
import CNvHostTestABI
import NativeViewHost
import NativeViewHostAbi
import XCTest

private func allocations(_ body: () throws -> Void) rethrows -> Int64? {
    guard nv_test_alloc_count_begin() != 0 else { return nil }
    do {
        try body()
    } catch {
        _ = nv_test_alloc_count_end()
        throw error
    }
    return nv_test_alloc_count_end()
}

final class EventCodecTests: XCTestCase {
    func testUniform64BEventBuilderAndNv0vV2RoundTrip() throws {
        var b = EventBatchBuilder(eventCapacity: 12, byteCapacity: 256)
        b.pushPress(surface: 1, node: 10, timestamp: 100, x: 12.5, y: 34.25)
        b.pushContextMenu(surface: 1, node: 11, timestamp: 101, x: -2, y: 99)
        b.pushFocus(surface: 1, node: 12, timestamp: 102)
        b.pushBlur(surface: 1, node: 12, timestamp: 103)
        // Inline UTF-8 key (<= 16 B, including multi-byte emoji) + physical code in arena.
        b.pushKeyDown(
            surface: 1, node: 13, timestamp: 104,
            key: "é🚀", code: "KeyE",
            flags: EventFlags.fromModifiers(meta: true, shift: true, repeat: true).union(.composing),
            keyCode: 69
        )
        // Exact 16-byte boundary inline key (still inline, no split).
        b.pushKeyUp(surface: 1, node: 13, timestamp: 105, key: "0123456789ABCDEF", code: "KeyA")
        // > 16 B key -> KEY_SPLIT_BYTES arena path.
        b.pushKeyDown(surface: 1, node: 13, timestamp: 106, key: "MediaTrackPreviousLongKey", code: "MediaTrackPrevious")
        // Pointer + button + capture + modifiers.
        let pFlags = EventFlags.fromModifiers(ctrl: true, alt: true).withPointerButton(2).union(.capture)
        b.pushPointer(surface: 1, node: 14, timestamp: 107, event: .pointerMove, x: 5.5, y: 6.5, pointerId: 7, flags: pFlags, buttons: 0x0005, pointerType: 2)
        b.pushWheel(surface: 1, node: 14, timestamp: 108, deltaX: -1.5, deltaY: 12.0, flags: .modShift)
        let sampleTable = Key64.of("nv.test.sample")
        b.pushEventText(table: sampleTable, surface: 1, node: 15, timestamp: 109, event: 0, text: "hello 世界")
        b.pushEventText(table: sampleTable, surface: 1, node: 15, timestamp: 110, event: 1, text: "done")
        b.pushEventText(table: sampleTable, surface: 1, node: 15, timestamp: 111, event: 3, text: "にほ")
        b.pushScroll(surface: 1, node: 16, timestamp: 112, x: 0, y: 240, contentWidth: 320, contentHeight: 1200)
        b.pushScrollSnap(surface: 1, node: 16, timestamp: 112, x: 320, y: 0, contentWidth: 960, contentHeight: 200)
        b.pushLayout(surface: 1, node: 17, timestamp: 113, x: 10, y: 20, width: 300, height: 80)
        b.pushCustom(surface: 1, node: 18, timestamp: 114, name: "my.event", data: [0x00, 0xFF, 0xFE, 0x01])
        b.pushCustom(surface: 1, node: 19, timestamp: 115, name: "close", data: [UInt8](), flags: [.noBubble, .utf8Bytes])
        b.pushScrollPrepare(surface: 1, node: 16, timestamp: 116, x: 0, y: 400, width: 320, height: 600)

        XCTAssertEqual(b.count, 18)
        let wire = b.toWireBytes()
        XCTAssertEqual(wire.count, EventWire.headerSize + 18 * 64 + b.bytes.count)
        // Verify NV0V v2 header bytes verbatim.
        XCTAssertEqual(Array(wire[0..<6]), [0x4E, 0x56, 0x30, 0x56, 0x02, 0x00])

        let decoded = try EventBatchBuilder.decodeWire(wire)
        XCTAssertEqual(decoded.toWireBytes(), wire)

        try EventBatchReader.withValidatedWire(wire) { r in
            XCTAssertEqual(r.count, 18)
            let e0 = try XCTUnwrap(r.record(at: 0))
            XCTAssertEqual(e0.interaction, .press)
            XCTAssertEqual(e0.x, 12.5)
            XCTAssertEqual(e0.y, 34.25)

            let e4 = try XCTUnwrap(r.record(at: 4))
            XCTAssertEqual(e4.interaction, .keyDown)
            XCTAssertTrue(e4.flags.contains(.inlineKeyUtf8))
            XCTAssertTrue(e4.flags.meta && e4.flags.shift && e4.flags.isRepeat && e4.flags.isComposing)
            XCTAssertEqual(e4.keyCode, 69)
            XCTAssertEqual(r.key(at: 4), "é🚀")
            XCTAssertEqual(r.code(at: 4), "KeyE")
            XCTAssertNil(r.textBytes(at: 4))
            XCTAssertEqual(r.text(at: 4), "")

            let e5 = try XCTUnwrap(r.record(at: 5))
            XCTAssertTrue(e5.flags.contains(.inlineKeyUtf8))
            XCTAssertEqual(r.key(at: 5), "0123456789ABCDEF")
            XCTAssertEqual(r.code(at: 5), "KeyA")

            let e6 = try XCTUnwrap(r.record(at: 6))
            XCTAssertTrue(e6.flags.contains(.keySplitBytes))
            XCTAssertEqual(r.key(at: 6), "MediaTrackPreviousLongKey")
            XCTAssertEqual(r.code(at: 6), "MediaTrackPrevious")

            let e7 = try XCTUnwrap(r.record(at: 7))
            XCTAssertEqual(e7.interaction, .pointerMove)
            XCTAssertEqual(e7.pointerId, 7)
            XCTAssertEqual(e7.pointerButtons, 0x0005)
            XCTAssertEqual(e7.pointerType, 2)
            XCTAssertEqual(e7.flags.pointerButton, 2)
            XCTAssertTrue(e7.flags.isCapture && e7.flags.ctrl && e7.flags.alt && e7.flags.hasPrimaryModifier)

            XCTAssertEqual(r.record(at: 9)?.table, sampleTable)
            XCTAssertEqual(r.record(at: 9)?.event, 0)
            XCTAssertEqual(r.text(at: 9), "hello 世界")
            XCTAssertEqual(r.record(at: 10)?.table, sampleTable)
            XCTAssertEqual(r.record(at: 10)?.event, 1)
            XCTAssertEqual(r.text(at: 10), "done")
            XCTAssertEqual(r.record(at: 11)?.table, sampleTable)
            XCTAssertEqual(r.record(at: 11)?.event, 3)
            XCTAssertEqual(r.text(at: 11), "にほ")

            let e12 = try XCTUnwrap(r.record(at: 12))
            XCTAssertEqual(e12.scrollEvent, .scroll)
            XCTAssertEqual(e12.y, 240)
            XCTAssertEqual(e12.height, 1200)

            let e13 = try XCTUnwrap(r.record(at: 13))
            XCTAssertEqual(e13.scrollEvent, .snap)
            XCTAssertEqual([e13.x, e13.y, e13.width, e13.height], [320, 0, 960, 200])

            let e14 = try XCTUnwrap(r.record(at: 14))
            XCTAssertEqual(e14.layoutEvent, .layout)
            XCTAssertEqual([e14.x, e14.y, e14.width, e14.height], [10, 20, 300, 80])

            let e15 = try XCTUnwrap(r.record(at: 15))
            XCTAssertTrue(e15.isCustom)
            XCTAssertTrue(e15.bubbles)
            XCTAssertEqual(r.customName(at: 15), "my.event")
            XCTAssertEqual(Array(r.customData(at: 15)), [0x00, 0xFF, 0xFE, 0x01])

            let e16 = try XCTUnwrap(r.record(at: 16))
            XCTAssertTrue(e16.isCustom)
            XCTAssertFalse(e16.bubbles)
            XCTAssertEqual(e16.flags, [.noBubble, .customNamed])
            XCTAssertEqual(r.customName(at: 16), "close")
            XCTAssertTrue(r.customData(at: 16).isEmpty)

            let e17 = try XCTUnwrap(r.record(at: 17))
            XCTAssertEqual(e17.scrollEvent, .prepare)
            XCTAssertEqual([e17.x, e17.y, e17.width, e17.height], [0, 400, 320, 600])
        }
    }

    func testRawPointerSamplesIsPrimaryAndPointerExtRoundTrip() throws {
        var b = EventBatchBuilder(eventCapacity: 4, byteCapacity: 64)
        b.pushPointer(surface: 1, node: 5, timestamp: 1, event: .pointerDown, x: 1, y: 2, pointerId: 9,
                      flags: .rawPointer, buttons: 1, pointerType: UInt8(nvPointerTypeTouch), isPrimary: true)
        b.pushPointerRaw(surface: 1, timestamp: 2, event: .pointerMove, x: 3, y: 4, pointerId: 4, buttons: 1,
                         pointerType: UInt8(nvPointerTypePen),
                         ext: PointerExt(pressure: 2, tiltX: 30, tiltY: .nan, twist: 90, width: 4, height: 6))
        b.pushPointerRaw(surface: 1, timestamp: 3, event: .pointerCancel, x: 0, y: 0, pointerId: nvPointerIdAll,
                         flags: .pointerExt)
        try EventBatchReader.withValidatedWire(b.toWireBytes()) { r in
            let down = try XCTUnwrap(r.record(at: 0))
            XCTAssertTrue(down.isPrimary && !down.isRawPointer, "a targeted event never carries RAW_POINTER")
            XCTAssertEqual(down.node, 5)
            XCTAssertEqual(down.pointerType, UInt8(nvPointerTypeTouch))
            let move = try XCTUnwrap(r.record(at: 1))
            XCTAssertTrue(move.isRawPointer && !move.isPrimary)
            XCTAssertEqual(move.node, 0)
            XCTAssertEqual(r.bytes(at: 1).count, Int(nvPointerExtSize))
            XCTAssertEqual(r.pointerExt(at: 1), PointerExt(pressure: 1, tiltX: 30, twist: 90, width: 4, height: 6))
            let cancel = try XCTUnwrap(r.record(at: 2))
            XCTAssertEqual(cancel.pointerId, nvPointerIdAll)
            XCTAssertFalse(cancel.flags.contains(.pointerExt))
            XCTAssertNil(r.pointerExt(at: 2))
        }
    }

    func testRawTrackpadSamplesRoundTripAndIngressRejectsMalformedOnes() throws {
        var b = EventBatchBuilder(eventCapacity: 4, byteCapacity: 0)
        XCTAssertTrue(b.pushMagnifyRaw(surface: 1, timestamp: 5, x: 10, y: 20, scale: 1.25, phase: nvTrackpadPhaseBegan,
                                       flags: [.modCtrl, .utf8Bytes, .pointerExt]))
        XCTAssertTrue(b.pushRotateRaw(surface: 1, timestamp: 6, x: 1, y: 2, radians: -0.5, phase: nvTrackpadPhaseEnded))
        XCTAssertFalse(b.pushMagnifyRaw(surface: 1, timestamp: 7, x: 0, y: 0, scale: 0, phase: nvTrackpadPhaseBegan))
        XCTAssertFalse(b.pushRotateRaw(surface: 1, timestamp: 7, x: .nan, y: 0, radians: 0.1, phase: nvTrackpadPhaseBegan))
        XCTAssertFalse(b.pushRotateRaw(surface: 1, timestamp: 7, x: 0, y: 0, radians: .infinity, phase: nvTrackpadPhaseBegan))
        XCTAssertFalse(b.pushRotateRaw(surface: 1, timestamp: 7, x: 0, y: 0, radians: 0.1, phase: 4))
        XCTAssertFalse(b.pushTrackpadRaw(surface: 1, timestamp: 7, event: .wheel, x: 0, y: 0, delta: 1, phase: 0))
        try EventBatchReader.withValidatedWire(b.toWireBytes()) { r in
            XCTAssertNil(r.record(at: 2))
            let m = try XCTUnwrap(r.record(at: 0))
            XCTAssertEqual(m.interaction, .magnify)
            XCTAssertEqual(m.flags, [.modCtrl, .rawPointer])
            XCTAssertEqual(m.node, 0)
            XCTAssertEqual([Float(bitPattern: m.p0), Float(bitPattern: m.p1), Float(bitPattern: m.p2)], [10, 20, 1.25])
            XCTAssertEqual([m.p3, m.p4, m.p5], [nvTrackpadPhaseBegan, 0, 0])
            let rot = try XCTUnwrap(r.record(at: 1))
            XCTAssertEqual(rot.interaction, .rotate)
            XCTAssertEqual(Float(bitPattern: rot.p2), -0.5)
            XCTAssertEqual(rot.p3, nvTrackpadPhaseEnded)
        }
        // Records the trackpad builders never produce are rejected exactly like Rust ingress.
        func push(_ b: inout EventBatchBuilder, table: UInt64, node: UInt32, event: UInt32, flags: EventFlags,
                  p0: UInt32 = 0, p2: UInt32 = 0, p3: UInt32 = 0, p4: UInt32 = 0, p5: UInt32 = 0) {
            b.pushTableEvent(table: Key64(table), surface: 1, node: node, timestamp: 1, event: event, flags: flags,
                             p0: p0, p2: p2, p3: p3, p4: p4, p5: p5)
        }
        func reject(_ want: EventValidationError, _ build: (inout EventBatchBuilder) -> Void) {
            var bad = EventBatchBuilder()
            build(&bad)
            XCTAssertThrowsError(try EventBatchBuilder.decodeWire(bad.toWireBytes())) {
                XCTAssertEqual($0 as? EventValidationError, want)
            }
        }
        let magnify = InteractionEventId.magnify.rawValue
        let one = Float(1).bitPattern
        reject(.invalidTrackpad(index: 0)) { push(&$0, table: nvTableInteraction, node: 0, event: magnify, flags: .rawPointer, p2: Float(-1).bitPattern) }
        reject(.invalidTrackpad(index: 0)) { push(&$0, table: nvTableInteraction, node: 0, event: magnify, flags: .rawPointer, p2: one, p3: 4) }
        reject(.invalidTrackpad(index: 0)) { push(&$0, table: nvTableInteraction, node: 0, event: magnify, flags: .rawPointer, p2: one, p4: 1) }
        reject(.invalidTrackpad(index: 0)) { push(&$0, table: nvTableInteraction, node: 7, event: magnify, flags: .rawPointer, p2: one) }
        reject(.invalidTrackpad(index: 0)) { push(&$0, table: nvTableInteraction, node: 0, event: magnify, flags: [.rawPointer, .targetLocalNorm], p2: one) }
        reject(.invalidGesture(index: 0)) { push(&$0, table: nvTableGesture, node: 3, event: 8, flags: []) }
        reject(.invalidGesture(index: 0)) { push(&$0, table: nvTableGesture, node: 3, event: nvGestureEventTap, flags: [], p0: 7 << nvGesturePhaseShift) }
        reject(.invalidPointer(index: 0)) { push(&$0, table: nvTableGesture, node: 3, event: nvGestureEventTap, flags: .rawPointer) }
        // Framing flags are refused on every gesture kind; each kind's payload words are checked.
        let active = nvGesturePhaseActive << nvGesturePhaseShift
        for kind in nvGestureEventTap...nvGestureEventCustom {
            var one = EventBatchBuilder()
            push(&one, table: nvTableGesture, node: 3, event: kind, flags: .modAlt, p0: active)
            XCTAssertEqual(try EventBatchBuilder.decodeWire(one.toWireBytes()).count, 1)
            // The builder strips framing bits, so they are patched into the frame's `flags` word.
            for f: EventFlags in [.utf8Bytes, .targetLocalNorm, .customNamed, .inlineKeyUtf8, .keySplitBytes] {
                var wire = one.toWireBytes()
                withUnsafeBytes(of: (EventFlags.modAlt.rawValue | f.rawValue).littleEndian) { wire.replaceSubrange(14 + 28..<14 + 32, with: $0) }
                XCTAssertThrowsError(try EventBatchBuilder.decodeWire(wire)) {
                    XCTAssertEqual($0 as? EventValidationError, .invalidGesture(index: 0), "kind \(kind) flags \(f)")
                }
            }
        }
        let nan = Float.nan.bitPattern, inf = (-Float.infinity).bitPattern
        let badWords: [(UInt32, UInt32, UInt32, UInt32)] = [
            (nvGestureEventTap, 2, 1, 5), (nvGestureEventLongPress, 500, 1, 1), (nvGestureEventPan, nan, one, 0),
            (nvGestureEventPan, one, inf, 0), (nvGestureEventSwipe, 0, inf, one), (nvGestureEventSwipe, 0, one, nan),
            (nvGestureEventPinch, one, one, nan), (nvGestureEventRotate, inf, one, one),
            (nvGestureEventStateChange, 7, 2, 0), (nvGestureEventStateChange, 1, 2 | 1 << 8, 0),
        ]
        for (kind, w3, w4, w5) in badWords {
            reject(.invalidGesture(index: 0)) { push(&$0, table: nvTableGesture, node: 3, event: kind, flags: [], p0: active, p3: w3, p4: w4, p5: w5) }
        }
        var ok = EventBatchBuilder()
        push(&ok, table: nvTableInteraction, node: 5, event: magnify, flags: [], p2: one, p3: nvTrackpadPhaseChanged)
        push(&ok, table: nvTableGesture, node: 3, event: nvGestureEventPan, flags: .modAlt, p0: active)
        push(&ok, table: nvTableGesture, node: 3, event: nvGestureEventSwipe, flags: [], p0: active, p3: nan, p4: one, p5: one)
        push(&ok, table: nvTableGesture, node: 3, event: nvGestureEventStateChange, flags: [], p0: active, p3: 1, p4: 2, p5: 9)
        push(&ok, table: nvTableGesture, node: 3, event: nvGestureEventCustom, flags: [], p0: active, p3: nan, p4: inf, p5: .max)
        XCTAssertEqual(try EventBatchBuilder.decodeWire(ok.toWireBytes()).count, 5)

        // A manual recognizer's touch sample: the touch phase in `payload[3]` bits 8..15 and its
        // contacts as `NvGestureTouch` records (Rust `valid_touches`).
        let up = 3 | nvGestureTouchUp << nvGestureTouchShift
        func touch(_ x: Float, _ type: UInt32) -> [UInt8] {
            [x.bitPattern, Float(2).bitPattern, 7, type].flatMap { w in withUnsafeBytes(of: w.littleEndian) { Array($0) } }
        }
        func sample(_ b: inout EventBatchBuilder, _ w3: UInt32, _ contacts: [UInt8]) {
            b.pushTableEvent(table: Key64(nvTableGesture), surface: 1, node: 3, timestamp: 1, event: nvGestureEventStateChange,
                             p0: active, p3: w3, p4: 3, data: contacts)
        }
        var touches = EventBatchBuilder()
        sample(&touches, up, touch(1, nvPointerTypeTouch) + touch(5, nvPointerTypePen))
        sample(&touches, up, [])
        XCTAssertEqual(try EventBatchBuilder.decodeWire(touches.toWireBytes()).count, 2)
        let bad: [(UInt32, [UInt8])] = [
            (3 | 5 << nvGestureTouchShift, []), (3 | 1 << 16, []), (up, Array(touch(1, 2).prefix(15))),
            (up, touch(.nan, 2)), (up, touch(1, 3)),
            (up, [UInt8](repeating: 0, count: Int(nvGestureMaxTouches + 1) * Int(nvGestureTouchSize))),
        ]
        for (w3, contacts) in bad {
            reject(.invalidGesture(index: 0)) { sample(&$0, w3, contacts) }
        }
    }

    func testCAbiEventBatchBridgeMatchesCFieldOffsets() throws {
        var b = EventBatchBuilder()
        b.pushKeyDown(surface: 0x0300_0002, node: 0x0500_0007, timestamp: 0x1122_3344_5566_7788,
                      key: "Enter", code: "Enter", flags: .modMeta, keyCode: 13)
        b.pushCustom(surface: 1, node: 2, timestamp: 999, name: "ev", data: [0xAB, 0xCD])

        try b.withRawBatch { batch in
            XCTAssertEqual(batch.event_count, 2)
            XCTAssertEqual(batch.bytes_len, UInt32(b.bytes.count))
            let first = try XCTUnwrap(batch.events).pointee
            // Verify C struct fields directly through ClangImporter layout!
            XCTAssertEqual(first.timestamp, 0x1122_3344_5566_7788)
            XCTAssertEqual(first.table, UInt64(NV_TABLE_INTERACTION))
            XCTAssertEqual(first.surface, 0x0300_0002)
            XCTAssertEqual(first.node, 0x0500_0007)
            XCTAssertEqual(first.event, UInt32(NV_INTERACTION_EVENT_KEY_DOWN.rawValue))
            XCTAssertEqual(first.flags, nvEventFlagModMeta | nvEventFlagInlineKeyUtf8 | nvEventFlagUtf8Bytes)
            XCTAssertEqual(first.payload.0, 13)
            XCTAssertEqual(first.payload.1, 5)
            XCTAssertEqual(first.bytes.offset, 0)
            XCTAssertEqual(first.bytes.len, 5)

            let validated = try EventBatchReader.validate(batch: batch)
            XCTAssertEqual(validated.key(at: 0), "Enter")
            XCTAssertEqual(validated.code(at: 0), "Enter")
            XCTAssertEqual(validated.customName(at: 1), "ev")
            XCTAssertEqual(Array(validated.customData(at: 1)), [0xAB, 0xCD])

            let owned = try EventBatchBuilder.copy(from: batch)
            XCTAssertEqual(owned.toWireBytes(), b.toWireBytes())
        }
    }

    func testStrictWireAndIngressRejections() throws {
        // Truncated header & bad magic & NV0V v1 rejected.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire([0x4E, 0x56, 0x45])) {
            XCTAssertEqual($0 as? EventValidationError, .truncated)
        }
        let badMagic = [UInt8](repeating: 0, count: 14)
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(badMagic)) {
            XCTAssertEqual($0 as? EventValidationError, .invalidMagic(0))
        }
        var v1: [UInt8] = [0x4E, 0x56, 0x30, 0x56, 0x01, 0x00, 0, 0, 0, 0, 0, 0, 0, 0]
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(v1)) {
            XCTAssertEqual($0 as? EventValidationError, .unsupportedVersion(1))
        }
        v1[4] = 2
        // Trailing bytes rejected.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(v1 + [0x00])) {
            XCTAssertEqual($0 as? EventValidationError, .trailingBytes(1))
        }

        // Helper to mutate one 64-byte wire record and test decode rejection.
        func makeSingleRecordWire(flags: UInt32, p0: UInt32 = 0, p1: UInt32 = 0, p2: UInt32 = 0,
                                  off: UInt32 = 0, len: UInt32 = 0, arena: [UInt8] = []) -> [UInt8] {
            var out: [UInt8] = [0x4E, 0x56, 0x30, 0x56, 0x02, 0x00, 1, 0, 0, 0]
            withUnsafeBytes(of: UInt32(arena.count).littleEndian) { out.append(contentsOf: $0) }
            var rec = [UInt8](repeating: 0, count: 64)
            rec.withUnsafeMutableBytes { buf in
                buf.storeBytes(of: flags.littleEndian, toByteOffset: 28, as: UInt32.self)
                buf.storeBytes(of: p0.littleEndian, toByteOffset: 32, as: UInt32.self)
                buf.storeBytes(of: p1.littleEndian, toByteOffset: 36, as: UInt32.self)
                buf.storeBytes(of: p2.littleEndian, toByteOffset: 40, as: UInt32.self)
                buf.storeBytes(of: off.littleEndian, toByteOffset: 56, as: UInt32.self)
                buf.storeBytes(of: len.littleEndian, toByteOffset: 60, as: UInt32.self)
            }
            out.append(contentsOf: rec)
            out.append(contentsOf: arena)
            return out
        }

        // Span out of bounds (including u32 wraparound).
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(makeSingleRecordWire(flags: 0, off: 0xFFFF_FFFF, len: 2, arena: [1, 2]))) {
            XCTAssertEqual($0 as? EventValidationError, .spanOutOfBounds(index: 0, offset: 0xFFFF_FFFF, len: 2, arenaLen: 2))
        }
        // Conflicting framing flags.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagInlineKeyUtf8 | nvEventFlagKeySplitBytes)
        )) { XCTAssertEqual($0 as? EventValidationError, .conflictingFlags(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagCustomNamed | nvEventFlagInlineKeyUtf8)
        )) { XCTAssertEqual($0 as? EventValidationError, .conflictingFlags(index: 0)) }
        // Invalid inline key length (> 16) and invalid inline UTF-8.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagInlineKeyUtf8, p1: 17)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidInlineKeyLen(index: 0, len: 17)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagInlineKeyUtf8, p1: 2, p2: 0x0000_AFC0)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidUtf8(index: 0)) }
        // Split key splitting a multi-byte UTF-8 character (`é` = [0xC3, 0xA9]).
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagKeySplitBytes | nvEventFlagUtf8Bytes, p1: 1, off: 0, len: 2, arena: [0xC3, 0xA9])
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidUtf8(index: 0)) }
        // Custom name exceeding slice and invalid UTF-8 in custom name.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagCustomNamed, p0: 5, off: 0, len: 2, arena: [0x61, 0x62])
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidCustomNameLen(index: 0, nameLen: 5, bytesLen: 2)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makeSingleRecordWire(flags: nvEventFlagCustomNamed, p0: 2, off: 0, len: 3, arena: [0xC0, 0xAF, 0x00])
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidUtf8(index: 0)) }
        // Null pointers with non-zero counts in C NvEventBatch.
        XCTAssertThrowsError(try EventBatchReader.validate(
            batch: CNvAbi.NvEventBatch(events: nil, bytes: nil, event_count: 1, bytes_len: 0)
        )) { XCTAssertEqual($0 as? EventValidationError, .nullEventsPointer) }
        XCTAssertThrowsError(try EventBatchReader.validate(
            batch: CNvAbi.NvEventBatch(events: nil, bytes: nil, event_count: 0, bytes_len: 1)
        )) { XCTAssertEqual($0 as? EventValidationError, .nullBytesPointer) }

        // SurfaceId / NodeId with index 0 and non-zero generation canonicalize to 0.
        var canonical = EventBatchBuilder()
        canonical.pushFocus(surface: 0x0700_0000, node: 0x0900_0000, timestamp: 1)
        canonical.withValidated { r in
            XCTAssertEqual(r.record(at: 0)?.surface, 0)
            XCTAssertEqual(r.record(at: 0)?.node, 0)
        }

        // `CUSTOM_NAMED | UTF8_BYTES` never leaks through `textBytes` / `text`.
        let customUtf8Wire = makeSingleRecordWire(
            flags: nvEventFlagCustomNamed | nvEventFlagUtf8Bytes,
            p0: 4, off: 0, len: 8, arena: Array("pingdata".utf8)
        )
        try EventBatchReader.withValidatedWire(customUtf8Wire) { r in
            XCTAssertNil(r.textBytes(at: 0))
            XCTAssertEqual(r.text(at: 0), "")
            XCTAssertEqual(r.customName(at: 0), "ping")
            XCTAssertEqual(Array(r.customData(at: 0)), Array("data".utf8))
        }

        // Pointer & NvPointerExt ingress validation parity with Rust.
        func makePointerWire(
            event: InteractionEventId, node: UInt32 = 1, flags: UInt32 = 0,
            p0: UInt32 = 0, p1: UInt32 = 0, p3: UInt32 = 0, p4: UInt32 = 0, p5: UInt32 = 0,
            ts: UInt64 = 100, arena: [UInt8] = []
        ) -> [UInt8] {
            var out: [UInt8] = [0x4E, 0x56, 0x30, 0x56, 0x02, 0x00, 1, 0, 0, 0]
            withUnsafeBytes(of: UInt32(arena.count).littleEndian) { out.append(contentsOf: $0) }
            var rec = [UInt8](repeating: 0, count: 64)
            rec.withUnsafeMutableBytes { buf in
                buf.storeBytes(of: ts.littleEndian, toByteOffset: 0, as: UInt64.self)
                buf.storeBytes(of: nvTableInteraction.littleEndian, toByteOffset: 8, as: UInt64.self)
                buf.storeBytes(of: UInt32(1).littleEndian, toByteOffset: 16, as: UInt32.self)
                buf.storeBytes(of: node.littleEndian, toByteOffset: 20, as: UInt32.self)
                buf.storeBytes(of: event.rawValue.littleEndian, toByteOffset: 24, as: UInt32.self)
                buf.storeBytes(of: flags.littleEndian, toByteOffset: 28, as: UInt32.self)
                buf.storeBytes(of: p0.littleEndian, toByteOffset: 32, as: UInt32.self)
                buf.storeBytes(of: p1.littleEndian, toByteOffset: 36, as: UInt32.self)
                buf.storeBytes(of: UInt32(1).littleEndian, toByteOffset: 40, as: UInt32.self)
                buf.storeBytes(of: p3.littleEndian, toByteOffset: 44, as: UInt32.self)
                buf.storeBytes(of: p4.littleEndian, toByteOffset: 48, as: UInt32.self)
                buf.storeBytes(of: p5.littleEndian, toByteOffset: 52, as: UInt32.self)
                buf.storeBytes(of: UInt32(arena.count).littleEndian, toByteOffset: 60, as: UInt32.self)
            }
            out.append(contentsOf: rec)
            out.append(contentsOf: arena)
            return out
        }
        func makeExtArena(
            _ vals: [Float], samples: [(UInt64, Float, Float, Float)] = []
        ) -> [UInt8] {
            var buf = [UInt8](repeating: 0, count: Int(nvPointerExtSize) + samples.count * Int(nvPointerSampleSize))
            buf.withUnsafeMutableBytes { raw in
                for (i, v) in vals.enumerated() { raw.storeBytes(of: v.bitPattern.littleEndian, toByteOffset: i * 4, as: UInt32.self) }
                raw.storeBytes(of: UInt32(samples.count).littleEndian, toByteOffset: 28, as: UInt32.self)
                for (i, s) in samples.enumerated() {
                    let o = Int(nvPointerExtSize) + i * Int(nvPointerSampleSize)
                    raw.storeBytes(of: s.0.littleEndian, toByteOffset: o, as: UInt64.self)
                    raw.storeBytes(of: s.1.bitPattern.littleEndian, toByteOffset: o + 8, as: UInt32.self)
                    raw.storeBytes(of: s.2.bitPattern.littleEndian, toByteOffset: o + 12, as: UInt32.self)
                    raw.storeBytes(of: s.3.bitPattern.littleEndian, toByteOffset: o + 16, as: UInt32.self)
                }
            }
            return buf
        }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .wheel, node: 0, flags: nvEventFlagRawPointer)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerDown, p3: 0x0200_0000)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerDown, p3: 3 << 16)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerDown, p0: Float.nan.bitPattern)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerDown, node: 5, flags: nvEventFlagRawPointer)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerEnter, node: 0, flags: nvEventFlagRawPointer)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointer(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt, arena: [UInt8](repeating: 0, count: 16))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt, arena: makeExtArena([1.5, 0, 0, 0, 0, 0, 0]))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt, arena: makeExtArena([0.5, 0, 0, 0, 360, 0, 0]))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt | nvEventFlagUtf8Bytes, arena: makeExtArena([0.5, 0, 0, 0, 0, 0, 0]))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt, ts: 100,
                            arena: makeExtArena([0.5, 0, 0, 0, 0, 0, 0], samples: [(50, 1, 2, 0.5), (40, 2, 3, 0.5)]))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagPointerExt, ts: 100,
                            arena: makeExtArena([0.5, 0, 0, 0, 0, 0, 0], samples: [(101, 1, 2, 0.5)]))
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidPointerExt(index: 0)) }
        let validExt = makePointerWire(
            event: .pointerMove, flags: nvEventFlagPointerExt, ts: 100,
            arena: makeExtArena([0.5, -0.5, -90, 90, 359, 4, 6], samples: [(20, 1, 2, 0.25), (80, 3, 4, 0.75)])
        )
        try EventBatchReader.withValidatedWire(validExt) { r in
            XCTAssertEqual(r.pointerExt(at: 0)?.pressure, 0.5)
        }
        // TARGET_LOCAL_NORM: non-finite payload[4]/[5] and conflict with INLINE_KEY_UTF8 rejected.
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagTargetLocalNorm, p4: Float.nan.bitPattern)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidTargetLocalNorm(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagTargetLocalNorm, p5: Float.infinity.bitPattern)
        )) { XCTAssertEqual($0 as? EventValidationError, .invalidTargetLocalNorm(index: 0)) }
        XCTAssertThrowsError(try EventBatchBuilder.decodeWire(
            makePointerWire(event: .pointerMove, flags: nvEventFlagTargetLocalNorm | nvEventFlagInlineKeyUtf8)
        )) { XCTAssertEqual($0 as? EventValidationError, .conflictingFlags(index: 0)) }
    }

    func testWarmEventBuildWireAndValidateDoNotAllocate() throws {
        #if DEBUG
        try XCTSkipIf(true, "allocation counts are only meaningful in optimized builds (swift test -c release)")
        #endif
        var builder = EventBatchBuilder(eventCapacity: 8, byteCapacity: 256)
        var wire: [UInt8] = []
        wire.reserveCapacity(1024)
        let customPayload: [UInt8] = [0x01, 0x02, 0x03, 0x04]
        var checksum: UInt64 = 0

        func runRound() throws {
            builder.clear()
            builder.pushPress(surface: 1, node: 2, timestamp: 10, x: 1, y: 2)
            builder.pushKeyDown(surface: 1, node: 2, timestamp: 11, key: "Enter", code: "Enter", flags: .modMeta, keyCode: 13)
            builder.pushEventText(table: Key64.of("nv.test.sample"), surface: 1, node: 3, timestamp: 12, event: 0, text: "steady é")
            builder.pushScroll(surface: 1, node: 4, timestamp: 13, x: 0, y: 50, contentWidth: 320, contentHeight: 900)
            builder.pushCustom(surface: 1, node: 5, timestamp: 14, name: "ping", data: customPayload)
            wire.removeAll(keepingCapacity: true)
            try builder.tryEncodeWire(into: &wire)
            try EventBatchReader.withValidatedWire(wire) { r in
                checksum &+= UInt64(r.count) &+ UInt64(r.keyBytes(at: 1)?.count ?? 0) &+ UInt64(r.customData(at: 4).count)
            }
            try builder.withRawBatch { batch in
                let r = try EventBatchReader.validate(batch: batch)
                checksum &+= UInt64(r.record(at: 0)?.timestamp ?? 0)
            }
        }

        try runRound()
        try runRound()
        let count = try XCTUnwrap(try allocations {
            for _ in 0..<200 { try runRound() }
        })
        XCTAssertGreaterThan(checksum, 0)
        XCTAssertEqual(count, 0, "warm EventBatchBuilder / NV0V v2 / C NvEventBatch path allocated \(count) times")
    }

    func testTableEventAndTableEventTextRoundTrip() throws {
        let modKey = Key64.of("nv.test.media")
        var b = EventBatchBuilder()
        // Raw binary table event: internal framing flags stripped, 6 payload words + bytes preserved.
        b.pushTableEvent(
            table: modKey, surface: 2, node: 42, timestamp: 1234, event: 3,
            flags: [.modShift, .utf8Bytes, .customNamed],
            p0: 11, p1: 22, p2: 33, p3: 44, p4: 55, p5: 66,
            data: [UInt8(0x01), 0xFF, 0xFE]
        )
        // UTF-8 text table event: UTF8_BYTES set, NO_BUBBLE preserved, 6 words + UTF-8 text preserved.
        b.pushTableEventText(
            table: modKey, surface: 2, node: 43, timestamp: 1235, event: 4,
            flags: [.noBubble, .modCtrl, .customNamed],
            p0: 101, p1: 202, p2: 303, p3: 404, p4: 505, p5: 606,
            text: "status: café 🚀"
        )
        // Empty-string UTF-8 text table event: UTF8_BYTES set, bytesLen == 0, text == "".
        b.pushTableEventText(
            table: modKey, surface: 2, node: 44, timestamp: 1236, event: 5,
            flags: .modAlt,
            p0: 1, p1: 2, p2: 3, p3: 4, p4: 5, p5: 6,
            text: ""
        )
        // Non-contiguous Collection exercises the `withContiguousStorageIfAvailable == nil` fallback.
        struct NonContiguousBytes: Collection {
            let items: [UInt8]
            var startIndex: Int { 0 }
            var endIndex: Int { items.count }
            func index(after i: Int) -> Int { i + 1 }
            subscript(position: Int) -> UInt8 { items[position] }
        }
        b.pushTableEvent(
            table: modKey, surface: 2, node: 45, timestamp: 1237, event: 6,
            flags: .modMeta,
            p0: 7, p1: 8, p2: 9, p3: 10, p4: 11, p5: 12,
            data: NonContiguousBytes(items: [0xDE, 0xAD, 0xBE, 0xEF])
        )

        let wire = b.toWireBytes()
        try EventBatchReader.withValidatedWire(wire) { r in
            XCTAssertEqual(r.count, 4)
            let e0 = try XCTUnwrap(r.record(at: 0))
            XCTAssertEqual(e0.table, modKey)
            XCTAssertEqual(e0.event, 3)
            XCTAssertEqual(e0.flags, .modShift)
            XCTAssertEqual([e0.p0, e0.p1, e0.p2, e0.p3, e0.p4, e0.p5], [11, 22, 33, 44, 55, 66])
            XCTAssertEqual(Array(r.bytes(at: 0)), [0x01, 0xFF, 0xFE])
            XCTAssertNil(r.textBytes(at: 0))

            let e1 = try XCTUnwrap(r.record(at: 1))
            XCTAssertEqual(e1.table, modKey)
            XCTAssertEqual(e1.event, 4)
            XCTAssertEqual(e1.flags, [.noBubble, .modCtrl, .utf8Bytes])
            XCTAssertEqual([e1.p0, e1.p1, e1.p2, e1.p3, e1.p4, e1.p5], [101, 202, 303, 404, 505, 606])
            XCTAssertEqual(r.text(at: 1), "status: café 🚀")

            let e2 = try XCTUnwrap(r.record(at: 2))
            XCTAssertEqual(e2.table, modKey)
            XCTAssertEqual(e2.event, 5)
            XCTAssertEqual(e2.flags, [.modAlt, .utf8Bytes])
            XCTAssertEqual(e2.bytesLen, 0)
            XCTAssertEqual([e2.p0, e2.p1, e2.p2, e2.p3, e2.p4, e2.p5], [1, 2, 3, 4, 5, 6])
            XCTAssertEqual(r.textBytes(at: 2)?.count, 0)
            XCTAssertEqual(r.text(at: 2), "")

            let e3 = try XCTUnwrap(r.record(at: 3))
            XCTAssertEqual(e3.table, modKey)
            XCTAssertEqual(e3.event, 6)
            XCTAssertEqual(e3.flags, .modMeta)
            XCTAssertEqual([e3.p0, e3.p1, e3.p2, e3.p3, e3.p4, e3.p5], [7, 8, 9, 10, 11, 12])
            XCTAssertEqual(Array(r.bytes(at: 3)), [0xDE, 0xAD, 0xBE, 0xEF])
        }
    }

    func testPasteAndVisibilityWireParity() throws {
        var b = EventBatchBuilder(eventCapacity: 4, byteCapacity: 128)
        b.pushPaste(
            surface: 1, node: 5, timestamp: 77,
            text: "hi", html: "<b>x</b>",
            files: [PasteFileInput(name: "a.png", mime: "image/png", bytes: [0x89, 0x50, 0x4E, 0x47])],
            flags: [.modCtrl, .utf8Bytes]
        )
        b.pushPaste(surface: 1, node: 5, timestamp: 78, text: "", truncated: true)
        b.pushVisibility(surface: 1, node: 6, timestamp: 79, visible: true, ratio: 0.5, width: 100, height: 50, initial: true)
        let expected: [UInt8] = [
            0x54, 0x53, 0x41, 0x50, 2, 0, 0, 0, 8, 0, 0, 0, 1, 0, 0, 0,
            0x68, 0x69, 0x3C, 0x62, 0x3E, 0x78, 0x3C, 0x2F, 0x62, 0x3E,
            5, 0, 0, 0, 9, 0, 0, 0, 4, 0, 0, 0,
            0x61, 0x2E, 0x70, 0x6E, 0x67, 0x69, 0x6D, 0x61, 0x67, 0x65, 0x2F, 0x70, 0x6E, 0x67,
            0x89, 0x50, 0x4E, 0x47,
        ]
        try EventBatchReader.withValidatedWire(b.toWireBytes()) { r in
            XCTAssertEqual(r.count, 3)
            let e0 = try XCTUnwrap(r.record(at: 0))
            XCTAssertEqual(e0.interaction, .paste)
            XCTAssertEqual(e0.flags, .modCtrl)
            XCTAssertEqual([e0.p0, e0.p1, e0.p2, e0.p3], [nvPasteFlagHasText | nvPasteFlagHasHtml | nvPasteFlagHasFiles, 1, 2, 8])
            XCTAssertEqual(Array(r.bytes(at: 0)), expected)
            let e1 = try XCTUnwrap(r.record(at: 1))
            XCTAssertEqual(e1.p0, nvPasteFlagHasText | nvPasteFlagTruncated)
            XCTAssertEqual(r.bytes(at: 1).count, 0)
            let e2 = try XCTUnwrap(r.record(at: 2))
            XCTAssertEqual(e2.layoutEvent, .visibility)
            XCTAssertEqual(e2.p0, nvVisibilityFlagVisible | nvVisibilityFlagInitial)
            XCTAssertEqual(e2.payloadF32(1), 0.5)
        }
        // Ingress rejects malformed Paste (non-empty zero-payload, bad UTF-8) and Visibility (NaN ratio).
        var bad = EventBatchBuilder(); bad.pushTableEvent(table: Key64(nvTableInteraction), surface: 1, node: 5, timestamp: 1, event: InteractionEventId.paste.rawValue, p0: nvPasteFlagHasText, data: [UInt8]([0x54, 0x53, 0x41, 0x50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
        XCTAssertThrowsError(try EventBatchReader.withValidatedWire(bad.toWireBytes()) { _ in }) { XCTAssertEqual($0 as? EventValidationError, .invalidPaste(index: 0)) }
        var badVis = EventBatchBuilder(); badVis.pushTableEvent(table: Key64(nvTableLayout), surface: 1, node: 6, timestamp: 1, event: LayoutEventId.visibility.rawValue, p0: nvVisibilityFlagVisible, p1: Float.nan.bitPattern)
        XCTAssertThrowsError(try EventBatchReader.withValidatedWire(badVis.toWireBytes()) { _ in }) { XCTAssertEqual($0 as? EventValidationError, .invalidVisibility(index: 0)) }
    }
}

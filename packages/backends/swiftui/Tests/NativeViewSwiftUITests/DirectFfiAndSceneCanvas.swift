import CNvAbi
import Foundation
import NativeViewHost
import NativeViewHostAbi
import NativeViewSwiftUI
import SwiftUI
import XCTest

#if canImport(AppKit)
import AppKit
#endif

private func readSliceString(_ slice: NvStrSlice) -> String {
    guard let ptr = slice.ptr, slice.len > 0 else { return "" }
    return String(bytes: UnsafeBufferPointer(start: ptr, count: slice.len), encoding: .utf8) ?? ""
}

private func readDirectValue(_ value: NvValue) -> NvBinValue {
    switch value.tag {
    case UInt32(NV_VAL_NULL.rawValue):
        return .null
    case UInt32(NV_VAL_BOOL.rawValue):
        return .bool(value.data.bool_val != 0)
    case UInt32(NV_VAL_I64.rawValue):
        return .int64(value.data.i64_val)
    case UInt32(NV_VAL_F64.rawValue):
        return .float64(value.data.f64_val)
    case UInt32(NV_VAL_STR.rawValue):
        return .string(readSliceString(value.data.str_val))
    case UInt32(NV_VAL_BYTES.rawValue):
        let b = value.data.bytes_val
        guard let ptr = b.ptr, b.len > 0 else { return .bytes(Data()) }
        return .bytes(Data(bytes: ptr, count: b.len))
    case UInt32(NV_VAL_ARRAY.rawValue):
        let arr = value.data.array_val
        guard let ptr = arr.ptr, arr.len > 0 else { return .array([]) }
        return .array((0 ..< arr.len).map { readDirectValue(ptr[$0]) })
    case UInt32(NV_VAL_MAP.rawValue):
        let m = value.data.map_val
        guard let ptr = m.ptr, m.len > 0 else { return .map([]) }
        return .map((0 ..< m.len).map { (readSliceString(ptr[$0].key), readDirectValue(ptr[$0].value)) })
    default:
        return .null
    }
}

private enum SampleQuality: UInt32, Equatable {
    case auto = 0
    case uhd4k = 11
}

private struct SampleNestedMeta: Equatable, NvDirectEncodable {
    var tag: String
    var version: Int32

    var directPropCount: Int { 2 }

    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        builder.write("tag", tag)
        builder.write("version", version)
    }
}

private struct SampleTypedProps: Equatable, NvDirectEncodable {
    var title: String
    var count: Int64
    var ratio: Double
    var muted: Bool
    var quality: SampleQuality
    var optionalNote: String?
    var payload: [UInt8]
    var meta: SampleNestedMeta

    var directPropCount: Int { 8 }

    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        builder.write("title", title)
        builder.write("count", count)
        builder.write("ratio", ratio)
        builder.write("muted", muted)
        builder.write("quality", enum: quality)
        builder.write("optional_note", optionalNote)
        builder.write("payload", payload)
        try builder.write("meta", nested: meta)
    }
}

private struct EmptyTypedProps: Equatable, NvDirectEncodable {
    var directPropCount: Int { 0 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {}
}

final class NvDirectFfiAndSceneCanvasTests: XCTestCase {
    func testZeroJsonSerializationAnywhereInNvSwiftUISources() throws {
        let testsDir = URL(fileURLWithPath: #filePath)
            .deletingLastPathComponent() // NativeViewSwiftUITests
            .deletingLastPathComponent() // Tests
            .deletingLastPathComponent() // swiftui-kit
        let sourcesDir = testsDir.appendingPathComponent("Sources/NativeViewSwiftUI")

        let files = (FileManager.default.enumerator(
            at: sourcesDir,
            includingPropertiesForKeys: nil
        )?.compactMap { $0 as? URL } ?? []).filter { $0.pathExtension == "swift" }

        XCTAssertFalse(files.isEmpty, "Expected Swift source files under Sources/NativeViewSwiftUI")
        for file in files {
            let content = try String(contentsOf: file, encoding: .utf8)
            XCTAssertFalse(
                content.contains("JSONSerialization"),
                "\(file.lastPathComponent) must not use JSONSerialization"
            )
            XCTAssertFalse(
                content.contains("JSONDecoder"),
                "\(file.lastPathComponent) must not use JSONDecoder"
            )
            XCTAssertFalse(
                content.contains("JSONEncoder"),
                "\(file.lastPathComponent) must not use JSONEncoder"
            )
        }
    }

    func testDirectPropsWriterRoundtripsAllValueTypesIncludingNestedAndLargeOverflow() throws {
        let rawBlob = Data([0xDE, 0xAD, 0xBE, 0xEF, 0x01])
        let bigText = String(repeating: "SwiftUI-ZeroJSON-🚀-", count: 350) // > 4 KiB forces heap chunk

        let props: [String: Any] = [
            "nullVal": NSNull(),
            "boolTrue": true,
            "boolFalse": false,
            "nsBool": NSNumber(value: true),
            "nsInt": NSNumber(value: 1),
            "intVal": -9_007_199_254_740_991 as Int64,
            "doubleVal": 3.141592653589793,
            "stringVal": "Hello 🚀 NV",
            "bytesVal": rawBlob,
            "bigVal": bigText,
            "nestedArr": [
                10,
                true,
                "item",
                ["innerKey": "innerVal", "innerNums": [1.5, 2.5]],
            ] as [Any],
            "nestedMap": [
                "flag": false,
                "payload": Data([9, 8, 7]),
            ] as [String: Any],
        ]

        let captured: NvBinValue = try NvDirectPropsWriter.withProps(props) { ptr, count in
            XCTAssertNotNil(ptr)
            XCTAssertEqual(count, 12)
            let entries = (0 ..< Int(count)).map { idx in
                (readSliceString(ptr![idx].key), readDirectValue(ptr![idx].value))
            }
            return .map(entries)
        }

        let expected = NvBinValue.map([
            ("bigVal", .string(bigText)),
            ("boolFalse", .bool(false)),
            ("boolTrue", .bool(true)),
            ("bytesVal", .bytes(rawBlob)),
            ("doubleVal", .float64(3.141592653589793)),
            ("intVal", .int64(-9_007_199_254_740_991)),
            (
                "nestedArr",
                .array([
                    .int64(10),
                    .bool(true),
                    .string("item"),
                    .map([
                        ("innerKey", .string("innerVal")),
                        ("innerNums", .array([.float64(1.5), .float64(2.5)])),
                    ]),
                ])
            ),
            (
                "nestedMap",
                .map([
                    ("flag", .bool(false)),
                    ("payload", .bytes(Data([9, 8, 7]))),
                ])
            ),
            ("nsBool", .bool(true)),
            ("nsInt", .int64(1)),
            ("nullVal", .null),
            ("stringVal", .string("Hello 🚀 NV")),
        ])
        XCTAssertEqual(captured, expected)

        // Empty map passes nil pointer and count 0.
        try NvDirectPropsWriter.withProps([:]) { ptr, count in
            XCTAssertNil(ptr)
            XCTAssertEqual(count, 0)
        }

        // Depth > 64 is rejected cleanly.
        var deep = NvBinValue.null
        for _ in 0 ... NativeViewSwiftUI.nvBinValueMaxDepth {
            deep = .array([deep])
        }
        XCTAssertThrowsError(try NvDirectPropsWriter.withEntries([("deep", deep)]) { _, _ in }) { err in
            XCTAssertEqual(err as? NvDirectFfiError, .maxDepthExceeded)
        }
    }

    func testEventBatchRoundtripsAllEventKindsAndPayloads() throws {
        let customBin = try NvBinValue.map([
            ("action", .string("submit")),
            ("items", .array([.int64(1), .int64(2)])),
        ]).encode()

        let sampleTable = Key64.of("nv.test.modular_table")
        let batch: [NativeViewSwiftUI.NvEvent] = [
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 10, timestampUs: 100, kind: .focus, payload: .empty),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 11, timestampUs: 200, kind: .press, payload: .point(x: 12.5, y: 34.25)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 12, timestampUs: 300, kind: .scroll,
                                payload: .scroll(x: 0, y: 145.5, contentWidth: 320, contentHeight: 900)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 13, timestampUs: 400, kind: .tableEvent,
                                payload: .tableText(table: sampleTable, event: 0, text: "Typing ✍️")),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 14, timestampUs: 500, kind: .layout,
                                payload: .layout(x: 4, y: 8, width: 200, height: 100)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 15, timestampUs: 600, kind: .custom,
                                name: "onFormSubmit", payload: .binValue(customBin)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 16, timestampUs: 700, kind: .custom,
                                name: "onRawBytes", payload: .binValue(Data([0xFF, 0x01]))),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 17, timestampUs: 800, kind: .keyDown,
                                payload: .key(key: "Enter", code: "Enter", modifiers: 0x05, keyCode: 13, isComposing: false)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 18, timestampUs: 850, kind: .keyUp,
                                payload: .key(key: "VeryLongCustomKeyIdentifierName", code: "KeyCustom", modifiers: 0x02, keyCode: 99, isComposing: true)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 19, timestampUs: 900, kind: .pointerDown,
                                payload: .pointer(x: 10, y: 20, modifiers: 0x04, flags: 0x0A)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 20, timestampUs: 950, kind: .wheel,
                                payload: .wheel(deltaX: -3.5, deltaY: 12.0, modifiers: 0x01)),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 21, timestampUs: 1000, kind: .tableEvent,
                                payload: .tableText(table: sampleTable, event: 3, text: "日本語")),
            NativeViewSwiftUI.NvEvent(surfaceId: 1, nodeId: 22, timestampUs: 1050, kind: .tableEvent,
                                payload: .tableWords(table: sampleTable, event: 1, p0: Float(42.5).bitPattern, p1: 7)),
        ]

        let builder = EventBatchBuilder(events: batch)
        try builder.withRawBatch { cBatch in
            XCTAssertEqual(cBatch.event_count, UInt32(batch.count))
            let ptr = try XCTUnwrap(cBatch.events)

            XCTAssertEqual(ptr[0].table, nvTableInteraction)
            XCTAssertEqual(ptr[0].event, InteractionEventId.focus.rawValue)

            XCTAssertEqual(ptr[1].table, nvTableInteraction)
            XCTAssertEqual(ptr[1].event, InteractionEventId.press.rawValue)
            XCTAssertEqual(Float(bitPattern: ptr[1].payload.0), 12.5)
            XCTAssertEqual(Float(bitPattern: ptr[1].payload.1), 34.25)

            XCTAssertEqual(ptr[2].table, nvTableScroll)
            XCTAssertEqual(Float(bitPattern: ptr[2].payload.1), 145.5)
            XCTAssertEqual(Float(bitPattern: ptr[2].payload.2), 320)
            XCTAssertEqual(Float(bitPattern: ptr[2].payload.3), 900)

            XCTAssertEqual(ptr[3].table, sampleTable.value)
            XCTAssertEqual(ptr[3].event, 0)

            XCTAssertEqual(ptr[4].table, nvTableLayout)
            XCTAssertEqual(Float(bitPattern: ptr[4].payload.0), 4)
            XCTAssertEqual(Float(bitPattern: ptr[4].payload.1), 8)
            XCTAssertEqual(Float(bitPattern: ptr[4].payload.2), 200)
            XCTAssertEqual(Float(bitPattern: ptr[4].payload.3), 100)

            XCTAssertEqual(ptr[5].table, nvTableCustom)
            XCTAssertEqual(ptr[6].table, nvTableCustom)

            let reader = try EventBatchReader.validate(batch: cBatch)
            XCTAssertEqual(reader.decodeEvents(), batch)
        }

        // NV0V v2 wire format round-trip via `EventBatchBuilder.toWireBytes()` + `EventBatchReader.withValidatedWire`.
        let wire = builder.toWireBytes()
        let decodedWire = try EventBatchReader.withValidatedWire(wire) { $0.decodeEvents() }
        XCTAssertEqual(decodedWire, batch)

        // Non-UTF8 binary table event or flagged table event must NOT silently lose bytes/flags into `.tableWords`.
        var rawBinary = EventBatchBuilder()
        let rawPayload: [UInt8] = [0xDE, 0xAD, 0xBE, 0xEF]
        rawPayload.withUnsafeBytes { buf in
            rawBinary.pushTableEvent(table: sampleTable, surface: 1, node: 30, timestamp: 1100, event: 2, p0: 99, data: buf)
        }
        rawBinary.pushTableEvent(table: sampleTable, surface: 1, node: 31, timestamp: 1101, event: 2, flags: .noBubble, p0: 100)
        try rawBinary.withRawBatch { cBatch in
            let reader = try EventBatchReader.validate(batch: cBatch)
            XCTAssertNil(reader.decodeEvent(at: 0), "binary table event with non-UTF8 bytes must not silently decode as .tableWords")
            XCTAssertNil(reader.decodeEvent(at: 1), "flagged table event must not silently drop flags into .tableWords")
        }
    }

}

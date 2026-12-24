import CNvAbi
import CNvHostTestABI
import Foundation
import NativeViewHost
import NativeViewHostAbi
import XCTest

private enum Quality: UInt32, NvDirectValue {
    case auto = 0, uhd4k = 11
}

private struct Meta: NvDirectEncodable {
    var tag: String
    var version: Int32

    var directPropCount: Int { 2 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        try builder.write("tag", tag)
        try builder.write("version", version)
    }
}

private struct Props: NvDirectEncodable {
    var title = "t"
    var count: Int64 = -1
    var big: UInt64 = .max
    var ratio = 0.5
    var small: Float = 1.5
    var muted = true
    var quality = Quality.uhd4k
    var note: String?
    var blob: [UInt8] = [1, 2]
    var data = Data([3])
    var meta = Meta(tag: "m", version: 2)
    var metas = [Meta(tag: "a", version: 1), Meta(tag: "b", version: 2)]
    var numbers: [Int32?] = [1, nil]
    var none: [String] = []
    var value = DynamicValue()

    var directPropCount: Int { 15 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        try builder.write("title", title)
        try builder.write("count", count)
        try builder.write("big", big)
        try builder.write("ratio", ratio)
        try builder.write("small", small)
        try builder.write("muted", muted)
        try builder.write("quality", quality)
        try builder.write("note", note)
        try builder.write("blob", blob)
        try builder.write("data", data)
        try builder.write("meta", meta)
        try builder.write("metas", metas)
        try builder.write("numbers", numbers)
        try builder.write("none", none)
        try builder.write("value", value)
    }
}

private struct Scalars: NvDirectEncodable {
    var title: String
    var directPropCount: Int { 3 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {
        try builder.write("title", title)
        try builder.write("count", 3)
        try builder.write("on", true)
    }
}

private struct Empty: NvDirectEncodable {
    var directPropCount: Int { 0 }
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws {}
}

/// `NvDirectEncodable` props as the C entries `set_props` receives.
final class DirectPropsTests: XCTestCase {
    /// `entries` as a dynamic map, the way the runtime reads them.
    private func dynamic(_ entries: UnsafeBufferPointer<NvMapEntry>) throws -> DynamicValue {
        try DynamicValue(bytes: reencoded(NvValueTree().map(entries)))
    }

    func testEveryValueKind() throws {
        var props = Props()
        props.value = try DynamicValue(any: ["k": [1, "two"] as [Any]])
        let got = try props.withDirectEntries { entries in
            XCTAssertEqual(entries.count, 15)
            return try dynamic(entries)
        }
        let expected = try DynamicValue(encoding: { w in
            let m = w.beginMap(15)
            func meta(_ tag: String, _ version: Int64) throws {
                let e = w.beginMap(2)
                try w.writeMapKey("tag")
                try w.writeStr(tag)
                try w.writeMapKey("version")
                w.writeI64(version)
                try w.end(e)
            }
            try w.writeMapKey("title")
            try w.writeStr("t")
            try w.writeMapKey("count")
            w.writeI64(-1)
            try w.writeMapKey("big")
            w.writeI64(-1)
            try w.writeMapKey("ratio")
            w.writeF64(0.5)
            try w.writeMapKey("small")
            w.writeF64(1.5)
            try w.writeMapKey("muted")
            w.writeBool(true)
            try w.writeMapKey("quality")
            w.writeI64(11)
            try w.writeMapKey("note")
            w.writeNull()
            try w.writeMapKey("blob")
            try w.writeBytes([1, 2])
            try w.writeMapKey("data")
            try w.writeBytes([3])
            try w.writeMapKey("meta")
            try meta("m", 2)
            try w.writeMapKey("metas")
            let metas = w.beginArray(2)
            try meta("a", 1)
            try meta("b", 2)
            try w.end(metas)
            try w.writeMapKey("numbers")
            let numbers = w.beginArray(2)
            w.writeI64(1)
            w.writeNull()
            try w.end(numbers)
            try w.writeMapKey("none")
            try w.end(w.beginArray(0))
            try w.writeMapKey("value")
            w.raw(props.value.bytes)
            try w.end(m)
        })
        XCTAssertEqual(got, expected)
    }

    func testPropsLargerThanTheStackSlab() throws {
        let big = String(repeating: "SwiftUI-🚀-", count: 1000)
        try Scalars(title: big).withDirectEntries { entries in
            var title = try XCTUnwrap(try dynamic(entries).reader.field("title"))
            XCTAssertEqual(try title.readStr(), big)
        }
    }

    func testNoPropsAreANullArray() throws {
        try Empty().withDirectEntries {
            XCTAssertNil($0.baseAddress)
            XCTAssertEqual($0.count, 0)
        }
    }

    func testBorrowedDynamicValuesPointIntoTheirOwnBytes() throws {
        let value = try DynamicValue(any: ["title": "a string long enough to need its own storage"])
        try NvValueTree.withScratch { tree in
            try tree.withBorrowed(value) { root in
                XCTAssertEqual(try reencoded(root), value.bytes)
                let string = root.data.map_val.ptr[0].value.data.str_val
                try value.bytes.withUnsafeBufferPointer { bytes in
                    let base = try XCTUnwrap(bytes.baseAddress)
                    let at = try XCTUnwrap(string.ptr) - base
                    XCTAssertTrue((0..<bytes.count).contains(at), "the string must not be copied")
                }
            }
        }
    }

    func testStackSlabThenChunksKeepEveryPointerValid() throws {
        let runs = (0..<400).map { String(repeating: "\($0 % 10)", count: 40) }
        try NvValueTree.withScratch { tree in
            let values = runs.map { tree.string($0) }
            let oversized = tree.string(String(repeating: "x", count: 2 << 20))
            let after = tree.string("after")
            for (value, run) in zip(values, runs) {
                XCTAssertEqual(try reencoded(value), try reencoded(NvValueTree().string(run)))
            }
            XCTAssertEqual(oversized.data.str_val.len, 2 << 20)
            XCTAssertEqual(String(decoding: UnsafeBufferPointer(start: after.data.str_val.ptr, count: 5), as: UTF8.self), "after")
        }
    }

    func testPropsAllocateOnlyTheirTree() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let props = Scalars(title: "a title longer than fifteen bytes")
        let value = try DynamicValue(any: ["title": props.title, "count": 3, "on": true] as [String: Any])
        func perCall(_ body: () throws -> Void) throws -> Double {
            for _ in 0..<8 { try body() }
            guard nv_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc_logger on this platform") }
            for _ in 0..<64 { try body() }
            return Double(nv_test_alloc_count_end()) / 64
        }
        var seen = 0
        // The tree object; its slab is stack memory or, where the stack is too small, one more block.
        XCTAssertLessThanOrEqual(try perCall { try props.withDirectEntries { seen += $0.count } }, 2)
        XCTAssertLessThanOrEqual(
            try perCall { try NvValueTree.withScratch { t in try t.withBorrowed(value) { seen += $0.data.map_val.len } } }, 2)
        XCTAssertEqual(seen, 72 * 6)
        #endif
    }
}

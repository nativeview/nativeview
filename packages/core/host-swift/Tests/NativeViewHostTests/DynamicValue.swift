import CNvHostTestABI
import Foundation
import NativeViewHost
import XCTest

private struct Unencodable {}

private func encoded(_ build: (inout BinWriter) throws -> Void) throws -> [UInt8] {
    var w = BinWriter()
    try build(&w)
    return w.bytes
}

/// `BinWriter.writeAny` (the one conversion of untyped props), `DynamicValue`, and `BinReader.field`.
final class DynamicValueTests: XCTestCase {
    func testAnyScalarsKeepTheirType() throws {
        let cases: [(String, Any, (inout BinWriter) throws -> Void)] = [
            ("true", true, { $0.writeBool(true) }),
            ("Int 1 is no Bool", 1, { $0.writeI64(1) }),
            ("Int8", Int8(-3), { $0.writeI64(-3) }),
            ("Int16", Int16(-300), { $0.writeI64(-300) }),
            ("Int64.min", Int64.min, { $0.writeI64(.min) }),
            ("UInt32.max", UInt32.max, { $0.writeI64(4_294_967_295) }),
            ("UInt64.max keeps its bits", UInt64.max, { $0.writeI64(-1) }),
            ("UInt over Int64.max keeps its bits", UInt(1) << 63, { $0.writeI64(.min) }),
            ("Float", Float(1.5), { $0.writeF64(1.5) }),
            ("CGFloat", CGFloat(2.25), { $0.writeF64(2.25) }),
            ("Double", 3.141592653589793, { $0.writeF64(3.141592653589793) }),
            ("NSNumber bool", NSNumber(value: true), { $0.writeBool(true) }),
            ("NSNumber 1 is no Bool", NSNumber(value: 1), { $0.writeI64(1) }),
            ("NSNumber 0 is no Bool", NSNumber(value: 0), { $0.writeI64(0) }),
            ("NSNumber float", NSNumber(value: Float(0.5)), { $0.writeF64(0.5) }),
            ("NSNumber double", NSNumber(value: 2.0), { $0.writeF64(2) }),
            ("String", "Hello 🚀 NV", { try $0.writeStr("Hello 🚀 NV") }),
            ("NSString", NSString("ns"), { try $0.writeStr("ns") }),
            ("Data", Data([0xDE, 0xAD]), { try $0.writeBytes([0xDE, 0xAD]) }),
            ("empty Data", Data(), { try $0.writeBytes([UInt8]()) }),
            ("NSNull", NSNull(), { $0.writeNull() }),
            ("nil", Int?.none as Any, { $0.writeNull() }),
            ("nil struct", Unencodable?.none as Any, { $0.writeNull() }),
            ("some", Int?.some(7) as Any, { $0.writeI64(7) }),
            ("some Bool", Bool?.some(true) as Any, { $0.writeBool(true) }),
            ("nil in an optional", Int??.some(nil) as Any, { $0.writeNull() }),
            ("some in two optionals", Bool??.some(.some(false)) as Any, { $0.writeBool(false) }),
            ("[UInt8] is bytes", [1, 2] as [UInt8], { try $0.writeBytes([1, 2]) }),
            ("empty [UInt8] is bytes", [UInt8](), { try $0.writeBytes([UInt8]()) }),
            ("NaN", Double.nan, { $0.writeF64(.nan) }),
            ("-inf", -Double.infinity, { $0.writeF64(-.infinity) }),
            ("-0.0 keeps its sign", -0.0, { $0.writeF64(-0.0) }),
            ("NSNumber UInt64.max keeps its bits", NSNumber(value: UInt64.max), { $0.writeI64(-1) }),
            ("DynamicValue", try DynamicValue(encoding: { try $0.writeStr("in") }), { try $0.writeStr("in") }),
        ]
        for (name, value, expected) in cases {
            XCTAssertEqual(try DynamicValue(any: value).bytes, try encoded(expected), name)
        }
    }

    func testAnyContainersNestAndSortTheirKeys() throws {
        let props: [String: Any] = [
            "z": [10, true, "item", ["k": [1.5, 2.5]]] as [Any],
            "a": ["flag": false, "blob": Data([9])] as [String: Any],
            "m": [Int](),
            "e": [String: Int](),
        ]
        let expected = try encoded { w in
            let root = w.beginMap(4)
            try w.writeMapKey("a")
            let a = w.beginMap(2)
            try w.writeMapKey("blob")
            try w.writeBytes([9])
            try w.writeMapKey("flag")
            w.writeBool(false)
            try w.end(a)
            try w.writeMapKey("e")
            try w.end(w.beginMap(0))
            try w.writeMapKey("m")
            try w.end(w.beginArray(0))
            try w.writeMapKey("z")
            let z = w.beginArray(4)
            w.writeI64(10)
            w.writeBool(true)
            try w.writeStr("item")
            let inner = w.beginMap(1)
            try w.writeMapKey("k")
            let nums = w.beginArray(2)
            w.writeF64(1.5)
            w.writeF64(2.5)
            try w.end(nums)
            try w.end(inner)
            try w.end(z)
            try w.end(root)
        }
        XCTAssertEqual(try DynamicValue(any: props).bytes, expected)
        XCTAssertEqual(try DynamicValue(any: ["b": 1, "a": 2]), try DynamicValue(any: ["a": 2, "b": 1]))
        XCTAssertEqual(try DynamicValue(any: NSDictionary(dictionary: ["a": 1])), try DynamicValue(any: ["a": 1]))
        XCTAssertNotEqual(try DynamicValue(any: ["a": 1]), try DynamicValue(any: ["a": 1.0]))
    }

    func testAnyRejectsWhatHasNoEncoding() throws {
        func error(_ value: Any) -> BinError? {
            do {
                _ = try DynamicValue(any: value)
                return nil
            } catch { return error as? BinError }
        }
        XCTAssertEqual(error(Unencodable()), .unsupportedType("Unencodable"))
        XCTAssertEqual(error(["ok": 1, "bad": Unencodable()] as [String: Any]), .unsupportedType("Unencodable"))
        XCTAssertEqual(error([Date()]), .unsupportedType("Date"))
        // One container per level: `binValueMaxDepth` is accepted, one more is not.
        var deep: Any = 1
        for _ in 0..<binValueMaxDepth { deep = [deep] }
        XCTAssertNil(error(deep))
        XCTAssertEqual(error([deep]), .maxDepth)
        XCTAssertEqual(error(["k": deep]), .maxDepth)
        XCTAssertEqual(error([try DynamicValue(any: deep)]), .maxDepth, "a nested value counts its own depth")
    }

    func testEncodingInitAcceptsExactlyOneValue() throws {
        XCTAssertThrowsError(try DynamicValue(encoding: { _ in })) { XCTAssertEqual($0 as? BinError, .truncated) }
        XCTAssertThrowsError(try DynamicValue(encoding: { $0.writeNull(); $0.writeNull() })) {
            XCTAssertEqual($0 as? BinError, .trailingBytes(1))
        }
    }

    func testFieldFindsMapValuesWithoutConsuming() throws {
        let value = try DynamicValue(encoding: { w in
            let m = w.beginMap(5)
            try w.writeMapKey("skipped")
            let a = w.beginArray(2)
            w.writeI64(1)
            try w.writeStr("greeting")
            try w.end(a)
            try w.writeMapKey("greeting")
            try w.writeStr("Hello 🚀")
            try w.writeMapKey("🔑")
            let inner = w.beginMap(1)
            try w.writeMapKey("inner")
            w.writeBool(true)
            try w.end(inner)
            try w.writeMapKey("greeting")
            try w.writeStr("second")
            try w.writeMapKey("")
            w.writeI64(5)
            try w.end(m)
        })
        let r = value.reader
        var greeting = try XCTUnwrap(r.field("greeting"))
        XCTAssertEqual(try greeting.readStr(), "Hello 🚀", "the first entry wins")
        var inner = try XCTUnwrap(try r.field("🔑")?.field("inner"))
        XCTAssertTrue(try inner.readBool())
        var empty = try XCTUnwrap(r.field(""))
        XCTAssertEqual(try empty.readI64(), 5)
        XCTAssertNil(try r.field("missing"))
        XCTAssertNil(try r.field("greetin"), "a prefix is another key")
        XCTAssertNil(try r.field("skipped")?.field("greeting"), "arrays have no fields")
        XCTAssertNil(try DynamicValue().reader.field("x"))
        XCTAssertEqual(r.position, 0)
        XCTAssertThrowsError(try BinReader([]).field("x")) { XCTAssertEqual($0 as? BinError, .truncated) }
    }

    /// The map says how long it is; bytes after it are not its entries.
    func testFieldStaysInsideItsMap() throws {
        var bytes = try DynamicValue(any: ["a": 1] as [String: Any]).bytes
        bytes += try encoded { w in
            try w.writeMapKey("b")
            w.writeI64(2)
        }
        XCTAssertNil(try BinReader(bytes).field("b"), "an entry after the map is no entry")
        var a = try XCTUnwrap(try BinReader(bytes).field("a"))
        XCTAssertEqual(try a.readI64(), 1)
        XCTAssertTrue(a.isAtEnd, "the reader ends with the map")

        // The same map claiming a second entry: it would lie past the payload.
        bytes[5] = 2
        XCTAssertThrowsError(try BinReader(bytes).field("b"))
    }

    func testFieldDoesNotAllocate() throws {
        #if DEBUG
        throw XCTSkip("allocation counts are only meaningful in optimized builds (swift test -c release)")
        #else
        let r = try DynamicValue(any: ["alpha": 1, "beta": "b", "gamma": [1, 2, 3]] as [String: Any]).reader
        guard nv_test_alloc_count_begin() != 0 else { throw XCTSkip("no malloc_logger on this platform") }
        var hits = 0
        for _ in 0..<256 where try r.field("gamma") != nil { hits += 1 }
        let allocations = nv_test_alloc_count_end()  // before the assertion, which allocates itself
        XCTAssertEqual(allocations, 0)
        XCTAssertEqual(hits, 256)
        #endif
    }
}

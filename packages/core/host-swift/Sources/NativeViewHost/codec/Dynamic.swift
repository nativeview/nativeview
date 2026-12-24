/// Dynamic values: `DynamicValue`, the owned form of one `NvBinValue`, and `BinWriter.writeAny`, the
/// one conversion from untyped Swift values (`[String: Any]` props and command arguments).

import Foundation

/// Owned dynamic value in the compact `NvBinValue` encoding; always exactly one valid value.
public struct DynamicValue: Hashable, Sendable {
    public let bytes: [UInt8]

    /// `null`.
    public init() { bytes = [BinTag.null.rawValue] }

    /// Validated copy of `bytes`.
    public init(bytes: [UInt8]) throws(BinError) {
        try BinReader.validate(bytes)
        self.bytes = bytes
    }

    /// The one value `encode` writes.
    public init(encoding encode: (inout BinWriter) throws -> Void) throws {
        var w = BinWriter(capacity: 512)  // a typical props map without growing
        try encode(&w)
        try self.init(bytes: w.bytes)
    }

    /// What one `writeAny` call wrote, which is always one valid value.
    private init(written w: BinWriter) { bytes = w.bytes }

    /// `value` converted by `BinWriter.writeAny` (map keys sorted, so equal maps have equal bytes).
    public init(any value: Any) throws {
        var w = BinWriter(capacity: 512)
        try w.writeAny(value)
        self.init(written: w)
    }

    public var tag: BinTag { BinTag(rawValue: bytes[0]) ?? .null }
    public var isNull: Bool { tag == .null }
    public var reader: BinReader { BinReader(bytes) }
}

/// Opens one layer of an optional inside an `Any`, whatever type it wraps.
private protocol AnyOptional {
    var wrapped: Any? { get }
}

extension Optional: AnyOptional {
    fileprivate var wrapped: Any? { self }
}

extension BinWriter {
    /// Writes an untyped Swift value: `Bool`, every integer and floating-point type, `NSNumber`,
    /// `String`, `Data`, `[UInt8]` (bytes, like the typed encoders), `DynamicValue`, optionals, and
    /// arrays and string-keyed dictionaries of these.
    ///
    /// `NSNull` and a `nil` at any depth of optionals are `null`. Unsigned integers keep their 64-bit pattern, like the
    /// typed encoders. Dictionary keys are written in sorted order. Throws `.unsupportedType` for any
    /// other type, `.tooLarge` for an integer over 64 bits, and `.maxDepth` past `binValueMaxDepth`.
    public mutating func writeAny(_ value: Any) throws(BinError) { try writeAny(value, depth: 0) }

    private mutating func writeAny(_ value: Any, depth: Int) throws(BinError) {
        // Native types come first: they convert without the `NSNumber` bridging allocation, and an
        // `NSNumber` holding 1 also casts to `Bool`, so it must reach its own case.
        switch value {
        case let v as Bool where type(of: value) == Bool.self: writeBool(v)
        case let v as any SignedInteger:
            guard let i = Int64(exactly: v) else { throw .tooLarge }
            writeI64(i)
        case let v as any UnsignedInteger:
            guard let u = UInt64(exactly: v) else { throw .tooLarge }
            writeI64(Int64(bitPattern: u))
        case let v as any BinaryFloatingPoint: writeF64(Double(v))
        case let v as String: try writeStr(v)
        case let v as DynamicValue:
            if depth > 0 {  // valid on its own, but maybe too deep here
                var r = v.reader
                try r.checkValue(depth: depth)
            }
            raw(v.bytes)
        case is NSNull: writeNull()
        // Before `NSNumber`, which an optional `Bool` would bridge to.
        case let v as any AnyOptional:
            if let inner = v.wrapped { try writeAny(inner, depth: depth) } else { writeNull() }
        case let v as NSNumber: writeNumber(v)
        case let v as Data: try writeBytes(v)
        case let v as [String: Any]:
            guard depth < binValueMaxDepth else { throw .maxDepth }
            guard let count = UInt32(exactly: v.count) else { throw .tooLarge }
            let mark = beginMap(count)
            if v.count == 1, let (key, item) = v.first {  // nothing to sort
                try writeMapKey(key)
                try writeAny(item, depth: depth + 1)
            } else {
                for (key, item) in v.sorted(by: { $0.key < $1.key }) {
                    try writeMapKey(key)
                    try writeAny(item, depth: depth + 1)
                }
            }
            try end(mark)
        // By type, not by cast: every empty array casts to `[UInt8]`.
        case let v as [UInt8] where type(of: value) == [UInt8].self: try writeBytes(v)
        case let v as [Any]:
            guard depth < binValueMaxDepth else { throw .maxDepth }
            let mark = try beginArray(count: v.count)
            for item in v { try writeAny(item, depth: depth + 1) }
            try end(mark)
        default: throw .unsupportedType(String(describing: type(of: value)))
        }
    }

    private mutating func writeNumber(_ v: NSNumber) {
        #if canImport(CoreFoundation)
        if CFGetTypeID(v) == CFBooleanGetTypeID() { return writeBool(v.boolValue) }
        #else
        if v.objCType.pointee == CChar(UInt8(ascii: "B")) { return writeBool(v.boolValue) }
        #endif
        switch v.objCType.pointee {
        case CChar(UInt8(ascii: "f")), CChar(UInt8(ascii: "d")): writeF64(v.doubleValue)
        default: writeI64(v.int64Value)
        }
    }
}

import CNvAbi
import Foundation
import NativeViewHost

/// A Swift value that crosses the C ABI as one `NvValue` without an intermediate encoding: `Bool`,
/// integers, `Float`, `Double`, `CGFloat`, `String`, `Data`, `DynamicValue`, enums with such a raw
/// value, `NvDirectEncodable` structs (a map), and optionals (`nil` is `null`) and arrays of these.
public protocol NvDirectValue {
    /// This value; every string, byte run, and nested value it points to lives in `tree`.
    func nvValue(in tree: NvValueTree) throws -> NvValue
}

/// A typed props struct that writes itself straight into the C entries of `set_props`: no
/// `[String: Any]` boxing and no key sorting.
public protocol NvDirectEncodable: NvDirectValue {
    /// Exact number of entries `encodeDirect(into:)` writes.
    var directPropCount: Int { get }

    /// Writes every prop into `builder` under its `StaticString` key.
    func encodeDirect(into builder: inout NvDirectPropsBuilder) throws
}

/// Fills the `NvMapEntry` array of one `NvDirectEncodable`.
public struct NvDirectPropsBuilder {
    private let tree: NvValueTree
    private let slots: UnsafeMutableBufferPointer<NvMapEntry>
    private var count = 0

    fileprivate init(tree: NvValueTree, capacity: Int) throws {
        self.tree = tree
        slots = UnsafeMutableBufferPointer(
            start: capacity > 0 ? try tree.allocate(NvMapEntry.self, capacity) : nil, count: max(0, capacity))
    }

    fileprivate var entries: UnsafeBufferPointer<NvMapEntry> {
        precondition(count == slots.count, "NvDirectPropsBuilder: fewer entries than directPropCount")
        return UnsafeBufferPointer(start: count > 0 ? slots.baseAddress : nil, count: count)
    }

    public mutating func write<V: NvDirectValue>(_ key: StaticString, _ value: V) throws {
        precondition(count < slots.count, "NvDirectPropsBuilder: more entries than directPropCount")
        slots.initializeElement(at: count, to: tree.entry(key, try value.nvValue(in: tree)))
        count += 1
    }
}

extension NvDirectEncodable {
    /// Runs `body` with these props as C entries, valid only inside `body` (a null base when there are
    /// none). Props that fit `NvValueTree`'s stack slab need no heap chunk.
    public func withDirectEntries<R>(_ body: (UnsafeBufferPointer<NvMapEntry>) throws -> R) throws -> R {
        try NvValueTree.withScratch { tree in try body(try entries(in: tree)) }
    }

    public func nvValue(in tree: NvValueTree) throws -> NvValue { tree.map(try entries(in: tree)) }

    private func entries(in tree: NvValueTree) throws -> UnsafeBufferPointer<NvMapEntry> {
        var builder = try NvDirectPropsBuilder(tree: tree, capacity: directPropCount)
        try encodeDirect(into: &builder)
        return builder.entries
    }
}

// MARK: Conformances

extension NvDirectValue where Self: SignedInteger {
    public func nvValue(in tree: NvValueTree) throws -> NvValue {
        guard let v = Int64(exactly: self) else { throw BinError.tooLarge }
        return tree.int(v)
    }
}

/// Values over `Int64.max` keep their 64-bit pattern, like the binary codec.
extension NvDirectValue where Self: UnsignedInteger {
    public func nvValue(in tree: NvValueTree) throws -> NvValue {
        guard let v = UInt64(exactly: self) else { throw BinError.tooLarge }
        return tree.int(Int64(bitPattern: v))
    }
}

extension NvDirectValue where Self: BinaryFloatingPoint {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { tree.float(Double(self)) }
}

extension NvDirectValue where Self: RawRepresentable, RawValue: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { try rawValue.nvValue(in: tree) }
}

extension Int: NvDirectValue {}
extension Int8: NvDirectValue {}
extension Int16: NvDirectValue {}
extension Int32: NvDirectValue {}
extension Int64: NvDirectValue {}
extension UInt: NvDirectValue {}
extension UInt8: NvDirectValue {}
extension UInt16: NvDirectValue {}
extension UInt32: NvDirectValue {}
extension UInt64: NvDirectValue {}
extension Float: NvDirectValue {}
extension Double: NvDirectValue {}
extension CGFloat: NvDirectValue {}

extension Bool: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { tree.bool(self) }
}

extension String: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { tree.string(self) }
}

extension Data: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { tree.bytes(self) }
}

extension ModStatus: NvDirectValue {}

extension DynamicValue: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { try tree.value(self) }
}

extension Optional: NvDirectValue where Wrapped: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue { try self?.nvValue(in: tree) ?? tree.null() }
}

/// `[UInt8]` is `Bytes`; every other array is an `Array` of its elements.
extension Array: NvDirectValue where Element: NvDirectValue {
    public func nvValue(in tree: NvValueTree) throws -> NvValue {
        // By element type, not `self as? [UInt8]`: that cast succeeds for every empty array.
        if Element.self == UInt8.self, let bytes = self as? [UInt8] { return tree.bytes(bytes) }
        guard !isEmpty else { return tree.array(UnsafeBufferPointer(start: nil, count: 0)) }
        let items = try tree.allocate(NvValue.self, count)
        for (i, item) in enumerated() { (items + i).initialize(to: try item.nvValue(in: tree)) }
        return tree.array(UnsafeBufferPointer(start: items, count: count))
    }
}

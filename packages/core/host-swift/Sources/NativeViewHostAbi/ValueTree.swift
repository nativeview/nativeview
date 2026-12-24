import CNvAbi
import NativeViewHost

/// The C `NvValue` graph one C ABI call borrows (hybrid `set_props_direct` entries, `NvValue`
/// arguments). Every string, byte run, array, and map entry it returns points into memory this tree
/// owns, so keep the tree alive (`withExtendedLifetime`) until the call returns.
///
/// Storage is a chunked bump arena: one allocation per chunk (the chunks are linked through their
/// first word), never one per node, and nothing moves once handed out. Scalars, and dynamic values
/// that are scalars, allocate nothing. `withScratch` starts the arena on a stack slab, for a graph
/// that lives for one call.
public final class NvValueTree {
    /// Usable bytes of the first chunk; each further chunk at least doubles (and fits twice the run
    /// that opened it), up to `maxChunkBytes`. Runs past that get a chunk of their own.
    private static let firstChunkBytes = 1024
    private static let maxChunkBytes = 1 << 20
    /// Each chunk starts with the link to the previous one, padded to the arena's alignment.
    private static let header = 16

    /// Bytes of the stack slab `withScratch` starts with.
    static let scratchBytes = 4096

    /// Owned chunks, newest first.
    private var chunks: UnsafeMutableRawPointer?
    /// The region being filled: the newest regular chunk, or the borrowed slab.
    private var region: UnsafeMutableRawPointer?
    private var cursor = 0
    private var end = 0
    private var nextChunkBytes = NvValueTree.firstChunkBytes
    /// Reused by `encoded`; taken out while in use, so a nested `encoded` gets its own writer.
    private var scratch: BinWriter?

    public init() {}

    /// Fills `slab` (which must outlive the tree) before allocating any chunk.
    private init(slab: UnsafeMutableRawBufferPointer) {
        region = slab.baseAddress
        end = slab.count
        nextChunkBytes = slab.count * 2
    }

    /// Runs `body` with a tree whose first `scratchBytes` lie in a temporary stack slab. The tree and
    /// everything it handed out are valid only inside `body`.
    public static func withScratch<R>(_ body: (NvValueTree) throws -> R) rethrows -> R {
        try withUnsafeTemporaryAllocation(byteCount: scratchBytes, alignment: header) { slab in
            let tree = NvValueTree(slab: slab)
            return try withExtendedLifetime(tree) { try body(tree) }
        }
    }

    deinit {
        var next = chunks
        while let current = next {
            next = current.load(as: UnsafeMutableRawPointer?.self)
            current.deallocate()
        }
    }

    // MARK: scalars

    public func null() -> NvValue { Self.tagged(NV_VAL_NULL, NvValueData(i64_val: 0)) }

    public func bool(_ v: Bool) -> NvValue { Self.tagged(NV_VAL_BOOL, NvValueData(bool_val: v ? 1 : 0)) }

    public func int(_ v: Int64) -> NvValue { Self.tagged(NV_VAL_I64, NvValueData(i64_val: v)) }

    public func float(_ v: Double) -> NvValue { Self.tagged(NV_VAL_F64, NvValueData(f64_val: v)) }

    // MARK: containers

    /// `Array` over `items`, which must live as long as the value is read.
    public func array(_ items: UnsafeBufferPointer<NvValue>) -> NvValue {
        Self.tagged(NV_VAL_ARRAY, NvValueData(array_val: NvValueArray(ptr: items.baseAddress, len: items.count)))
    }

    /// `Map` over `entries`, which must live as long as the value is read.
    public func map(_ entries: UnsafeBufferPointer<NvMapEntry>) -> NvValue {
        Self.tagged(NV_VAL_MAP, NvValueData(map_val: NvValueMap(ptr: entries.baseAddress, len: entries.count)))
    }

    // MARK: copied runs

    /// `Str` holding a copy of `v`'s UTF-8.
    public func string(_ v: String) -> NvValue {
        Self.tagged(NV_VAL_STR, NvValueData(str_val: strSlice(v)))
    }

    /// `Bytes` holding a copy of `v`.
    public func bytes<Bytes: Collection>(_ v: Bytes) -> NvValue where Bytes.Element == UInt8 {
        Self.tagged(NV_VAL_BYTES, NvValueData(bytes_val: bufferSlice(v)))
    }

    /// `Bytes` holding one `NvBinValue` that `encode` writes (hybrid `Struct` / `Vec` props).
    public func encoded(_ encode: (inout BinWriter) throws -> Void) rethrows -> NvValue {
        var w = scratch.take() ?? BinWriter()
        defer { scratch = w }
        w.clear()
        try encode(&w)
        return bytes(w.bytes)
    }

    /// A copy of `v`'s UTF-8 (`ptr` is null when empty).
    public func strSlice(_ v: String) -> NvStrSlice {
        var v = v  // `withUTF8` is mutating; native strings are already contiguous (no copy)
        return v.withUTF8 { NvStrSlice(ptr: copy(UnsafeRawBufferPointer($0)), len: $0.count) }
    }

    /// A copy of `v` (`ptr` is null when empty).
    public func bufferSlice<Bytes: Collection>(_ v: Bytes) -> NvBufferSlice where Bytes.Element == UInt8 {
        if let slice = v.withContiguousStorageIfAvailable({ NvBufferSlice(ptr: copy(UnsafeRawBufferPointer($0)), len: $0.count) }) {
            return slice
        }
        return Array(v).withUnsafeBytes { NvBufferSlice(ptr: copy($0), len: $0.count) }
    }

    /// A map entry under `key`. Pointer-backed `StaticString`s are borrowed (they live for the whole
    /// program); a single-scalar literal has no pointer and is copied.
    public func entry(_ key: StaticString, _ value: NvValue) -> NvMapEntry {
        let slice = key.hasPointerRepresentation
            ? NvStrSlice(ptr: key.utf8CodeUnitCount > 0 ? key.utf8Start : nil, len: key.utf8CodeUnitCount)
            : key.withUTF8Buffer { NvStrSlice(ptr: copy(UnsafeRawBufferPointer($0)), len: $0.count) }
        return NvMapEntry(key: slice, value: value)
    }

    // MARK: dynamic values

    /// `v` as a lossless `NvValue` tree with its own tags (`Null` ... `Map`), never wrapped as
    /// `Bytes`. Strings, bytes, and keys point into one copy of `v`'s encoding.
    public func value(_ v: DynamicValue) throws(BinError) -> NvValue {
        var r = v.reader
        switch v.tag {
        case .null, .bool, .i64, .f64: return try build(&r, base: nil)  // nothing to point into
        case .str, .bytes, .array, .map: return try build(&r, base: v.bytes.withUnsafeBytes { copy($0) })
        }
    }

    /// Runs `body` with `v` as an `NvValue` graph whose strings, bytes, and keys point straight into
    /// `v`'s own encoding, copying none of them. The graph is valid only inside `body`.
    public func withBorrowed<R>(_ v: DynamicValue, _ body: (NvValue) throws -> R) throws -> R {
        try v.bytes.withUnsafeBufferPointer { encoded in
            var r = v.reader
            return try body(try build(&r, base: encoded.baseAddress))
        }
    }

    /// `DynamicValue` is validated (at most `binValueMaxDepth` deep), so the recursion is bounded and
    /// the reads below only fail on a broken invariant.
    private func build(_ r: inout BinReader, base: UnsafePointer<UInt8>?) throws(BinError) -> NvValue {
        switch try r.peekTag() {
        case .null:
            _ = try r.readNull()
            return null()
        case .bool: return bool(try r.readBool())
        case .i64: return int(try r.readI64())
        case .f64: return float(try r.readF64())
        case .str:
            _ = try r.u8()
            return Self.tagged(NV_VAL_STR, NvValueData(str_val: try run(&r, base: base)))
        case .bytes:
            _ = try r.u8()
            let s = try run(&r, base: base)
            return Self.tagged(NV_VAL_BYTES, NvValueData(bytes_val: NvBufferSlice(ptr: s.ptr, len: s.len)))
        case .array:
            let count = try r.beginArray()
            guard count > 0 else { return array(UnsafeBufferPointer(start: nil, count: 0)) }
            let items = try allocate(NvValue.self, count)
            for i in 0..<count { (items + i).initialize(to: try build(&r, base: base)) }
            return array(UnsafeBufferPointer(start: items, count: count))
        case .map:
            let count = try r.beginMap()
            guard count > 0 else { return map(UnsafeBufferPointer(start: nil, count: 0)) }
            let entries = try allocate(NvMapEntry.self, count)
            for i in 0..<count {
                let key = try run(&r, base: base)
                (entries + i).initialize(to: NvMapEntry(key: key, value: try build(&r, base: base)))
            }
            return map(UnsafeBufferPointer(start: entries, count: count))
        }
    }

    private static func tagged(_ tag: NvValueTag, _ data: NvValueData) -> NvValue {
        NvValue(tag: UInt32(tag.rawValue), data: data)
    }

    /// A `u32`-length-prefixed run of the copied encoding (`ptr` is null when empty).
    private func run(_ r: inout BinReader, base: UnsafePointer<UInt8>?) throws(BinError) -> NvStrSlice {
        let slice = try r.take(Int(try r.u32()))
        guard let base, !slice.isEmpty else { return NvStrSlice(ptr: nil, len: 0) }
        return NvStrSlice(ptr: base + slice.startIndex, len: slice.count)
    }

    // MARK: arena

    private func copy(_ src: UnsafeRawBufferPointer) -> UnsafePointer<UInt8>? {
        guard let from = src.baseAddress, !src.isEmpty else { return nil }
        let to = reserve(src.count, alignment: 1)
        to.copyMemory(from: from, byteCount: src.count)
        return UnsafePointer(to.bindMemory(to: UInt8.self, capacity: src.count))
    }

    /// Uninitialized room for `count` (> 0) values.
    func allocate<T>(_: T.Type, _ count: Int) throws(BinError) -> UnsafeMutablePointer<T> {
        let (bytes, overflow) = MemoryLayout<T>.stride.multipliedReportingOverflow(by: count)
        guard !overflow, bytes <= Int.max - Self.header else { throw .tooLarge }  // 32-bit `arm64_32`
        return reserve(bytes, alignment: MemoryLayout<T>.alignment).bindMemory(to: T.self, capacity: count)
    }

    /// Regions are `header`-aligned, so offsets aligned to any power of two up to `header` stay
    /// aligned in memory.
    private func reserve(_ byteCount: Int, alignment: Int) -> UnsafeMutableRawPointer {
        precondition(alignment > 0 && alignment <= Self.header && alignment & (alignment - 1) == 0, "unsupported alignment \(alignment)")
        let start = (cursor + alignment - 1) & ~(alignment - 1)
        if let region, byteCount <= end - start {
            cursor = start + byteCount
            return region + start
        }
        // No allocation this large can succeed: the same out-of-memory failure, reported up front.
        precondition(byteCount <= Int.max - Self.header, "NvValueTree: \(byteCount) bytes exceed the address space")
        if byteCount > Self.maxChunkBytes, region != nil {
            // Oversized: a chunk of its own; the current region keeps its free space.
            return allocateChunk(usable: byteCount) + Self.header
        }
        // Grows geometrically with the runs it holds, so a series of medium runs (bigger than the
        // first chunk) costs O(log n) chunks, not one each.
        let usable = max(byteCount, nextChunkBytes)
        nextChunkBytes = min(usable, Self.maxChunkBytes / 2) * 2  // never overflows
        let fresh = allocateChunk(usable: usable)
        region = fresh
        cursor = Self.header + byteCount
        end = Self.header + usable
        return fresh + Self.header
    }

    private func allocateChunk(usable: Int) -> UnsafeMutableRawPointer {
        let fresh = UnsafeMutableRawPointer.allocate(byteCount: Self.header + usable, alignment: Self.header)
        fresh.storeBytes(of: chunks, as: UnsafeMutableRawPointer?.self)
        chunks = fresh
        return fresh
    }
}

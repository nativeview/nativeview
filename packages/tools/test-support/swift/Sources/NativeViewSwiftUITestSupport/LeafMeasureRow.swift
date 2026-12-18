import CNvAbi
import Foundation
import NativeViewHost

public extension NvLeafMeasureInput {
    /// Unbounded max-content measure input (no known size, no row): the base of measurer tests.
    static var nvMaxContent: NvLeafMeasureInput {
        var input = NvLeafMeasureInput()
        input.known_width = .nan
        input.known_height = .nan
        input.avail_width = .nan
        input.avail_height = .nan
        input.avail_width_kind = UInt8(nvAvailSpaceMaxContent)
        input.avail_height_kind = UInt8(nvAvailSpaceMaxContent)
        return input
    }

    /// Runs `body` with a copy of this input whose `row_words` (`words` long) hold `strings` as
    /// `Str` fields over a fresh `text_slab` and `bits` as packed fields, the way the runtime hands
    /// a leaf measurer its table row.
    func nvWithRow<R>(
        words: Int,
        strings: [(FieldSpec, String)] = [],
        bits: [(FieldSpec, UInt32)] = [],
        _ body: (NvLeafMeasureInput) throws -> R
    ) rethrows -> R {
        var row = [UInt32](repeating: 0, count: words)
        var slab: [UInt8] = []
        for (field, text) in strings {
            let bytes = Array(text.utf8)
            NvSwiftUISceneDouble.putStr(&row, field, StrSpan(offset: UInt32(slab.count), len: UInt32(bytes.count)))
            slab += bytes
        }
        for (field, value) in bits { NvSwiftUISceneDouble.put(&row, field, value) }
        return try row.withUnsafeBufferPointer { rowPtr in
            try slab.withUnsafeBufferPointer { slabPtr in
                var input = self
                input.row_words = rowPtr.baseAddress
                input.row_word_count = UInt32(words)
                input.text_slab = NvStrSlice(ptr: slabPtr.baseAddress, len: slabPtr.count)
                return try body(input)
            }
        }
    }
}

/// Runs `body` on a background thread and waits for its result (`DispatchQueue.sync` would run it
/// on the calling thread), e.g. to exercise a measurer's off-main-thread path.
public func nvRunOffMainThread<T: Sendable>(_ body: @escaping @Sendable () -> T) -> T {
    let result = NvLockedState<T?>(nil)
    let done = DispatchSemaphore(value: 0)
    Thread {
        result.value = body()
        done.signal()
    }.start()
    done.wait()
    return result.value!
}

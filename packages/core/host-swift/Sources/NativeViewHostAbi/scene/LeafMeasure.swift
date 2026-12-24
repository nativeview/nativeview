/// Intrinsic leaf measuring: the text measurer, input helpers, and `NvRuntimeSession` registration.

import CNvAbi
import Foundation
import NativeViewHost

/// Reusable lifetime gate shared between `LeafMeasurerBox` and `NvLeafTextMeasurer` so an escaped
/// `NvLeafTextMeasurer` never invokes a borrowed C `measure_text` pointer after the trampoline exits.
internal final class LeafMeasureScope {
    var active = false
}

/// Text measurement helper passed to a leaf measurer (`NvRuntimeSession.setLeafMeasurer`),
/// backed by the surface's active `TextMeasurer` (`NvLeafMeasureInput.measure_text`) during layout.
public struct NvLeafTextMeasurer {
    private enum Backend {
        case ffi(
            ctx: UnsafeMutableRawPointer?,
            fn: NvRuntimeMeasureLeafTextFn?,
            scope: LeafMeasureScope?
        )
        case custom((String, Float, UInt16, Float) -> CGSize)
    }

    private let backend: Backend

    /// Wraps the borrowed `measure_text` callback from `input` (valid only during the enclosing
    /// `measureLeaf` call; zero per-call heap allocation).
    public init(input: NvLeafMeasureInput) {
        self.backend = .ffi(ctx: input.measure_text_ctx, fn: input.measure_text, scope: nil)
    }

    internal init(input: NvLeafMeasureInput, scope: LeafMeasureScope) {
        self.backend = .ffi(ctx: input.measure_text_ctx, fn: input.measure_text, scope: scope)
    }

    /// Creates a custom text measurer (primarily for unit tests).
    public init(_ measure: @escaping (_ text: String, _ fontSize: Float, _ fontWeight: UInt16, _ maxWidth: Float) -> CGSize) {
        self.backend = .custom(measure)
    }

    /// Measures `text` at `fontSize` / CSS `fontWeight` within `maxWidth` (`.infinity` unconstrained).
    public func measure(_ text: String, fontSize: Float, fontWeight: UInt16 = 400, maxWidth: Float = .infinity) -> CGSize {
        guard !text.isEmpty else { return .zero }
        switch backend {
        case let .ffi(ctx, fn, scope):
            if let scope, !scope.active { return .zero }
            guard let fn else { return .zero }
            var copy = text
            return copy.withUTF8 { buf in
                var outW: Float = 0
                var outH: Float = 0
                fn(ctx, NvStrSlice(ptr: buf.baseAddress, len: buf.count), fontSize, fontWeight, maxWidth, &outW, &outH)
                let w = outW.isFinite && outW >= 0 ? CGFloat(outW) : 0
                let h = outH.isFinite && outH >= 0 ? CGFloat(outH) : 0
                return CGSize(width: w, height: h)
            }
        case let .custom(measureFn):
            let s = measureFn(text, fontSize, fontWeight, maxWidth)
            return CGSize(
                width: s.width.isFinite && s.width >= 0 ? s.width : 0,
                height: s.height.isFinite && s.height >= 0 ? s.height : 0
            )
        }
    }
}

/// Widths of a newline-joined label list (`NvLeafTextMeasurer.measureLines`).
public struct NvLeafLineWidths: Equatable, Sendable {
    /// Widest line (rounded up).
    public var maxWidth: CGFloat = 0
    /// Sum of line widths (each rounded up).
    public var sumWidth: CGFloat = 0
    /// Tallest line (rounded up).
    public var maxHeight: CGFloat = 0
    /// Lines, empty ones included (`0` for empty text).
    public var count: Int = 0

    public init() {}
}

public extension NvLeafTextMeasurer {
    /// Measures each line of `lines` (labels joined one per line, e.g. a `sizing_labels` row
    /// field) unwrapped. Mirrors C++ `nv::host::leaf_measure_lines` and Rust
    /// `LeafMeasureContext::measure_lines`.
    func measureLines(_ lines: String, fontSize: Float, fontWeight: UInt16 = 400) -> NvLeafLineWidths {
        var out = NvLeafLineWidths()
        if lines.isEmpty { return out }
        for line in lines.split(separator: "\n", omittingEmptySubsequences: false) {
            out.count += 1
            if line.isEmpty { continue }
            let size = measure(String(line), fontSize: fontSize, fontWeight: fontWeight)
            let w = size.width.rounded(.up)
            out.maxWidth = max(out.maxWidth, w)
            out.sumWidth += w
            out.maxHeight = max(out.maxHeight, size.height.rounded(.up))
        }
        return out
    }
}

public extension NvLeafMeasureInput {
    @inline(__always)
    static func clampNonNeg(_ value: Float) -> CGFloat {
        value.isFinite && value >= 0 ? CGFloat(value) : 0
    }

    /// `true` when the node owns at least one visual (non-`Display::None`) child.
    @inline(__always)
    var hasVisualChildren: Bool { (flags & nvLeafMeasureHasVisualChildren) != 0 }

    /// `true` when the node explicitly authored `Typography::font_size`.
    @inline(__always)
    var hasExplicitFontSize: Bool { (flags & nvLeafMeasureFontSizeExplicit) != 0 }

    /// `true` when the node explicitly authored `Typography::font_weight`.
    @inline(__always)
    var hasExplicitFontWeight: Bool { (flags & nvLeafMeasureFontWeightExplicit) != 0 }

    /// Reads an unsigned packed bitfield (`bool`, `enum`, `u32`) from `row_words`, or `fallback`.
    func rowBits(_ spec: FieldSpec, fallback: UInt32 = 0) -> UInt32 {
        guard let words = row_words, UInt32(spec.word) < row_word_count else { return fallback }
        let word = words[Int(spec.word)]
        if spec.bits >= 32 { return word }
        let mask: UInt32 = (UInt32(1) << UInt32(spec.bits)) - 1
        return (word >> UInt32(spec.shift)) & mask
    }

    /// Reads a two-word `Str` (`{offset, len}`) field from `row_words` into `text_slab`.
    func rowString(_ spec: FieldSpec) -> String {
        guard let words = row_words, let slabPtr = text_slab.ptr,
              UInt32(spec.word) + 1 < row_word_count
        else { return "" }
        let off = UInt64(words[Int(spec.word)])
        let len = UInt64(words[Int(spec.word) + 1])
        let slabLen = UInt64(text_slab.len)
        guard len > 0, off <= slabLen, len <= slabLen - off else { return "" }
        let buf = UnsafeBufferPointer(start: slabPtr.advanced(by: Int(off)), count: Int(len))
        return String(decoding: buf, as: UTF8.self)
    }

    /// Content-box dimensions for a fixed-size leaf control (e.g. switch capsule or checkbox),
    /// returning `nil` when visual children exist, subtracting explicit padding/border, and
    /// honoring definite `known_width`/`known_height`.
    func measureFixedBox(width boxWidth: CGFloat, height boxHeight: CGFloat) -> CGSize? {
        if hasVisualChildren { return nil }
        let insetX = Self.clampNonNeg(padding_x) + Self.clampNonNeg(border_width) * 2
        let insetY = Self.clampNonNeg(padding_y) + Self.clampNonNeg(border_width) * 2
        let contentW = max(0, boxWidth - insetX)
        let contentH = max(0, boxHeight - insetY)
        let outW = known_width.isFinite ? Self.clampNonNeg(known_width) : contentW
        let outH = known_height.isFinite ? Self.clampNonNeg(known_height) : contentH
        return CGSize(width: outW, height: outH)
    }

    /// Content-box dimensions for a horizontally clampable leaf control (e.g. progress, select,
    /// date picker, segmented control, color picker), returning `nil` when visual children exist,
    /// clamping definite `avail_width`, and using `minWidth` under `MinContent`.
    func measureClampedBox(defaultWidth: CGFloat, defaultHeight: CGFloat, minWidth: CGFloat = 0) -> CGSize? {
        if hasVisualChildren { return nil }
        let insetX = Self.clampNonNeg(padding_x) + Self.clampNonNeg(border_width) * 2
        let insetY = Self.clampNonNeg(padding_y) + Self.clampNonNeg(border_width) * 2
        let contentW = max(0, defaultWidth - insetX)
        let contentH = max(0, defaultHeight - insetY)
        let minFloorW = max(0, minWidth - insetX)
        var intrinsicW = contentW
        if UInt32(avail_width_kind) == nvAvailSpaceDefinite {
            intrinsicW = min(contentW, Self.clampNonNeg(avail_width))
        } else if UInt32(avail_width_kind) == nvAvailSpaceMinContent {
            intrinsicW = minFloorW
        }
        let outW = known_width.isFinite ? Self.clampNonNeg(known_width) : intrinsicW
        let outH = known_height.isFinite ? Self.clampNonNeg(known_height) : contentH
        return CGSize(width: outW, height: outH)
    }
}

internal final class LeafMeasurerBox {
    let measure: (NvLeafMeasureInput, NvLeafTextMeasurer) -> CGSize?
    let scope = LeafMeasureScope()
    init(_ measure: @escaping (NvLeafMeasureInput, NvLeafTextMeasurer) -> CGSize?) { self.measure = measure }
}

private func nvSwiftLeafMeasureTrampoline(
    _ ctx: UnsafeMutableRawPointer?,
    _ inputPtr: UnsafePointer<NvLeafMeasureInput>?,
    _ outWidth: UnsafeMutablePointer<Float>?,
    _ outHeight: UnsafeMutablePointer<Float>?
) -> UInt32 {
    guard let ctx, let inputPtr, let outWidth, let outHeight else { return 0 }
    let input = inputPtr.pointee
    let box = Unmanaged<LeafMeasurerBox>.fromOpaque(ctx).takeUnretainedValue()
    box.scope.active = true
    defer { box.scope.active = false }
    guard let size = box.measure(input, NvLeafTextMeasurer(input: input, scope: box.scope)),
          size.width.isFinite, size.height.isFinite
    else { return 0 }
    outWidth.pointee = max(0, Float(size.width))
    outHeight.pointee = max(0, Float(size.height))
    return 1
}

public extension NvRuntimeSession {
    /// Installs a host intrinsic leaf measurer for nodes carrying `tableKey` (`ABI v19`).
    /// Registers with the runtime before releasing any previously installed closure box so a
    /// failed swap never leaves a dangling pointer.
    func setLeafMeasurer(
        tableKey: Key64,
        callback: @escaping (NvLeafMeasureInput, NvLeafTextMeasurer) -> CGSize?
    ) throws {
        let next = Unmanaged.passRetained(LeafMeasurerBox(callback))
        let status = api.pointee.set_leaf_measurer(
            handle, tableKey.value, nvSwiftLeafMeasureTrampoline, next.toOpaque()
        )
        guard status == Int32(NV_RUNTIME_OK.rawValue) else {
            next.release()
            try check(status)
            return
        }
        leafMeasurerBoxes.removeValue(forKey: tableKey)?.release()
        leafMeasurerBoxes[tableKey] = next
    }

    /// Clears any leaf measurer registered for `tableKey`. Releases the closure box only when
    /// the runtime accepted the clear (leaking rather than UAF on wrong-thread teardown).
    func clearLeafMeasurer(tableKey: Key64) throws {
        let status = api.pointee.set_leaf_measurer(handle, tableKey.value, nil, nil)
        try check(status)
        leafMeasurerBoxes.removeValue(forKey: tableKey)?.release()
    }

    /// Clears every registered leaf measurer before runtime teardown.
    func clearAllLeafMeasurers() {
        for key in Array(leafMeasurerBoxes.keys) {
            _ = try? clearLeafMeasurer(tableKey: key)
        }
    }
}

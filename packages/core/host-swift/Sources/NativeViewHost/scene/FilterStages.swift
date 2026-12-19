import Foundation

/// One lowered filter stage of an `nv.res.filter_list` resource (`Visual.filter` /
/// `Visual.backdropFilter`). The color matrices come from Rust (`nativeview_tables::filter`);
/// hosts map the three stage kinds onto their graphics API and never re-derive a matrix.
public struct NvFilterStage: Equatable, Sendable {
    /// `nvFilterStageBlur`, `nvFilterStageMatrix` or `nvFilterStageDropShadow`.
    public let kind: UInt32
    /// Parameters: blur `f[0]` = standard deviation; matrix `f[0..<20]` = row-major 4x5 on
    /// unpremultiplied sRGB (bias in 0...1); shadow `f[0]` dx, `f[1]` dy, `f[2]` deviation,
    /// `f[3]` spread; morphology `f[0]` 0 dilate / 1 erode, `f[1]`, `f[2]` radii; directional blur
    /// `f[0]` deviation, `f[1]` angle in degrees.
    public let f: [Float]
    /// Straight drop-shadow color.
    public let color: Rgba
}

/// Decoder of the stage chain of an `nv.res.filter_list` payload.
public enum NvFilterStagesView {
    public static let resourceKind: Key64 = NvTables.Visual.filterResourceKind

    @inline(__always)
    private static func loadU32(_ bytes: UnsafeRawBufferPointer, at off: Int) -> UInt32 {
        UInt32(bytes[off]) | (UInt32(bytes[off + 1]) << 8) | (UInt32(bytes[off + 2]) << 16) | (UInt32(bytes[off + 3]) << 24)
    }

    /// Zero-copy borrowed decoder of the stage chain of an `nv.res.filter_list` payload;
    /// `nil` when malformed (alignment, counts, offset, kinds, non-finite).
    public static func decode(_ bytes: UnsafeRawBufferPointer) -> [NvFilterStage]? {
        guard (bytes.count & 3) == 0, bytes.count >= Int(nvFilterHeaderWords) * 4 else { return nil }
        let words = bytes.count / 4
        let count = Int(loadU32(bytes, at: 4))
        let offset = Int(loadU32(bytes, at: 8))
        let materialHint = loadU32(bytes, at: 12)
        let stride = Int(nvFilterStageWords)
        guard count <= Int(nvFilterMaxStages), offset >= Int(nvFilterHeaderWords),
              materialHint <= nvBlurMaterialMax, offset + count * stride == words else {
            return nil
        }
        var out: [NvFilterStage] = []
        out.reserveCapacity(count)
        for i in 0..<count {
            let at = (offset + i * stride) * 4
            let kind = loadU32(bytes, at: at)
            guard kind >= nvFilterStageBlur, kind <= nvFilterStageDirectionalBlur else { return nil }
            var f = [Float](repeating: 0, count: 20)
            for k in 0..<20 {
                let v = Float(bitPattern: loadU32(bytes, at: at + 4 + k * 4))
                guard v.isFinite else { return nil }
                f[k] = v
            }
            out.append(NvFilterStage(kind: kind, f: f, color: Rgba(packed: loadU32(bytes, at: at + 84))))
        }
        return out
    }

    /// The stages of `bytes`; `nil` when malformed (alignment, counts, offset, kinds, non-finite).
    public static func decode(_ bytes: [UInt8]) -> [NvFilterStage]? {
        bytes.withUnsafeBytes { decode($0) }
    }
}

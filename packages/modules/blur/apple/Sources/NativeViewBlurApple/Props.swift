import CoreGraphics
import Foundation
import NativeViewHost

/// Single-source blur material discriminant matching `packages/modules/blur/src/lib.rs`
/// and `NvAppleBlurMaterial`.
public typealias NvBlurMaterial = NvBlurTables.Values.BlurMaterial

public extension NvBlurMaterial {
    /// Resolves a raw wire discriminant, clamping unknown values to `.regular`.
    static func resolved(raw: UInt32) -> NvBlurMaterial {
        NvBlurMaterial(rawValue: raw) ?? .regular
    }

    /// Clamps intensity into `[0, 1]`, defaulting non-finite values (`NaN`, `Inf`) to `1.0`.
    static func clampIntensity(_ raw: Float) -> Float {
        guard raw.isFinite else { return 1.0 }
        return min(1.0, max(0.0, raw))
    }

    /// Clamps corner radius into `[0, min(w, h) / 2]` for positive bounds, returning `0` on empty/non-positive bounds (CSS Backgrounds 3 §5.5).
    static func clampCornerRadius(_ raw: CGFloat, in size: CGSize) -> CGFloat {
        guard raw.isFinite, raw > 0 else { return 0 }
        let minSide = min(size.width, size.height)
        guard minSide.isFinite, minSide > 0 else { return 0 }
        return min(raw, minSide * 0.5)
    }
}

/// Decoded `nv.blur_surface` row (`NvBlurTables.BlurSurface`).
public struct NvBlurSurfaceProps: Equatable, Hashable, Sendable {
    public let material: NvBlurMaterial
    public let intensity: Float
    public let tint: Rgba?

    public init(
        material: NvBlurMaterial = .regular,
        intensity: Float = 1.0,
        tint: Rgba? = nil
    ) {
        self.material = material
        self.intensity = NvBlurMaterial.clampIntensity(intensity)
        self.tint = tint
    }

    public static func decode(table: TableReader, row: Int) -> NvBlurSurfaceProps {
        let rawMat = table.enumValue(row, NvBlurTables.BlurSurface.material) ?? NvBlurMaterial.regular.rawValue
        let rawIntensity = table.f32(row, NvBlurTables.BlurSurface.intensity) ?? 1.0
        let tint = table.color(row, NvBlurTables.BlurSurface.tint)
        return NvBlurSurfaceProps(
            material: NvBlurMaterial.resolved(raw: rawMat),
            intensity: rawIntensity,
            tint: tint
        )
    }
}

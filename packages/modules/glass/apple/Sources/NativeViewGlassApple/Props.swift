import CoreGraphics
import Foundation
import NativeViewHost

/// Single-source Liquid Glass variant matching `packages/core/tables/src/glass/mod.rs` and
/// `NvAppleGlassVariant`.
public typealias NvGlassVariant = NvGlassTables.Values.GlassVariant

public extension NvGlassVariant {
    static func resolved(raw: UInt32) -> NvGlassVariant {
        NvGlassVariant(rawValue: raw) ?? .regular
    }

    static func clampCornerRadius(_ raw: CGFloat, in size: CGSize) -> CGFloat {
        guard raw.isFinite, raw > 0 else { return 0 }
        let minSide = min(size.width, size.height)
        guard minSide.isFinite, minSide > 0 else { return 0 }
        return min(raw, minSide * 0.5)
    }

    static func sanitizeSpacing(_ raw: Float) -> CGFloat {
        guard raw.isFinite, raw >= 0 else { return CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx) }
        return CGFloat(min(raw, Float(NvGlassPolicy.glassMaxMergeSpacingPx)))
    }
}

/// Decoded `nv.glass` row (`NvGlassTables.Glass`).
public struct NvGlassProps: Equatable, Hashable, Sendable {
    public let variant: NvGlassVariant
    public let flags: UInt32
    public let tint: Rgba?
    public let refraction: Float
    public let specular: Float
    public let cornerRadiusOverride: Float
    public let mergeGroup: UInt32
    public let mergeSpacing: CGFloat

    public var isInteractive: Bool {
        (flags & UInt32(NvGlassPolicy.glassFlagInteractive)) != 0
    }

    public var forcesContinuousCorners: Bool {
        (flags & UInt32(NvGlassPolicy.glassFlagContinuousCorners)) != 0
    }

    public init(
        variant: NvGlassVariant = .regular,
        flags: UInt32 = 0,
        tint: Rgba? = nil,
        refraction: Float = -1.0,
        specular: Float = -1.0,
        cornerRadiusOverride: Float = -1.0,
        mergeGroup: UInt32 = 0,
        mergeSpacing: CGFloat = CGFloat(NvGlassPolicy.glassDefaultMergeSpacingPx)
    ) {
        self.variant = variant
        self.flags = flags
        self.tint = tint
        self.refraction = refraction
        self.specular = specular
        self.cornerRadiusOverride = cornerRadiusOverride
        self.mergeGroup = mergeGroup
        self.mergeSpacing = mergeSpacing
    }

    public static func decode(table: TableReader, row: Int) -> NvGlassProps {
        let rawVar = table.enumValue(row, NvGlassTables.Glass.variant) ?? NvGlassVariant.regular.rawValue
        let flags = table.u32(row, NvGlassTables.Glass.glassFlags) ?? 0
        let tint = table.color(row, NvGlassTables.Glass.tint)
        let refraction = table.f32(row, NvGlassTables.Glass.refraction) ?? -1.0
        let specular = table.f32(row, NvGlassTables.Glass.specular) ?? -1.0
        let cornerOverride = table.f32(row, NvGlassTables.Glass.cornerRadius) ?? -1.0
        let mergeGroup = table.u32(row, NvGlassTables.Glass.mergeGroup) ?? 0
        let rawSpacing = table.f32(row, NvGlassTables.Glass.mergeSpacing) ?? -1.0
        return NvGlassProps(
            variant: NvGlassVariant.resolved(raw: rawVar),
            flags: flags,
            tint: tint,
            refraction: refraction,
            specular: specular,
            cornerRadiusOverride: cornerOverride,
            mergeGroup: mergeGroup,
            mergeSpacing: NvGlassVariant.sanitizeSpacing(rawSpacing)
        )
    }
}

import Foundation
import NativeViewHost
import NativeViewSvgApple
import NativeViewSvgAppleCore
import SwiftUI

/// SwiftUI renderer for flat `nv.res.svg_picture` bytes (`nv.svg`), delegating directly to the
/// shared `NativeViewSvgAppleCore` CoreGraphics SVG renderer (`nv_apple_cg_svg_render_bytes`) via
/// `GraphicsContext.withCGContext`.
public enum NvSvgPictureRenderer {
    /// `PaintPath.flags` bits single-sourced from `NvSvgPicture.generated.swift`.
    public static let paintFill: UInt32 = NvSvgPicture.paintFill
    public static let paintStroke: UInt32 = NvSvgPicture.paintStroke
    public static let paintEvenOdd: UInt32 = NvSvgPicture.paintEvenOdd
    public static let paintFillCurrentColor: UInt32 = NvSvgPicture.paintFillCurrentColor
    public static let paintStrokeCurrentColor: UInt32 = NvSvgPicture.paintStrokeCurrentColor

    /// `nativeview_svg::Paint::resolve` delegated to the generated flat-op helper.
    public static func resolvePaint(_ untinted: UInt32, currentColor: Bool, tint: UInt32?) -> UInt32 {
        NvSvgPicture.resolveTintedColor(untinted, tinted: currentColor, tint: tint)
    }

    /// `(scale, offsetX, offsetY)` mapping the `viewBox` (from a validated header: finite, with a
    /// positive extent) into `(0, 0, width, height)`; `nil` when nothing can be drawn.
    public static func viewBoxTransform(
        viewBox vb: (x: Float, y: Float, width: Float, height: Float),
        width: Float,
        height: Float
    ) -> (scale: Float, offsetX: Float, offsetY: Float)? {
        var scale: Float = 0
        var tx: Float = 0
        var ty: Float = 0
        guard nv_apple_cg_svg_view_box_transform(
            vb.x, vb.y, vb.width, vb.height, width, height, &scale, &tx, &ty
        ) else {
            return nil
        }
        return (scale, tx, ty)
    }

    /// Validates `raw` and paints it into `bounds` of `context`; `tint` (packed
    /// `r | g << 8 | b << 16 | a << 24`) is the CSS `color` of its `currentColor` paints
    /// (`resolvePaint`). Returns `false` (nothing drawn) for empty, malformed, or
    /// undrawable pictures.
    @discardableResult
    public static func draw(
        _ raw: UnsafeRawBufferPointer,
        into context: GraphicsContext,
        in bounds: CGRect,
        tint: UInt32? = nil,
        mirrorHorizontal: Bool = false
    ) -> Bool {
        guard NvSvgPicture.validate(raw) == nil, let base = raw.baseAddress else { return false }
        var drawn = false
        context.withCGContext { cg in
            drawn = nv_apple_cg_svg_render_bytes(
                cg,
                bounds,
                base.assumingMemoryBound(to: UInt8.self),
                raw.count,
                tint != nil,
                tint ?? 0,
                mirrorHorizontal
            )
        }
        return drawn
    }

    /// Convenience overload for byte arrays.
    @discardableResult
    public static func draw(
        _ bytes: [UInt8],
        into context: GraphicsContext,
        in bounds: CGRect,
        tint: UInt32? = nil,
        mirrorHorizontal: Bool = false
    ) -> Bool {
        bytes.withUnsafeBytes { draw($0, into: context, in: bounds, tint: tint, mirrorHorizontal: mirrorHorizontal) }
    }
}

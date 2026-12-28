import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

extension NvShapePaint {
    private static func rrectPath(
        in rect: CGRect, radius: CGFloat, cornerStyle: RoundedCornerStyle, inset: CGFloat
    ) -> Path? {
        let r = rect.insetBy(dx: inset, dy: inset)
        guard r.width > 0, r.height > 0 else { return nil }
        let rad: CGFloat = radius > 0
            ? min(max(0, radius - inset), min(r.width, r.height) * 0.5)
            : 0
        return rad > 0 ? Path(roundedRect: r, cornerRadius: rad, style: cornerStyle) : Path(r)
    }

    private static func drawOuterShadowsWithFactory(
        _ shadows: [NvBoxShadow],
        outerPath: Path,
        fillStyle: FillStyle = FillStyle(),
        pathAtInset: (CGFloat) -> Path?,
        into ctx: inout GraphicsContext
    ) {
        guard !shadows.isEmpty else { return }
        for s in shadows.reversed() where !s.inset {
            guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let shadowPath: Path
            if s.spreadRadius != 0 {
                guard let expanded = pathAtInset(-CGFloat(s.spreadRadius)) else { continue }
                shadowPath = expanded
            } else {
                shadowPath = outerPath
            }
            let sigma = CGFloat(s.blurRadius) * CGFloat(NvBoxShadowsView.sigmaPerBlur)
            let dx = CGFloat(s.offsetX), dy = CGFloat(s.offsetY)
            ctx.drawLayer { layer in
                var cast = layer
                if sigma > 0 { cast.addFilter(.blur(radius: sigma)) }
                if dx != 0 || dy != 0 { cast.translateBy(x: dx, y: dy) }
                cast.fill(shadowPath, with: .color(col), style: fillStyle)
                layer.blendMode = .destinationOut
                layer.fill(outerPath, with: .color(.black), style: fillStyle)
            }
        }
    }

    private static func drawInsetShadowsWithFactory(
        _ shadows: [NvBoxShadow],
        innerPath: Path,
        borderWidth: CGFloat,
        in rect: CGRect,
        fillStyle: FillStyle = FillStyle(),
        pathAtInset: (CGFloat) -> Path?,
        into ctx: inout GraphicsContext
    ) {
        guard !shadows.isEmpty, !innerPath.isEmpty else { return }
        for s in shadows.reversed() where s.inset {
            guard let col = NvSceneRenderer.color(NvColor(s.color)) else { continue }
            let sigma = CGFloat(s.blurRadius) * CGFloat(NvBoxShadowsView.sigmaPerBlur)
            let dx = CGFloat(s.offsetX), dy = CGFloat(s.offsetY)
            let holeInset = borderWidth + CGFloat(s.spreadRadius)
            let holePath = pathAtInset(holeInset)
            var clipped = ctx
            clipped.clip(to: innerPath, style: fillStyle)
            guard let hole = holePath else {
                clipped.fill(innerPath, with: .color(col), style: fillStyle)
                continue
            }
            let pad = abs(dx) + abs(dy) + CGFloat(s.blurRadius) * 2 + abs(CGFloat(s.spreadRadius)) + 32
            let outerBounds = rect.insetBy(dx: -pad, dy: -pad)
            clipped.drawLayer { layer in
                if sigma > 0 { layer.addFilter(.blur(radius: sigma)) }
                layer.drawLayer { mask in
                    mask.fill(Path(outerBounds), with: .color(col))
                    mask.blendMode = .destinationOut
                    if dx != 0 || dy != 0 { mask.translateBy(x: dx, y: dy) }
                    mask.fill(hole, with: .color(.black), style: fillStyle)
                }
            }
        }
    }

    /// Paints CSS outer drop shadows for a `border_shape` node, excluding the border-box interior.
    static func drawOuterShadows(
        _ shadows: [NvBoxShadow],
        bytes: UnsafeRawBufferPointer,
        outerPath: Path,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        drawOuterShadowsWithFactory(
            shadows, outerPath: outerPath,
            fillStyle: FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(bytes)),
            pathAtInset: { boxShapePath(bytes, in: rect, inset: $0) },
            into: &ctx
        )
    }

    /// Paints CSS inset shadows clipped to `innerPath` (`inset = borderWidth`).
    static func drawInsetShadows(
        _ shadows: [NvBoxShadow],
        bytes: UnsafeRawBufferPointer,
        innerPath: Path,
        borderWidth: CGFloat,
        in rect: CGRect,
        into ctx: inout GraphicsContext
    ) {
        drawInsetShadowsWithFactory(
            shadows, innerPath: innerPath, borderWidth: borderWidth, in: rect,
            fillStyle: FillStyle(eoFill: !NvBoxShape.isNonZeroFillRule(bytes)),
            pathAtInset: { boxShapePath(bytes, in: rect, inset: $0) },
            into: &ctx
        )
    }

    /// Paints CSS outer drop shadows for a scalar `border_radius` (`Circular` or `.continuous` squircle) box.
    static func drawRRectOuterShadows(
        _ shadows: [NvBoxShadow],
        in rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        outerPath: Path,
        into ctx: inout GraphicsContext
    ) {
        drawOuterShadowsWithFactory(
            shadows, outerPath: outerPath,
            pathAtInset: { rrectPath(in: rect, radius: radius, cornerStyle: cornerStyle, inset: $0) },
            into: &ctx
        )
    }

    /// Paints CSS inset shadows for a scalar `border_radius` (`Circular` or `.continuous` squircle) box.
    static func drawRRectInsetShadows(
        _ shadows: [NvBoxShadow],
        in rect: CGRect,
        radius: CGFloat,
        cornerStyle: RoundedCornerStyle,
        borderWidth: CGFloat,
        into ctx: inout GraphicsContext
    ) {
        guard let innerPath = rrectPath(in: rect, radius: radius, cornerStyle: cornerStyle, inset: borderWidth) else { return }
        drawInsetShadowsWithFactory(
            shadows, innerPath: innerPath, borderWidth: borderWidth, in: rect,
            pathAtInset: { rrectPath(in: rect, radius: radius, cornerStyle: cornerStyle, inset: $0) },
            into: &ctx
        )
    }
}

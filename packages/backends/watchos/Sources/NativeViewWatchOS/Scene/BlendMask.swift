import CoreGraphics
import Foundation
import ImageIO
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// Renders `Visual::mix_blend_mode` (`BlendMode`) and `Visual::mask_image` (`nv.res.mask_image`)
/// on SwiftUI `GraphicsContext` and `View` surfaces with full 17-mode CSS parity and Rec.709
/// premultiplied luminance-to-alpha masking.
public enum NvBlendMask {
    /// Maps all 17 CSS/IR `NvBlendMode` values to `GraphicsContext.BlendMode`.
    public static func graphicsBlendMode(_ mode: NvBlendMode) -> GraphicsContext.BlendMode {
        switch mode {
        case .normal: .normal
        case .multiply: .multiply
        case .screen: .screen
        case .overlay: .overlay
        case .darken: .darken
        case .lighten: .lighten
        case .colorDodge: .colorDodge
        case .colorBurn: .colorBurn
        case .hardLight: .hardLight
        case .softLight: .softLight
        case .difference: .difference
        case .exclusion: .exclusion
        case .hue: .hue
        case .saturation: .saturation
        case .color: .color
        case .luminosity: .luminosity
        case .plusLighter: .plusLighter
        }
    }

    /// Maps all 17 CSS/IR `NvBlendMode` values to SwiftUI `View.blendMode(_:)`.
    public static func swiftUIBlendMode(_ mode: NvBlendMode) -> SwiftUI.BlendMode {
        switch mode {
        case .normal: .normal
        case .multiply: .multiply
        case .screen: .screen
        case .overlay: .overlay
        case .darken: .darken
        case .lighten: .lighten
        case .colorDodge: .colorDodge
        case .colorBurn: .colorBurn
        case .hardLight: .hardLight
        case .softLight: .softLight
        case .difference: .difference
        case .exclusion: .exclusion
        case .hue: .hue
        case .saturation: .saturation
        case .color: .color
        case .luminosity: .luminosity
        case .plusLighter: .plusLighter
        }
    }

    /// Borrows and decodes `Visual::mask_image` (`nv.res.mask_image`) for node slot `i`.
    static func resolveMaskImage(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore) -> NvMaskImage? {
        let resId = t.maskImageResourceId(i)
        guard resId != 0 else { return nil }
        return (store.withFlatResource(resId, kind: NvTables.Visual.maskImageResourceKind, in: t.scene) {
            nvDecodeMaskImage($0)
        } ?? nil)
            ?? t.flatResource(resId, kind: NvTables.Visual.maskImageResourceKind).flatMap {
                $0.withUnsafeBytes { nvDecodeMaskImage($0) }
            }
    }

    /// Converts a mask stop color to an alpha-channel mask color; for `MaskMode::Luminance`
    /// applies exact CSS Masking L1 `alpha_out = (0.2126*R + 0.7152*G + 0.0722*B) * A` (linear
    /// in premultiplied RGB so gradient interpolation stays exact).
    @inline(__always)
    static func maskStopColor(_ rgba: Rgba, luminance: Bool) -> Color {
        let a = Double(rgba.a) / 255.0
        if !luminance {
            return Color(.sRGB, red: 0, green: 0, blue: 0, opacity: a)
        }
        let r = Double(rgba.r) / 255.0
        let g = Double(rgba.g) / 255.0
        let b = Double(rgba.b) / 255.0
        let lumaAlpha = min(max((0.2126 * r + 0.7152 * g + 0.0722 * b) * a, 0.0), 1.0)
        return Color(.sRGB, red: 0, green: 0, blue: 0, opacity: lumaAlpha)
    }

    /// Bounded thread-safe LRU cache of decoded `(uri, luminance) -> CGImage?` mask bitmaps.
    private final class ImageLruCache: @unchecked Sendable {
        private let lock = NSLock()
        private var entries: [(key: String, luminance: Bool, image: CGImage?)] = []
        private let maxEntries = 32

        func getOrLoad(uri: String, luminance: Bool, decode: () -> CGImage?) -> CGImage? {
            lock.lock()
            if let idx = entries.firstIndex(where: { $0.luminance == luminance && $0.key == uri }) {
                let hit = entries.remove(at: idx)
                entries.insert(hit, at: 0)
                lock.unlock()
                return hit.image
            }
            lock.unlock()
            let decoded = decode()
            lock.lock()
            if let idx = entries.firstIndex(where: { $0.luminance == luminance && $0.key == uri }) {
                let hit = entries[idx].image
                lock.unlock()
                return hit
            }
            if entries.count >= maxEntries { entries.removeLast() }
            entries.insert((uri, luminance, decoded), at: 0)
            lock.unlock()
            return decoded
        }
    }

    private static let imageCache = ImageLruCache()

    /// Applies `mask` onto an isolated `GraphicsContext` layer via `destinationIn`, enforcing CSS
    /// `mask-clip: border-box` by clearing any overflowing descendants or filter outsets outside `rect`.
    static func drawMask(_ mask: NvMaskImage, in rect: CGRect, into layer: inout GraphicsContext) {
        guard rect.width > 0, rect.height > 0,
              rect.origin.x.isFinite, rect.origin.y.isFinite,
              rect.width.isFinite, rect.height.isFinite
        else { return }
        var outside = Path(CGRect(x: rect.minX - 1e5, y: rect.minY - 1e5, width: rect.width + 2e5, height: rect.height + 2e5))
        outside.addRect(rect)
        layer.blendMode = .clear
        layer.fill(outside, with: .color(.black), style: FillStyle(eoFill: true))
        layer.blendMode = .destinationIn
        let lum = mask.isLuminance
        switch mask.kind {
        case let .linear(angleDeg, stops):
            let gradStops = stops.map {
                Gradient.Stop(color: maskStopColor($0.color, luminance: lum), location: CGFloat(min(max($0.offset, 0), 1)))
            }
            let rad = Double(angleDeg) * .pi / 180.0
            let dx = CGFloat(sin(rad))
            let dy = CGFloat(-cos(rad))
            let halfLen = (abs(dx) * rect.width + abs(dy) * rect.height) * 0.5
            let cx = rect.midX, cy = rect.midY
            let start = CGPoint(x: cx - dx * halfLen, y: cy - dy * halfLen)
            let end = CGPoint(x: cx + dx * halfLen, y: cy + dy * halfLen)
            layer.fill(Path(rect), with: .linearGradient(Gradient(stops: gradStops), startPoint: start, endPoint: end))

        case let .radial(cx, cy, rx, ry, stops):
            let gradStops = stops.map {
                Gradient.Stop(color: maskStopColor($0.color, luminance: lum), location: CGFloat(min(max($0.offset, 0), 1)))
            }
            let cxPx = rect.minX + CGFloat(cx) * rect.width
            let cyPx = rect.minY + CGFloat(cy) * rect.height
            let rxPx = CGFloat(rx) * rect.width * 0.5
            let ryPx = CGFloat(ry) * rect.height * 0.5
            let r = max(rxPx, ryPx)
            if rxPx <= 1e-6 || ryPx <= 1e-6 || r <= 1e-6 {
                if let last = stops.last {
                    layer.fill(Path(rect), with: .color(maskStopColor(last.color, luminance: lum)))
                }
                return
            }
            if abs(rxPx - ryPx) > 1e-4 {
                let sx = rxPx / r, sy = ryPx / r
                var mCtx = layer
                mCtx.clip(to: Path(rect))
                mCtx.translateBy(x: cxPx, y: cyPx)
                mCtx.scaleBy(x: sx, y: sy)
                mCtx.translateBy(x: -cxPx, y: -cyPx)
                let invRect = CGRect(
                    x: cxPx + (rect.minX - cxPx) / sx,
                    y: cyPx + (rect.minY - cyPx) / sy,
                    width: rect.width / sx,
                    height: rect.height / sy
                )
                mCtx.fill(
                    Path(invRect),
                    with: .radialGradient(Gradient(stops: gradStops), center: CGPoint(x: cxPx, y: cyPx), startRadius: 0, endRadius: r)
                )
            } else {
                layer.fill(
                    Path(rect),
                    with: .radialGradient(Gradient(stops: gradStops), center: CGPoint(x: cxPx, y: cyPx), startRadius: 0, endRadius: r)
                )
            }

        case let .conic(cx, cy, startAngleRad, stops):
            let gradStops = stops.map {
                Gradient.Stop(color: maskStopColor($0.color, luminance: lum), location: CGFloat(min(max($0.offset, 0), 1)))
            }
            let center = CGPoint(
                x: rect.minX + CGFloat(cx) * rect.width,
                y: rect.minY + CGFloat(cy) * rect.height
            )
            layer.fill(
                Path(rect),
                with: .conicGradient(
                    Gradient(stops: gradStops),
                    center: center,
                    angle: Angle(radians: Double(startAngleRad)) - .degrees(90)
                )
            )

        case let .image(uri):
            guard let cg = loadMaskCGImage(uri: uri, luminance: lum) else { return }
            layer.draw(Image(decorative: cg, scale: 1.0), in: rect)
        }
    }

    /// Decodes a local `file://` or inline `data:...;base64,...` mask image (bounded 32-entry LRU
    /// cache keyed by `(uri, luminance)`), optionally converting pixels to Rec.709 premultiplied
    /// `luminance * alpha` in the alpha channel.
    private static func loadMaskCGImage(uri: String, luminance: Bool) -> CGImage? {
        imageCache.getOrLoad(uri: uri, luminance: luminance) {
            var source: CGImageSource?
            if uri.hasPrefix("data:"), let comma = uri.firstIndex(of: ",") {
                let header = uri[..<comma]
                let payload = String(uri[uri.index(after: comma)...])
                if header.lowercased().contains(";base64"), let data = Data(base64Encoded: payload, options: .ignoreUnknownCharacters) {
                    source = CGImageSourceCreateWithData(data as CFData, nil)
                }
            } else if let url = URL(string: uri), url.isFileURL {
                source = CGImageSourceCreateWithURL(url as CFURL, nil)
            }
            guard let src = source, let img = CGImageSourceCreateImageAtIndex(src, 0, nil) else { return nil }
            return luminance ? convertToLuminanceAlpha(img) : img
        }
    }

    private static func convertToLuminanceAlpha(_ img: CGImage) -> CGImage? {
        let w = img.width, h = img.height
        guard w > 0, h > 0 else { return nil }
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let cs = CGColorSpaceCreateDeviceRGB()
        let info = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(data: &px, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: cs, bitmapInfo: info) else {
            return nil
        }
        ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
        // `px` is premultiplied RGBA: R_p = R*A, G_p = G*A, B_p = B*A, so
        // 0.2126*R_p + 0.7152*G_p + 0.0722*B_p == (0.2126*R + 0.7152*G + 0.0722*B) * A directly!
        var i = 0
        while i < px.count {
            let luma = 0.2126 * Double(px[i]) + 0.7152 * Double(px[i + 1]) + 0.0722 * Double(px[i + 2])
            let aOut = UInt8(min(max(Int(luma.rounded()), 0), 255))
            px[i] = 0
            px[i + 1] = 0
            px[i + 2] = 0
            px[i + 3] = aOut
            i += 4
        }
        return ctx.makeImage()
    }
}

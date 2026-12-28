import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

/// `Visual.filter` / `Visual.backdrop_filter` and spread drop-shadow helpers for [`NvShapePaint`].
extension NvShapePaint {
    /// Applies the decoded stages of filter resource `resId` as `GraphicsContext` filters.
    private static func addFilterResource(
        _ resId: UInt32,
        _ t: NvRuntimeTables,
        store: NvSceneStore,
        into ctx: inout GraphicsContext
    ) {
        guard resId != 0 else { return }
        _ = store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw in
            guard let list = NvFilterListView.decode(raw) else { return }
            for idx in 0..<Int(list.stageCount) {
                let f = { list.stageF(idx, $0) }
                switch list.stage(idx).kind {
                case nvFilterStageBlur:
                    if f(0) > 0 { ctx.addFilter(.blur(radius: CGFloat(f(0)))) }
                case nvFilterStageMatrix:
                    var m = ColorMatrix()
                    (m.r1, m.r2, m.r3, m.r4, m.r5) = (f(0), f(1), f(2), f(3), f(4))
                    (m.g1, m.g2, m.g3, m.g4, m.g5) = (f(5), f(6), f(7), f(8), f(9))
                    (m.b1, m.b2, m.b3, m.b4, m.b5) = (f(10), f(11), f(12), f(13), f(14))
                    (m.a1, m.a2, m.a3, m.a4, m.a5) = (f(15), f(16), f(17), f(18), f(19))
                    ctx.addFilter(.colorMatrix(m))
                case nvFilterStageDropShadow:
                    if abs(f(3)) > 1e-3 { continue }
                    let c = list.stage(idx).color
                    let color = Color(.sRGB, red: Double(c.r) / 255, green: Double(c.g) / 255, blue: Double(c.b) / 255, opacity: Double(c.a) / 255)
                    ctx.addFilter(.shadow(color: color, radius: CGFloat(f(2)), x: CGFloat(f(0)), y: CGFloat(f(1))))
                default:
                    // GraphicsContext has no morphology or directional blur filter.
                    continue
                }
            }
        }
    }

    /// `Visual.filter` as `GraphicsContext` filters: `.blur(radius:)` (the deviation),
    /// `.colorMatrix` (the Rust-computed 4x5 matrix) and `.shadow`. The context applies them to
    /// each later drawing operation of the node and its subtree.
    static func addFilters(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore, into ctx: inout GraphicsContext) {
        addFilterResource(t.filterResourceId(i), t, store: store, into: &ctx)
    }

    /// Returns `true` when node `i` has a live `Visual.backdrop_filter` with at least one stage.
    static func hasBackdropFilter(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore) -> Bool {
        let resId = t.backdropFilterResourceId(i)
        guard resId != 0 else { return false }
        return (store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw in
            (NvFilterListView.decode(raw)?.stageCount ?? 0) > 0
        } ?? nil) ?? false
    }

    /// Applies `Visual.backdrop_filter` stages onto `ctx` for backdrop replay compositing.
    static func addBackdropFilters(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore, into ctx: inout GraphicsContext) {
        addFilterResource(t.backdropFilterResourceId(i), t, store: store, into: &ctx)
    }

    /// True when node `i` has a drop-shadow stage with non-zero `spread`.
    static func hasFilterSpreadShadow(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore) -> Bool {
        let resId = t.filterResourceId(i)
        guard resId != 0 else { return false }
        return (store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw in
            guard let list = NvFilterListView.decode(raw) else { return false }
            for idx in 0..<Int(list.stageCount) where list.stage(idx).kind == nvFilterStageDropShadow {
                if abs(list.stageF(idx, 3)) > 1e-3, list.stage(idx).color.a > 0 { return true }
            }
            return false
        } ?? nil) ?? false
    }

    /// Extra logical pixels a spread drop-shadow can paint outside `rect`.
    static func filterSpreadOutset(_ t: NvRuntimeTables, _ i: Int, store: NvSceneStore) -> CGFloat {
        let resId = t.filterResourceId(i)
        guard resId != 0 else { return 0 }
        return (store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw -> CGFloat in
            guard let list = NvFilterListView.decode(raw) else { return 0 }
            var acc: CGFloat = 0
            for idx in 0..<Int(list.stageCount) where list.stage(idx).kind == nvFilterStageDropShadow {
                acc += max(abs(CGFloat(list.stageF(idx, 0))), abs(CGFloat(list.stageF(idx, 1))))
                    + 3 * CGFloat(list.stageF(idx, 2)) + max(0, CGFloat(list.stageF(idx, 3)))
            }
            return acc
        } ?? nil) ?? 0
    }

    /// Dilate/erode the rendered alpha silhouette, tint, blur, and offset each spread drop-shadow.
    static func drawFilterSpreadShadows(
        silhouette: CGImage,
        in dest: CGRect,
        _ t: NvRuntimeTables,
        _ i: Int,
        store: NvSceneStore,
        scale: CGFloat,
        into ctx: inout GraphicsContext
    ) {
        let resId = t.filterResourceId(i)
        guard resId != 0 else { return }
        _ = store.withFlatResource(resId, kind: NvFilterListView.resourceKind, in: t.scene) { raw in
            guard let list = NvFilterListView.decode(raw) else { return }
            for idx in 0..<Int(list.stageCount) {
                let st = list.stage(idx)
                guard st.kind == nvFilterStageDropShadow else { continue }
                let spread = CGFloat(list.stageF(idx, 3))
                guard abs(spread) > 1e-3, st.color.a > 0 else { continue }
                let dx = CGFloat(list.stageF(idx, 0)), dy = CGFloat(list.stageF(idx, 1))
                let sigma = CGFloat(list.stageF(idx, 2))
                guard let shadow = spreadShadowImage(
                    silhouette, spread: spread * scale, sigma: sigma * scale,
                    dx: dx * scale, dy: dy * scale, color: (st.color.r, st.color.g, st.color.b, st.color.a)
                ) else { continue }
                ctx.draw(Image(decorative: shadow, scale: scale), in: dest)
            }
        }
    }

    private static func withRgbaContext<T>(
        _ px: inout [UInt8], w: Int, h: Int, _ body: (CGContext) -> T?
    ) -> T? {
        px.withUnsafeMutableBytes { buf in
            guard let base = buf.baseAddress,
                  let ctx = CGContext(
                      data: base, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                      space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue
                  )
            else { return nil }
            return body(ctx)
        }
    }

    private static func spreadShadowImage(
        _ source: CGImage, spread: CGFloat, sigma: CGFloat, dx: CGFloat, dy: CGFloat,
        color: (r: UInt8, g: UInt8, b: UInt8, a: UInt8)
    ) -> CGImage? {
        let w = source.width, h = source.height
        guard w > 0, h > 0, w <= 4096, h <= 4096 else { return nil }
        var px = [UInt8](repeating: 0, count: w * h * 4)
        let drew: Bool = withRgbaContext(&px, w: w, h: h) { ctx in
            ctx.draw(source, in: CGRect(x: 0, y: 0, width: w, height: h))
            return true
        } ?? false
        guard drew else { return nil }
        let radius = Int(spread.rounded())
        if radius != 0 { morphAlpha(&px, w: w, h: h, radius: abs(radius), erode: radius < 0) }
        for i in stride(from: 0, to: px.count, by: 4) {
            let outA = (Int(color.a) * Int(px[i + 3]) + 127) / 255
            px[i] = UInt8((Int(color.r) * outA + 127) / 255)
            px[i + 1] = UInt8((Int(color.g) * outA + 127) / 255)
            px[i + 2] = UInt8((Int(color.b) * outA + 127) / 255)
            px[i + 3] = UInt8(outA)
        }
        if sigma > 0.001 { boxBlurRGBA(&px, w: w, h: h, sigma: sigma) }
        let ox = Int(dx.rounded()), oy = Int(dy.rounded())
        if ox != 0 || oy != 0 {
            var shifted = [UInt8](repeating: 0, count: px.count)
            for y in 0..<h where (0..<h).contains(y - oy) {
                for x in 0..<w where (0..<w).contains(x - ox) {
                    let di = (y * w + x) * 4, si = ((y - oy) * w + (x - ox)) * 4
                    shifted[di] = px[si]; shifted[di + 1] = px[si + 1]; shifted[di + 2] = px[si + 2]; shifted[di + 3] = px[si + 3]
                }
            }
            px = shifted
        }
        return withRgbaContext(&px, w: w, h: h) { $0.makeImage() }
    }

    private static func morphAlpha(_ px: inout [UInt8], w: Int, h: Int, radius: Int, erode: Bool) {
        var src = px
        for pass in 0..<2 {
            for y in 0..<h {
                for x in 0..<w {
                    var best = erode ? 255 : 0
                    for k in -radius...radius {
                        let sx = pass == 0 ? min(max(x + k, 0), w - 1) : x
                        let sy = pass == 0 ? y : min(max(y + k, 0), h - 1)
                        let a = Int(src[(sy * w + sx) * 4 + 3])
                        best = erode ? min(best, a) : max(best, a)
                    }
                    px[(y * w + x) * 4 + 3] = UInt8(best)
                }
            }
            src = px
        }
    }

    private static func boxBlurRGBA(_ px: inout [UInt8], w: Int, h: Int, sigma: CGFloat) {
        let r = max(1, Int((sigma * 1.5).rounded()))
        var src = px
        for _ in 0..<3 {
            for pass in 0..<2 {
                for y in 0..<h {
                    for x in 0..<w {
                        var a0 = 0, a1 = 0, a2 = 0, a3 = 0, n = 0
                        for k in -r...r {
                            let sx = pass == 0 ? min(max(x + k, 0), w - 1) : x
                            let sy = pass == 0 ? y : min(max(y + k, 0), h - 1)
                            let i = (sy * w + sx) * 4
                            a0 += Int(src[i]); a1 += Int(src[i + 1]); a2 += Int(src[i + 2]); a3 += Int(src[i + 3]); n += 1
                        }
                        let i = (y * w + x) * 4
                        px[i] = UInt8(a0 / n); px[i + 1] = UInt8(a1 / n); px[i + 2] = UInt8(a2 / n); px[i + 3] = UInt8(a3 / n)
                    }
                }
                src = px
            }
        }
    }
}

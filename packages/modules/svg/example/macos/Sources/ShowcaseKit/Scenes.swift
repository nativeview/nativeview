import Foundation
import NativeViewHost
import NativeViewSvgApple

/// Single-source showcase SVG picture builders mirroring `packages/modules/svg/example/src/scenes.rs`.
public enum SvgSceneBuilder {
    private static let baseViewBoxW: Float = 320.0
    private static let baseViewBoxH: Float = 140.0

    private static func zoomedViewBox(_ zoomScale: Float) -> (x: Float, y: Float, width: Float, height: Float) {
        let scale = max(0.5, min(2.0, zoomScale.isFinite ? zoomScale : 1.0))
        let vw = baseViewBoxW / scale
        let vh = baseViewBoxH / scale
        let vx = (baseViewBoxW - vw) * 0.5
        let vy = (baseViewBoxH - vh) * 0.5
        return (vx, vy, vw, vh)
    }

    public static func encode(config: SvgShowcaseConfig) -> (bytes: [UInt8], metrics: PictureMetrics) {
        let vb = zoomedViewBox(config.zoom.scale)
        let sceneIndex = UInt64((ShowcaseScene.allCases.firstIndex(of: config.scene) ?? 0) + 1)
        let hash = sceneIndex | (UInt64(config.zoom.rawValue) << 32)
        var enc = SvgPictureEncoder(viewBox: vb, contentHash: hash)
        switch config.scene {
        case .iconsTint:
            emitIconsTint(into: &enc)
        case .bezierFillRules:
            emitBezierFillRules(into: &enc)
        case .transformsClip:
            emitTransformsClip(into: &enc)
        case .rtlMirroring:
            emitRtlMirroring(into: &enc)
        }
        return enc.finish()
    }

    private static func emitIconsTint(into p: inout SvgPictureEncoder) {
        let fixedGold = Rgba.pack(250, 204, 21)
        let fixedCoral = Rgba.pack(244, 63, 94)
        let fixedSlate = Rgba.pack(148, 163, 184)
        let darkStroke = Rgba.pack(15, 23, 42)
        let ccFull = Rgba.pack(0, 0, 0, 255)
        let ccWash = Rgba.pack(0, 0, 0, 110)
        let ccMid = Rgba.pack(0, 0, 0, 185)

        // 1. Tinted shield emblem with translucent currentColor wash + check + fixed gold star.
        p.moveTo(56, 20)
        p.lineTo(92, 32)
        p.lineTo(92, 66)
        p.cubicTo(92, 94, 74, 110, 56, 118)
        p.cubicTo(38, 110, 20, 94, 20, 66)
        p.lineTo(20, 32)
        p.close()
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor
                | NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor,
            fillRgba: ccWash,
            strokeRgba: ccFull,
            strokeWidth: 3.0
        )

        p.moveTo(38, 66)
        p.lineTo(51, 80)
        p.lineTo(76, 50)
        p.paintPath(
            flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor,
            strokeRgba: ccFull,
            strokeWidth: 5.5
        )

        p.addStar(cx: 86, cy: 26, outerR: 11.0, innerR: 4.8, points: 5)
        p.paintPath(flags: NvSvgPicture.paintFill, fillRgba: fixedGold)

        // 2. Center vector bell dome (cubic curves) + clapper + fixed coral notification dot.
        let k: Float = 0.55228475 * 26.0
        p.moveTo(160, 24)
        p.cubicTo(160 + k, 24, 186, 50 - k, 186, 50)
        p.lineTo(186, 78)
        p.lineTo(196, 92)
        p.lineTo(124, 92)
        p.lineTo(134, 78)
        p.lineTo(134, 50)
        p.cubicTo(134, 50 - k, 160 - k, 24, 160, 24)
        p.close()
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor
                | NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor,
            fillRgba: ccFull,
            strokeRgba: ccMid,
            strokeWidth: 2.0
        )

        p.moveTo(148, 98)
        p.cubicTo(148, 108, 172, 108, 172, 98)
        p.close()
        p.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor, fillRgba: ccMid)

        p.addCircle(cx: 186, cy: 34, radius: 9.0)
        p.paintPath(flags: NvSvgPicture.paintFill, fillRgba: fixedCoral)

        // 3. Equalizer sliders mixing fixed tracks and currentColor / fixed gold knobs.
        let tracks: [(Float, Float)] = [(38.0, 244.0), (70.0, 276.0), (102.0, 256.0)]
        for (idx, (y, knobX)) in tracks.enumerated() {
            p.moveTo(224, y)
            p.lineTo(298, y)
            p.paintPath(flags: NvSvgPicture.paintStroke, strokeRgba: fixedSlate, strokeWidth: 4.0)

            p.addCircle(cx: knobX, cy: y, radius: 8.5)
            if idx == 1 {
                p.paintPath(
                    flags: NvSvgPicture.paintFill | NvSvgPicture.paintStroke,
                    fillRgba: fixedGold,
                    strokeRgba: darkStroke,
                    strokeWidth: 2.0
                )
            } else {
                p.paintPath(
                    flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStroke,
                    fillRgba: ccFull,
                    strokeRgba: darkStroke,
                    strokeWidth: 2.0
                )
            }
        }
    }

    private static func emitBezierFillRules(into p: inout SvgPictureEncoder) {
        let fixedAmber = Rgba.pack(251, 191, 36)
        let fixedRose = Rgba.pack(244, 63, 94)
        let fixedIndigo = Rgba.pack(129, 140, 248)
        let ccFull = Rgba.pack(0, 0, 0, 255)
        let ccMid = Rgba.pack(0, 0, 0, 175)

        // 1. EvenOdd concentric donut (hollow punched interior).
        p.addCircle(cx: 58, cy: 70, radius: 38.0)
        p.addCircle(cx: 58, cy: 70, radius: 19.0)
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor
                | NvSvgPicture.paintEvenOdd | NvSvgPicture.paintStroke,
            fillRgba: ccFull,
            strokeRgba: fixedAmber,
            strokeWidth: 2.5
        )

        // 2. NonZero concentric circles (solid interior) + 6-point star.
        p.addCircle(cx: 152, cy: 70, radius: 36.0)
        p.addCircle(cx: 152, cy: 70, radius: 18.0)
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStroke,
            fillRgba: ccMid,
            strokeRgba: fixedIndigo,
            strokeWidth: 2.5
        )
        p.addStar(cx: 152, cy: 70, outerR: 24.0, innerR: 10.0, points: 6)
        p.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintEvenOdd, fillRgba: fixedAmber)

        // 3. CubicTo & QuadTo ribbons + all 3 StrokeCap & StrokeJoin combinations.
        p.moveTo(212, 42)
        p.cubicTo(234, 8, 268, 76, 298, 34)
        p.paintPath(
            flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor,
            strokeRgba: ccFull,
            strokeWidth: 6.0
        )

        p.moveTo(212, 72)
        p.quadTo(255, 34, 298, 72)
        p.paintPath(
            flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapButt | NvSvgPicture.paintStrokeJoinMiter,
            strokeRgba: fixedRose,
            strokeWidth: 5.5
        )

        p.moveTo(214, 114)
        p.lineTo(238, 92)
        p.lineTo(260, 116)
        p.lineTo(286, 92)
        p.lineTo(302, 110)
        p.paintPath(
            flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCapSquare | NvSvgPicture.paintStrokeJoinBevel,
            strokeRgba: fixedAmber,
            strokeWidth: 5.0
        )
    }

    private static func emitTransformsClip(into p: inout SvgPictureEncoder) {
        let fixedCyan = Rgba.pack(34, 211, 238)
        let fixedViolet = Rgba.pack(167, 139, 250)
        let maskBg = Rgba.pack(15, 23, 42, 225)
        let darkStroke = Rgba.pack(15, 23, 42)
        let ccFull = Rgba.pack(0, 0, 0, 255)
        let ccLight = Rgba.pack(0, 0, 0, 95)
        let ccSoft = Rgba.pack(0, 0, 0, 165)

        for idx in 0 ..< 7 {
            let offset = Float(idx) * 44.0 - 20.0
            p.moveTo(offset, 130)
            p.lineTo(offset + 110, 10)
            p.paintPath(
                flags: NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor | NvSvgPicture.paintStrokeCapButt,
                strokeRgba: ccLight,
                strokeWidth: 3.0
            )
        }

        let cx: Float = 160.0
        let cy: Float = 70.0
        let diamonds: [(Float, Float, Float, Bool, UInt32)] = [
            (0.0, 58.0, 22.0, true, ccFull),
            (Float.pi * 0.25, 54.0, 18.0, false, fixedViolet),
            (Float.pi * 0.5, 58.0, 22.0, false, fixedCyan),
            (Float.pi * 0.75, 54.0, 18.0, true, ccSoft),
        ]
        for (angle, rx, ry, isCurrentColor, fill) in diamonds {
            let s = sin(angle)
            let c = cos(angle)
            let raw: [(Float, Float)] = [(rx, 0), (0, ry), (-rx, 0), (0, -ry)]
            let rotated = raw.map { (px, py) in (cx + px * c - py * s, cy + px * s + py * c) }
            p.addPolygon(rotated)
            let flags: UInt32 = NvSvgPicture.paintFill
                | (isCurrentColor ? NvSvgPicture.paintFillCurrentColor : 0)
                | NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeJoinMiter
            p.paintPath(flags: flags, fillRgba: fill, strokeRgba: darkStroke, strokeWidth: 1.5)
        }

        // EvenOdd circular aperture lens mask.
        p.addRect(12, 10, 296, 120)
        p.addCircle(cx: cx, cy: cy, radius: 52.0)
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintEvenOdd
                | NvSvgPicture.paintStroke | NvSvgPicture.paintStrokeCurrentColor,
            fillRgba: maskBg,
            strokeRgba: ccFull,
            strokeWidth: 2.5
        )
        p.addCircle(cx: cx, cy: cy, radius: 10.0)
        p.paintPath(flags: NvSvgPicture.paintFill, fillRgba: Rgba.pack(250, 204, 21))
    }

    private static func emitRtlMirroring(into p: inout SvgPictureEncoder) {
        let fixedAmber = Rgba.pack(250, 204, 21)
        let fixedSlate = Rgba.pack(148, 163, 184, 110)
        let ccFull = Rgba.pack(0, 0, 0, 255)
        let ccMid = Rgba.pack(0, 0, 0, 185)

        // Heavy left-anchored directional chevron arrow (`x: 22..134`) so LTR vs RTL flip is unmistakable.
        p.addPolygon([
            (22, 44), (84, 44), (84, 22), (134, 70), (84, 118), (84, 96), (22, 96),
        ])
        p.paintPath(
            flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor | NvSvgPicture.paintStroke,
            fillRgba: ccFull,
            strokeRgba: fixedAmber,
            strokeWidth: 3.0
        )

        p.addRect(24, 16, 56, 12)
        p.paintPath(flags: NvSvgPicture.paintFill, fillRgba: fixedAmber)

        p.addRect(24, 112, 44, 12)
        p.paintPath(flags: NvSvgPicture.paintFill | NvSvgPicture.paintFillCurrentColor, fillRgba: ccMid)

        p.addCircle(cx: 284, cy: 70, radius: 7.0)
        p.paintPath(flags: NvSvgPicture.paintStroke, strokeRgba: fixedSlate, strokeWidth: 2.0)
    }
}

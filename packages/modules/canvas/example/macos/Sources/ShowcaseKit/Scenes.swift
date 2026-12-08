import CoreGraphics
import Foundation
import NativeViewHost

/// Builds validated flat `nv.res.draw_list` streams for every interactive showcase scene.
public enum CanvasSceneBuilder {
    /// Records the exact 12-op, 68-word (`272`-byte) canonical 96x96 cross-host parity fixture
    /// matching `packages/modules/canvas/src/parity.rs`.
    public static func encodeCanonicalParity96x96() -> (bytes: [UInt8], metrics: DrawListMetrics) {
        var enc = DrawListEncoder(capacityWords: 68)
        emitCanonicalParity96x96(into: &enc)
        return enc.finish()
    }

    /// Encodes the active scene for `config` within `size`.
    public static func encode(
        config: CanvasShowcaseConfig,
        size: CGSize = CanvasShowcaseConfig.defaultStageSize
    ) -> (bytes: [UInt8], metrics: DrawListMetrics) {
        let w = Float(max(1.0, (size.width.isFinite && size.width > 0) ? size.width : CanvasShowcaseConfig.defaultStageSize.width))
        let h = Float(max(1.0, (size.height.isFinite && size.height > 0) ? size.height : CanvasShowcaseConfig.defaultStageSize.height))
        var enc = DrawListEncoder(capacityWords: 160)
        let colors = config.palette.colors
        switch config.scene {
        case .primitives:
            paintPrimitives(into: &enc, width: w, height: h, colors: colors, config: config)
        case .telemetry:
            paintTelemetry(into: &enc, width: w, height: h, colors: colors, config: config)
        case .clipStack:
            paintClipStack(into: &enc, width: w, height: h, colors: colors, config: config)
        case .parity96:
            paintParity(into: &enc, width: w, height: h, colors: colors, config: config)
        }
        return enc.finish()
    }

    private static func scaled(
        _ x: Float,
        _ y: Float,
        width: Float,
        height: Float,
        zoom: Float
    ) -> (Float, Float) {
        let cx = width * 0.5
        let cy = height * 0.5
        return (cx + (x - cx) * zoom, cy + (y - cy) * zoom)
    }

    private static func paintGrid(into p: inout DrawListEncoder, width: Float, height: Float, color: UInt32) {
        let step: Float = 40.0
        var x = step
        while x < width {
            p.strokeLine(x, 8.0, x, height - 8.0, 1.0, color)
            x += step
        }
        var y = step
        while y < height {
            p.strokeLine(8.0, y, width - 8.0, y, 1.0, color)
            y += step
        }
    }

    private static func paintSteppedGradientBar(
        into p: inout DrawListEncoder,
        x: Float,
        y: Float,
        width: Float,
        height: Float,
        from start: (UInt8, UInt8, UInt8),
        to end: (UInt8, UInt8, UInt8),
        steps: Int = 12
    ) {
        guard steps > 0, width > 0, height > 0 else { return }
        let bandW = width / Float(steps)
        for i in 0 ..< steps {
            let t = steps == 1 ? 0.0 : Float(i) / Float(steps - 1)
            let r = UInt8((Float(start.0) + (Float(end.0) - Float(start.0)) * t).rounded())
            let g = UInt8((Float(start.1) + (Float(end.1) - Float(start.1)) * t).rounded())
            let b = UInt8((Float(start.2) + (Float(end.2) - Float(start.2)) * t).rounded())
            p.fillRect(x + Float(i) * bandW, y, bandW + 0.5, height, Rgba.pack(r, g, b))
        }
    }

    private static func paintPrimitives(
        into p: inout DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: CanvasShowcaseConfig
    ) {
        let zoom = config.zoom.scale
        let wash = colors.wash(opacity: config.clampedWashOpacity)
        let shift = Float(config.phaseStep % 8) * 10.0

        p.clear(colors.backdrop)
        paintGrid(into: &p, width: width, height: height, color: colors.grid)

        if config.clipEnabled {
            let insetX = width * 0.14
            let insetY = height * 0.14
            p.clipRect(insetX, insetY, max(1.0, width - insetX * 2.0), max(1.0, height - insetY * 2.0))
        }

        // Solid rect + stepped horizontal gradient strip + translucent alpha-blended overlap.
        let (rx, ry) = scaled(36.0, 28.0, width: width, height: height, zoom: zoom)
        p.fillRect(rx, ry, 140.0 * zoom, 84.0 * zoom, colors.surface)
        paintSteppedGradientBar(
            into: &p,
            x: rx + 10.0 * zoom,
            y: ry + 10.0 * zoom,
            width: 120.0 * zoom,
            height: 18.0 * zoom,
            from: colors.gradientStart,
            to: colors.gradientEnd
        )
        p.fillRect(rx + 22.0 * zoom, ry + 34.0 * zoom, 132.0 * zoom, 46.0 * zoom, wash)

        // Rounded card + animated progress pill + transformed rotating polygon path.
        let (cardX, cardY) = scaled(208.0, 26.0, width: width, height: height, zoom: zoom)
        p.fillRoundedRect(cardX, cardY, 196.0 * zoom, 104.0 * zoom, 14.0 * zoom, colors.secondary)
        p.fillRoundedRect(
            cardX + 14.0 * zoom,
            cardY + 16.0 * zoom,
            (96.0 + shift * 0.6) * zoom,
            24.0 * zoom,
            8.0 * zoom,
            colors.accent
        )

        // Rotated diamond polygon path demonstrating affine coordinate transform.
        let angle = Float(config.phaseStep) * 0.35
        let cosA = cos(angle)
        let sinA = sin(angle)
        let polyCenterX = cardX + 152.0 * zoom
        let polyCenterY = cardY + 68.0 * zoom
        let basePoly: [(Float, Float)] = [(0, -22), (22, 0), (0, 22), (-22, 0), (0, -22)]
        let transformedPoly = basePoly.map { (lx, ly) -> (Float, Float) in
            let sx = lx * zoom
            let sy = ly * zoom
            return (polyCenterX + sx * cosA - sy * sinA, polyCenterY + sx * sinA + sy * cosA)
        }
        p.strokePolyline(transformedPoly, 2.5 * zoom, colors.accent)

        // Concentric circles pulsing with phaseStep.
        let (cx, cy) = scaled(516.0, 92.0, width: width, height: height, zoom: zoom)
        p.fillCircle(cx, cy, (46.0 + Float(config.phaseStep % 4) * 3.0) * zoom, wash)
        p.fillCircle(cx, cy, 30.0 * zoom, colors.primary)
        p.fillCircle(cx + 12.0 * zoom, cy - 10.0 * zoom, 10.0 * zoom, colors.accent)

        // Multi-segment polyline wave + 1-point round dot vertex markers.
        var wave: [(Float, Float)] = []
        wave.reserveCapacity(8)
        for idx in 0 ..< 8 {
            let t = Float(idx)
            let phase = t * 0.85 + Float(config.phaseStep) * 0.65
            let bx = 42.0 + t * 78.0
            let by = 202.0 + sin(phase) * 34.0
            wave.append(scaled(bx, by, width: width, height: height, zoom: zoom))
        }
        p.strokePolyline(wave, 3.0 * zoom, colors.primary)
        for pt in wave {
            p.strokePolyline([pt], 7.0 * zoom, colors.accent)
        }

        // Reference line.
        let (lx0, ly0) = scaled(36.0, 252.0, width: width, height: height, zoom: zoom)
        let (lx1, ly1) = scaled(604.0, 252.0, width: width, height: height, zoom: zoom)
        p.strokeLine(lx0, ly0, lx1, ly1, 2.0 * zoom, colors.secondary)

        if config.clipEnabled {
            p.restoreClip()
            p.fillRect(12.0, 12.0, 16.0, 16.0, colors.accent)
        }
    }

    private static func paintTelemetry(
        into p: inout DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: CanvasShowcaseConfig
    ) {
        let zoom = config.zoom.scale
        var samples: [Float] = []
        samples.reserveCapacity(24)
        for i in 0 ..< 24 {
            let t = (Float(i) + Float(config.phaseStep)) * 0.45
            samples.append(50.0 + sin(t) * 28.0 * zoom + cos(t * 0.37) * 14.0)
        }
        paintSparkline(
            into: &p,
            samples: samples,
            width: width,
            height: height,
            strokeColor: colors.primary,
            backgroundColor: colors.backdrop,
            peakBarColor: colors.wash(opacity: config.clampedWashOpacity)
        )
        if config.clipEnabled {
            let clipY = min(24.0, height * 0.2)
            p.clipRect(width * 0.2, clipY, max(1.0, width * 0.6), max(1.0, height - clipY * 2.0))
        }
        for band in 0 ..< 4 {
            let bx = 64.0 + Float(band) * 140.0 + Float(config.phaseStep % 5) * 8.0
            let by = 52.0 + Float(band) * 44.0
            p.fillCircle(bx, by, 7.0 * zoom, colors.accent)
        }
        if config.clipEnabled {
            p.restoreClip()
        }
    }

    private static func paintSparkline(
        into p: inout DrawListEncoder,
        samples: [Float],
        width: Float,
        height: Float,
        strokeColor: UInt32,
        backgroundColor: UInt32,
        peakBarColor: UInt32
    ) {
        let padX = min(12.0, max(4.0, width * 0.04))
        let padY = min(12.0, max(4.0, height * 0.14))
        let plotW = max(1.0, width - padX * 2.0)
        let plotH = max(1.0, height - padY * 2.0)
        let gridColor = Rgba.pack(148, 163, 184, 52)
        let baselineColor = Rgba.pack(148, 163, 184, 90)

        p.clear(Rgba.pack(0, 0, 0, 0))
        p.fillRoundedRect(0.0, 0.0, width, height, min(8.0, height * 0.25), backgroundColor)
        p.clipRect(1.0, 1.0, max(1.0, width - 2.0), max(1.0, height - 2.0))

        let midY = padY + plotH * 0.5
        p.strokeLine(padX, padY, padX + plotW, padY, 1.0, gridColor)
        p.strokeLine(padX, midY, padX + plotW, midY, 1.0, gridColor)
        p.strokeLine(padX, padY + plotH, padX + plotW, padY + plotH, 1.0, baselineColor)

        let finite = samples.filter(\.isFinite)
        guard finite.count >= 2 else {
            p.restoreClip()
            return
        }
        let minV = finite.min() ?? 0.0
        let maxV = finite.max() ?? 1.0
        let span = Double(maxV) - Double(minV)
        let denom = Float(finite.count - 1)
        var points: [(Float, Float)] = []
        points.reserveCapacity(finite.count)
        for (idx, val) in finite.enumerated() {
            let t = Float(idx) / denom
            let norm: Float = abs(span) <= Double(Float.ulpOfOne)
                ? 0.5
                : Float(max(0.0, min(1.0, (Double(val) - Double(minV)) / span)))
            points.append((padX + t * plotW, padY + (1.0 - norm) * plotH))
        }
        if let last = points.last {
            let barW = min(10.0, max(3.0, plotW / Float(finite.count)))
            let barH = max(2.0, padY + plotH - last.1)
            p.fillRect(max(padX, last.0 - barW * 0.5), last.1, barW, barH, peakBarColor)
            p.strokePolyline(points, 2.0, strokeColor)
            p.fillCircle(last.0, last.1, 3.5, strokeColor)
        }
        p.restoreClip()
    }

    private static func paintClipStack(
        into p: inout DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: CanvasShowcaseConfig
    ) {
        let zoom = config.zoom.scale
        let offset = Float(config.phaseStep % 6) * 12.0
        let wash = colors.wash(opacity: config.clampedWashOpacity)

        p.clear(colors.backdrop)

        // Depth 1 aperture.
        let pad1 = min(60.0, max(10.0, 24.0 / zoom))
        p.clipRect(pad1, pad1, max(1.0, width - pad1 * 2.0), max(1.0, height - pad1 * 2.0))
        p.fillRect(0.0, 0.0, width, height, colors.surface)
        for i in 0 ..< 14 {
            let x = -40.0 + Float(i) * 52.0 + offset
            p.strokeLine(x, 0.0, x + 120.0, height, 2.0, colors.grid)
        }

        // Depth 2 aperture.
        let extra: Float = config.clipEnabled ? 46.0 : 22.0
        let pad2 = pad1 + extra
        p.clipRect(pad2, pad2, max(1.0, width - pad2 * 2.0), max(1.0, height - pad2 * 2.0))
        p.fillRoundedRect(0.0, 0.0, width, height, 20.0, wash)
        p.fillCircle(width * 0.5, height * 0.5, 96.0 * zoom, colors.primary)
        p.fillCircle(width * 0.5 + (offset - 24.0), height * 0.5, 46.0 * zoom, colors.secondary)
        p.restoreClip()

        // Depth 1 corner badge.
        p.fillRoundedRect(pad1 + 10.0, pad1 + 10.0, 56.0, 22.0, 6.0, colors.accent)
        p.restoreClip()

        // Outer frame corners proving full restore.
        p.fillRect(4.0, 4.0, 12.0, 12.0, colors.primary)
        p.fillRect(width - 16.0, height - 16.0, 12.0, 12.0, colors.accent)
    }

    private static func paintParity(
        into p: inout DrawListEncoder,
        width: Float,
        height: Float,
        colors: PaletteColors,
        config: CanvasShowcaseConfig
    ) {
        emitCanonicalParity96x96(into: &p)
        let x0: Float = 112.0
        let panelW = max(1.0, width - x0 - 16.0)
        let panelH = max(1.0, height - 32.0)
        if config.clipEnabled {
            p.clipRect(x0, 16.0, panelW, panelH)
        }
        p.fillRoundedRect(x0, 16.0, panelW, panelH, 12.0, colors.surface)
        let barCount = 6
        let zoom = config.zoom.scale
        let slotW = max(1.0, panelW - 40.0) / Float(barCount)
        let maxBarH = max(1.0, height - 64.0)
        let minBarH = min(18.0, maxBarH)
        for i in 0 ..< barCount {
            let bx = x0 + 20.0 + Float(i) * slotW
            let phaseH = 36.0 + Float((UInt32(i) + config.phaseStep) % 6) * 26.0
            let bh = min(max(minBarH, phaseH * zoom), maxBarH)
            let by = height - 28.0 - bh
            let col = i.isMultiple(of: 2) ? colors.primary : colors.secondary
            p.fillRoundedRect(bx, by, min(34.0, max(1.0, slotW - 4.0)), bh, 6.0, col)
        }
        if config.clipEnabled {
            p.restoreClip()
        }
    }

    private static func emitCanonicalParity96x96(into p: inout DrawListEncoder) {
        p.clear(Rgba.pack(10, 20, 30))
        p.fillRect(4, 4, 24, 24, Rgba.pack(220, 38, 38))
        p.fillRoundedRect(34, 4, 24, 24, 6, Rgba.pack(16, 185, 129))
        p.fillCircle(76, 16, 10, Rgba.pack(37, 99, 235))
        p.fillRect(4, 30, 24, 8, Rgba.pack(255, 255, 255, 128))
        p.strokeLine(4, 42, 92, 42, 4, Rgba.pack(245, 158, 11))
        p.strokePolyline([(6, 62), (48, 52), (90, 62)], 4, Rgba.pack(236, 72, 153))
        p.strokePolyline([(84, 80)], 6, Rgba.pack(251, 146, 60))
        p.clipRect(10, 70, 30, 20)
        p.fillRect(0, 70, 70, 20, Rgba.pack(255, 255, 255))
        p.restoreClip()
        p.fillRect(52, 74, 16, 12, Rgba.pack(56, 189, 248))
    }
}

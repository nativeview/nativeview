import CNvAbi
import CoreText
import Foundation
import NativeViewAppleCore
import NativeViewHost
import NativeViewHostAbi
import SwiftUI

// MARK: - Scene Text & Compiled Paragraph Rendering

extension NvSceneRenderer {
    /// Decodes an `nv.res.text` resource (`""` when unset, unavailable, or malformed).
    static func resolveTextRes(
        _ resourceId: UInt32, scene: NvScene, store: NvSceneStore
    ) -> String {
        guard resourceId != 0 else { return "" }
        return (store.withFlatResource(resourceId, kind: NvTextRes.kind, in: scene) {
            NvTextRes.decode($0)
        } ?? nil) ?? ""
    }

    /// Decodes the `nv.res.font_variations` (`features == false`) or `nv.res.font_features`
    /// resource `resourceId` (`[]` when none or malformed).
    static func resolveFontSettings(
        _ resourceId: UInt32, features: Bool, scene: NvScene, store: NvSceneStore
    ) -> [NvOpenTypeSetting] {
        let kind = features ? NvFontSettingsView.featuresKind : NvFontSettingsView.variationsKind
        guard resourceId != 0 else { return [] }
        return (store.withFlatResource(resourceId, kind: kind, in: scene) {
            NvFontSettingsView.decodeSettings($0, features: features)
        } ?? nil) ?? []
    }

    /// `style`'s decoded `(variations, features)`.
    static func resolveFontSettings(
        _ style: NvTextStyle, scene: NvScene, store: NvSceneStore
    ) -> (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]) {
        (resolveFontSettings(style.fontVariations, features: false, scene: scene, store: store),
         resolveFontSettings(style.fontFeatures, features: true, scene: scene, store: store))
    }

    public static func swiftUIWeight(_ w: UInt16) -> Font.Weight {
        switch w {
        case ..<150: .ultraLight; case ..<250: .thin; case ..<350: .light; case ..<450: .regular
        case ..<550: .medium; case ..<650: .semibold; case ..<750: .bold; case ..<850: .heavy; default: .black
        }
    }

    private static func resolveRunFont(
        _ run: NvTextRun, style: NvTextStyle, scene: NvScene, store: NvSceneStore
    ) -> (size: CGFloat, italic: Bool, family: String, variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]) {
        let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
        let rf = resolveTextRes(run.font_family, scene: scene, store: store)
        return (
            fs,
            UInt32(run.font_style) != NV_FONT_STYLE_NORMAL,
            rf.isEmpty ? style.fontFamily : rf,
            resolveFontSettings(run.font_variations, features: false, scene: scene, store: store),
            resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
        )
    }

    static func drawParagraph(
        _ scene: NvScene, span: NvParagraphSpan, style: NvTextStyle,
        settings: (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]),
        store: NvSceneStore, in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        guard rect.width > 0, rect.height > 0, span.text_len > 0 else { return }
        guard let runs = scene.paragraphRuns(for: span), !runs.isEmpty else {
            if let text = scene.paragraphTextString(for: span), !text.isEmpty {
                drawText(text, style: style, settings: settings, in: rect, into: &ctx)
            }
            return
        }
        if runs.count == 1, let piece = scene.runTextString(for: runs[0], in: span), !piece.isEmpty,
           (UInt32(runs[0].run_flags) & (NV_TEXT_RUN_FLAG_HIDDEN | 1)) == 0,
           (runs[0].background >> 24) == 0
        {
            let run = runs[0]
            let nvColor = NvColor(Rgba(packed: run.color))
            let decoLine = NvTextDecorationLine(run: run)
            let hasVisibleDeco = run.text_decoration != 0 && (decoLine.color.map { ($0 >> 24) != 0 } ?? false)
            guard nvColor != nil || hasVisibleDeco else { return }
            let rf = resolveRunFont(run, style: style, scene: scene, store: store)
            let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
            case NV_LINE_HEIGHT_POINTS: .points
            case NV_LINE_HEIGHT_PERCENT: .percent
            default: .auto
            }
            let runSpec = NvTypographySpec(
                fontFamily: rf.family, fontSize: rf.size, fontWeight: run.font_weight, italic: rf.italic,
                letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                lineHeightUnit: lhUnit, lineHeight: run.line_height.isFinite ? run.line_height : 0,
                maxLines: span.max_lines > 0 ? Int(span.max_lines) : style.maxLines,
                align: NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align,
                baseDirection: span.base_direction, decoration: UInt32(run.text_decoration),
                decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? style.decorationStyle,
                decorationLine: decoLine,
                whiteSpace: NvWhiteSpace(rawValue: UInt32(span.white_space)) ?? style.whiteSpace,
                wordBreak: NvWordBreak(rawValue: UInt32(span.word_break)) ?? style.wordBreak,
                overflowWrap: NvOverflowWrap(rawValue: UInt32(span.overflow_wrap)) ?? style.overflowWrap,
                fontVariations: rf.variations, fontFeatures: rf.features,
                baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
            )
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.draw(text: piece, spec: runSpec, color: nvColor, in: rect, into: cg)
            }
            return
        }
        let needsCoreText = runs.contains { run in
            let custom = withUnsafePointer(to: run) { nv_apple_text_decoration_custom_lines(nv_apple_text_run_decoration($0), true) }
            let doubled = run.text_decoration != 0 && UInt32(run.text_decoration_style) == NvTextDecorationStyle.double.rawValue
            let isPh = (UInt32(run.run_flags) & 1) != 0
            let shifted = run.baseline_shift != 0 && run.baseline_shift.isFinite
            return isPh || shifted || custom != 0 || doubled
        }
        if needsCoreText {
            var ctRuns: [NvTypographyEngine.StyledParagraphRun] = []
            ctRuns.reserveCapacity(runs.count)
            let cs = CGColorSpaceCreateDeviceRGB()
            let cgCol: (NvColor?) -> CGColor = { c in
                guard let c else { return CGColor(red: 0, green: 0, blue: 0, alpha: 0) }
                return CGColor(colorSpace: cs, components: [CGFloat(c.red), CGFloat(c.green), CGFloat(c.blue), CGFloat(c.alpha)])
                    ?? CGColor(red: 0, green: 0, blue: 0, alpha: 0)
            }
            let fallbackFont = NvTypographyEngine.shared.font(size: style.fontSize, weight: style.fontWeight, italic: style.italic, family: style.fontFamily)
                ?? CTFontCreateUIFontForLanguage(.system, style.fontSize, nil)!
            for run in runs {
                if (UInt32(run.run_flags) & 1) != 0 {
                    let pw = run.font_size.isFinite && run.font_size > 0 ? CGFloat(run.font_size) : 0
                    let ph = run.line_height.isFinite && run.line_height > 0 ? CGFloat(run.line_height) : 0
                    ctRuns.append(NvTypographyEngine.StyledParagraphRun(
                        text: "\u{FFFC}", font: fallbackFont, color: cgCol(nil), background: nil,
                        decoration: NvAppleTextDecoration(), letterSpacing: 0, baselineShift: 0,
                        placeholderSize: CGSize(width: pw, height: ph), placeholderAlign: run.line_height_unit
                    ))
                    continue
                }
                guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
                let rf = resolveRunFont(run, style: style, scene: scene, store: store)
                let font = NvTypographyEngine.shared.font(
                    size: rf.size, weight: run.font_weight, italic: rf.italic, family: rf.family,
                    variations: rf.variations, features: rf.features
                ) ?? fallbackFont
                let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
                let fg = hidden ? CGColor(red: 0, green: 0, blue: 0, alpha: 0) : cgCol(NvColor(Rgba(packed: run.color)))
                let bgNv = NvColor(Rgba(packed: run.background))
                let bg: CGColor? = (!hidden && bgNv != nil) ? cgCol(bgNv) : nil
                ctRuns.append(NvTypographyEngine.StyledParagraphRun(
                    text: piece, font: font, color: fg, background: bg,
                    decoration: hidden ? NvAppleTextDecoration() : withUnsafePointer(to: run) { nv_apple_text_run_decoration($0) },
                    letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                    baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
                ))
            }
            let align = NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align
            let maxLines = span.max_lines > 0 ? Int(span.max_lines) : style.maxLines
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.drawStyledParagraph(
                    runs: ctRuns, align: align, baseDirection: span.base_direction, maxLines: maxLines, in: rect, into: cg
                )
            }
            return
        }
        var attributed = AttributedString()
        for run in runs {
            guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
            var seg = AttributedString(piece)
            let rf = resolveRunFont(run, style: style, scene: scene, store: store)
            if (!rf.family.isEmpty || !rf.variations.isEmpty || !rf.features.isEmpty),
               let ct = NvTypographyEngine.shared.font(
                   size: rf.size, weight: run.font_weight, italic: rf.italic, family: rf.family,
                   variations: rf.variations, features: rf.features
               )
            {
                seg.font = Font(ct)
            } else {
                var font = Font.system(size: rf.size, weight: swiftUIWeight(run.font_weight))
                if rf.italic { font = font.italic() }
                seg.font = font
            }
            let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
            seg.foregroundColor = hidden ? .clear : (color(NvColor(Rgba(packed: run.color))) ?? .clear)
            if !hidden, let bg = color(NvColor(Rgba(packed: run.background))) {
                seg.backgroundColor = bg
            }
            if !hidden {
                let lineColor = NvTextDecorationLine(run: run).color.flatMap { color(NvColor(Rgba(packed: $0))) ?? .clear }
                let lineStyle: Text.LineStyle = switch NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid {
                case .dotted: Text.LineStyle(pattern: .dot, color: lineColor)
                case .dashed: Text.LineStyle(pattern: .dash, color: lineColor)
                case .solid, .double, .wavy: Text.LineStyle(pattern: .solid, color: lineColor)
                }
                if UInt32(run.text_decoration) & NvTextDecoration.underline != 0 { seg.underlineStyle = lineStyle }
                if UInt32(run.text_decoration) & NvTextDecoration.lineThrough != 0 { seg.strikethroughStyle = lineStyle }
            }
            if run.letter_spacing != 0 && run.letter_spacing.isFinite { seg.kern = CGFloat(run.letter_spacing) }
            if run.baseline_shift != 0 && run.baseline_shift.isFinite { seg.baselineOffset = CGFloat(run.baseline_shift) }
            attributed.append(seg)
        }
        guard !attributed.characters.isEmpty else { return }
        let resolved = ctx.resolve(Text(attributed))
        var box = rect
        let maxLines = span.max_lines > 0 ? Int(span.max_lines) : style.maxLines
        if maxLines > 0 {
            let lineH = max(style.fontSize * 1.25, NvTypographyEngine.shared.measure(
                text: "Ag", spec: NvTypographySpec(textStyle: style), maxWidth: .infinity
            ).height)
            box.size.height = min(box.height, lineH * CGFloat(maxLines))
        }
        let align = NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align
        let used = resolved.measure(in: box.size)
        box.origin.x += max(0, box.width - used.width)
            * NvTypographyEngine.alignFraction(align, baseDirection: span.base_direction)
        box.size.width = min(box.width, max(used.width, 1))
        ctx.draw(resolved, in: box)
    }

    /// Paints text through the exact `NvTypographyEngine` CoreText pipeline used by
    /// `NvCoreTextMeasurer` (honoring `fontFamily`, `letterSpacing`, `lineHeight`, `maxLines`,
    /// `textDecoration`, and CSS wrapping modes identically).
    static func drawText(
        _ text: String, style: NvTextStyle, settings: (variations: [NvOpenTypeSetting], features: [NvOpenTypeSetting]),
        in rect: CGRect, into ctx: inout GraphicsContext
    ) {
        let hasVisibleDeco = style.decoration != 0 && (style.decorationLine.color.map { ($0 >> 24) != 0 } ?? false)
        guard (style.color != nil || hasVisibleDeco), rect.width > 0, rect.height > 0 else { return }
        let spec = NvTypographySpec(textStyle: style, fontVariations: settings.variations, fontFeatures: settings.features)
        ctx.withCGContext { cg in
            NvTypographyEngine.shared.draw(text: text, spec: spec, color: style.color, in: rect, into: cg)
        }
    }
}

import CNvAbi
import CoreText
import Foundation
import NativeViewHost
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
           (UInt32(runs[0].run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) == 0,
           (runs[0].background >> 24) == 0
        {
            // Render single-run compiled paragraphs directly from the run + span so inline-child,
            // `:hover`, decoration, letter-spacing, font-family, and RTL `base_direction` match
            // CoreText measurement 1-to-1 instead of dropping back to the root `style`.
            let run = runs[0]
            guard let nvColor = NvColor(Rgba(packed: run.color)) else { return }
            let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
            let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
            let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
            let lhUnit: LengthValue.Unit = switch UInt32(run.line_height_unit) {
            case NV_LINE_HEIGHT_POINTS: .points
            case NV_LINE_HEIGHT_PERCENT: .percent
            default: .auto
            }
            let runSpec = NvTypographySpec(
                fontFamily: runFamily.isEmpty ? style.fontFamily : runFamily,
                fontSize: CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize)),
                fontWeight: run.font_weight,
                italic: UInt32(run.font_style) != NV_FONT_STYLE_NORMAL,
                letterSpacing: run.letter_spacing.isFinite ? CGFloat(run.letter_spacing) : 0,
                lineHeightUnit: lhUnit,
                lineHeight: run.line_height.isFinite ? run.line_height : 0,
                maxLines: span.max_lines > 0 ? Int(span.max_lines) : style.maxLines,
                align: NvTextAlign(rawValue: UInt32(span.text_align)) ?? style.align,
                baseDirection: span.base_direction,
                decoration: UInt32(run.text_decoration),
                decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? style.decorationStyle,
                whiteSpace: NvWhiteSpace(rawValue: UInt32(span.white_space)) ?? style.whiteSpace,
                wordBreak: NvWordBreak(rawValue: UInt32(span.word_break)) ?? style.wordBreak,
                overflowWrap: NvOverflowWrap(rawValue: UInt32(span.overflow_wrap)) ?? style.overflowWrap,
                fontVariations: runVariations,
                fontFeatures: runFeatures,
                baselineShift: run.baseline_shift.isFinite ? CGFloat(run.baseline_shift) : 0
            )
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.draw(text: piece, spec: runSpec, color: nvColor, in: rect, into: cg)
            }
            return
        }
        let needsCoreTextDeco = runs.contains { run in
            let d = UInt32(run.text_decoration)
            let st = NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid
            return d != 0 && ((d & NvTextDecoration.overline) != 0 || st == .double || st == .wavy)
        }
        if needsCoreTextDeco {
            var ctRuns: [NvTypographyEngine.StyledParagraphRun] = []
            ctRuns.reserveCapacity(runs.count)
            let cs = CGColorSpaceCreateDeviceRGB()
            let cgCol: (NvColor?) -> CGColor = { c in
                guard let c else { return CGColor(red: 0, green: 0, blue: 0, alpha: 0) }
                return CGColor(colorSpace: cs, components: [CGFloat(c.red), CGFloat(c.green), CGFloat(c.blue), CGFloat(c.alpha)])
                    ?? CGColor(red: 0, green: 0, blue: 0, alpha: 0)
            }
            for run in runs {
                guard let piece = scene.runTextString(for: run, in: span), !piece.isEmpty else { continue }
                let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
                let italic = UInt32(run.font_style) != NV_FONT_STYLE_NORMAL
                let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
                let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
                let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
                let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
                let font = NvTypographyEngine.shared.font(
                    size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily,
                    variations: runVariations, features: runFeatures
                ) ?? CTFontCreateUIFontForLanguage(.system, fs, nil)!
                let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
                let fg = hidden ? CGColor(red: 0, green: 0, blue: 0, alpha: 0) : cgCol(NvColor(Rgba(packed: run.color)))
                let bgNv = NvColor(Rgba(packed: run.background))
                let bg: CGColor? = (!hidden && bgNv != nil) ? cgCol(bgNv) : nil
                ctRuns.append(NvTypographyEngine.StyledParagraphRun(
                    text: piece, font: font, color: fg, background: bg,
                    decoration: UInt32(run.text_decoration),
                    decorationStyle: NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid,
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
            let fs = CGFloat(run.font_size > 0 && run.font_size.isFinite ? run.font_size : Float(style.fontSize))
            let italic = UInt32(run.font_style) != NV_FONT_STYLE_NORMAL
            let runFamily = resolveTextRes(run.font_family, scene: scene, store: store)
            let effectiveFamily = runFamily.isEmpty ? style.fontFamily : runFamily
            let runVariations = resolveFontSettings(run.font_variations, features: false, scene: scene, store: store)
            let runFeatures = resolveFontSettings(run.font_features, features: true, scene: scene, store: store)
            if (!effectiveFamily.isEmpty || !runVariations.isEmpty || !runFeatures.isEmpty),
               let ct = NvTypographyEngine.shared.font(
                   size: fs, weight: run.font_weight, italic: italic, family: effectiveFamily,
                   variations: runVariations, features: runFeatures
               )
            {
                seg.font = Font(ct)
            } else {
                var font = Font.system(size: fs, weight: swiftUIWeight(run.font_weight))
                if italic { font = font.italic() }
                seg.font = font
            }
            let hidden = (UInt32(run.run_flags) & NV_TEXT_RUN_FLAG_HIDDEN) != 0
            seg.foregroundColor = hidden ? .clear : (color(NvColor(Rgba(packed: run.color))) ?? .clear)
            if !hidden, let bg = color(NvColor(Rgba(packed: run.background))) {
                seg.backgroundColor = bg
            }
            let lineStyle: Text.LineStyle = switch NvTextDecorationStyle(rawValue: UInt32(run.text_decoration_style)) ?? .solid {
            case .dotted: Text.LineStyle(pattern: .dot)
            case .dashed: Text.LineStyle(pattern: .dash)
            case .wavy: Text.LineStyle(pattern: .dashDot)
            case .solid, .double: .single
            }
            if UInt32(run.text_decoration) & NvTextDecoration.underline != 0 { seg.underlineStyle = lineStyle }
            if UInt32(run.text_decoration) & NvTextDecoration.lineThrough != 0 { seg.strikethroughStyle = lineStyle }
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
        guard let textColor = style.color, rect.width > 0, rect.height > 0 else { return }
        let spec = NvTypographySpec(textStyle: style, fontVariations: settings.variations, fontFeatures: settings.features)
        ctx.withCGContext { cg in
            NvTypographyEngine.shared.draw(text: text, spec: spec, color: textColor, in: rect, into: cg)
        }
    }
}

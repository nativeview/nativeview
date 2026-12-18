#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSelectApple
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.select` node in surface coordinates.
public typealias NvSelectDescriptor = NvControlDescriptor<NvSelectModel>

extension NvSelectModel: NvControlModel {}

extension NvControlDescriptor where Model == NvSelectModel {
    /// Corner radius clamped to `NvSelectModel.popupMaxRadiusPx` for popup menu presentation.
    public var popupCornerRadius: CGFloat {
        let triggerRadius = borderRadius > 0
            ? NvOverlayGeometry.clampedCornerRadius(borderRadius, in: frame.size)
            : CGFloat(NvSelectModel.cornerRadiusPx)
        return CGFloat(NvSelectModel.clampedPopupCornerRadius(Double(triggerRadius)))
    }
}

/// The native trigger the overlay mounts: a SwiftUI `Menu` labelled with the display text and a
/// chevron. The leaf measurer probes this same view, so the layout box is the drawn trigger.
internal struct NvSwiftUISelectMenu: View {
    let model: NvSelectModel
    let cornerRadius: CGFloat
    let onSelect: @MainActor (Int) -> Void

    var body: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        Menu {
            ForEach(Array(model.options.enumerated()), id: \.offset) { idx, opt in
                Button {
                    onSelect(idx)
                } label: {
                    if model.validSelectedIndex == idx {
                        Label(opt.label, systemImage: "checkmark")
                    } else {
                        Text(opt.label)
                    }
                }
                .disabled(opt.disabled)
            }
        } label: {
            HStack(spacing: 6) {
                Text(model.displayText)
                    .lineLimit(1)
                    .foregroundStyle(model.isShowingPlaceholder ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.caption2)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .menuIndicator(.hidden)
        .contentShape(RoundedRectangle(cornerRadius: cornerRadius))
        #else
        Text(model.displayText)
        #endif
    }
}

// MARK: - SwiftUI Native Select View

internal struct NvSwiftUISelectView: View {
    let descriptor: NvSelectDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchSelection(_ index: Int) {
        guard !descriptor.isDisabled,
              index >= 0,
              index < descriptor.model.options.count,
              !descriptor.model.options[index].disabled
        else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvSelectTables.Select.key,
                event: NvSelectTables.Select.Event.change.rawValue,
                p0: UInt32(index)
            )
        ))
    }

    private var resolvedTint: Color? {
        NvSceneRenderer.color(NvColor(descriptor.model.tint ?? NvSelectModel.defaultTintColor))
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.displayText

        let base = NvSwiftUISelectMenu(
            model: descriptor.model, cornerRadius: descriptor.popupCornerRadius, onSelect: dispatchSelection)
            .tint(resolvedTint)
            .disabled(descriptor.isDisabled)
            .frame(width: frame.width, height: frame.height, alignment: .leading)
            .environment(\.layoutDirection, descriptor.isRtl ? .rightToLeft : .leftToRight)
            .nvOverlayChrome(
                backgroundColor: descriptor.resolvedBackground,
                borderColor: descriptor.borderColor,
                borderWidth: descriptor.borderWidth,
                cornerRadius: radius
            )
            .accessibilityValue(Text(a11yVal))
            .nvOverlayAccessibility(label: descriptor.accessibilityLabel, hint: descriptor.accessibilityHint)
            .accessibilityHidden(descriptor.accessibilityHidden)

        let content = ZStack {
            base
            if descriptor.isDisabled {
                Color.clear.nvAbsorbDisabledHits(width: frame.width, height: frame.height)
            }
        }

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                content.offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.select`
/// (`NvSelectTables.Select.key`) nodes with native `SwiftUI.Picker` (`.pickerStyle(.menu)`),
/// dispatching `SelectEvent::Change` with the chosen option index in `p0` and deferring
/// whenever visual children exist.
public final class NvSelectOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvSelectTables.Select.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(visionOS)
        true
        #else
        false
        #endif
    }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    private let nativeProbe = NvNativeLeafProbe()

    /// Sizes the trigger to the real SwiftUI `Menu` trigger (``NvSwiftUISelectMenu``) showing the
    /// widest of its option labels (`sizing_labels`), and its placeholder while unselected, so the
    /// layout box is the drawn control at the platform's own control height. Off the main thread
    /// it falls back to the Rust `SelectMeasureHook` content rule at the last native height.
    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        if input.hasVisualChildren { return nil }
        let fontSize = input.hasExplicitFontSize && input.font_size.isFinite && input.font_size > 0
            ? input.font_size : Float(NvSelectModel.fontSizePx)
        let fontWeight = input.hasExplicitFontWeight && input.font_weight > 0 ? input.font_weight : 400
        // The widest label (by text width) and the tallest line among all trigger labels.
        var widest = (label: "", width: CGFloat(0), height: CGFloat(0))
        for label in Self.triggerLabels(input) {
            let size = textMeasurer.measure(label, fontSize: fontSize, fontWeight: fontWeight)
            let width = size.width.rounded(.up)
            if width > widest.width { (widest.label, widest.width) = (label, width) }
            widest.height = max(widest.height, size.height.rounded(.up))
        }
        let text = widest
        let minWidth = CGFloat(NvSelectModel.minWidthPx)
        return nativeProbe.measure(
            input,
            key: text.label,
            defaultHeight: CGFloat(NvSelectModel.defaultHeightPx),
            probe: {
                let trigger = NvSwiftUISelectMenu(
                    model: NvSelectModel(placeholder: text.label),
                    cornerRadius: CGFloat(NvSelectModel.cornerRadiusPx),
                    onSelect: { _ in })
                return NvNativeLeafProbe.idealSize(of: trigger).map {
                    NvNativeLeafBox(width: max($0.width, minWidth), height: $0.height, minWidth: minWidth)
                }
            },
            fallback: { minHeight in
                let paddingX = Double(NvLeafMeasureInput.clampNonNeg(input.padding_x))
                let paddingY = NvLeafMeasureInput.clampNonNeg(input.padding_y)
                let borderWidth = NvLeafMeasureInput.clampNonNeg(input.border_width)
                return input.measureClampedBox(
                    defaultWidth: CGFloat(NvSelectModel.preferredTriggerWidth(
                        textWidth: Double(text.width), paddingX: paddingX, borderWidth: Double(borderWidth))),
                    defaultHeight: max(minHeight, text.height + paddingY + borderWidth * 2),
                    minWidth: minWidth)
            })
    }

    /// Every non-empty label the trigger must fit: each `sizing_labels` line (every option label;
    /// measurers cannot see the options resource), and the placeholder while no option is selected.
    /// Mirrors C++ `nv::select::for_each_trigger_label`.
    static func triggerLabels(_ input: NvLeafMeasureInput) -> [String] {
        let lines = input.rowString(NvSelectTables.Select.sizingLabels)
        let options = lines.isEmpty ? [] : lines.split(separator: "\n", omittingEmptySubsequences: false)
        var labels = options.filter { !$0.isEmpty }.map(String.init)
        let selected = Int32(bitPattern: input.rowBits(NvSelectTables.Select.selectedIndex, fallback: UInt32.max))
        if selected < 0 || Int(selected) >= options.count {
            let placeholder = input.rowString(NvSelectTables.Select.placeholder)
            if !placeholder.isEmpty { labels.append(placeholder) }
        }
        return labels
    }

    public func makeDescriptor(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int,
        nodeId: NodeId,
        borderBox: CGRect,
        visibleClip: CGRect?,
        opacity: Double
    ) -> NvAnyOverlayDescriptor? {
        if tables.hasVisualChildren(nodeIndex) { return nil }
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        guard let model = NvSelectModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { tables.flatResource($0, kind: $1) }
        ) else { return nil }

        return NvSelectDescriptor.overlay(
            tableKey: tableKey,
            tables: tables,
            nodeIndex: nodeIndex,
            nodeId: nodeId,
            borderBox: borderBox,
            visibleClip: visibleClip,
            opacity: opacity,
            model: model
        )
    }

    public func paintFallback(_ paintContext: NvSwiftUIPaintContext, into context: inout GraphicsContext) {
        let tables = paintContext.tables
        let idx = paintContext.nodeIndex
        if tables.hasVisualChildren(idx) { return }
        guard let decoded = NvSelectModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { id, kind in
                tables.flatResource(id, kind: kind) ?? paintContext.store.flatResource(id, kind: kind, in: tables.scene)
            }
        ) else { return }

        let effectiveDisabled = decoded.disabled || tables.isSubtreeDisabled(idx)
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(idx)) == nvLayoutDirRtl
        let rect = paintContext.rect
        let inner = tables.contentRect(idx, borderBox: rect)
        let bgFillColor = NvSceneRenderer.resolveBackgroundColor(tables, idx, store: paintContext.store)
        let hasExplicitBg = bgFillColor != nil || tables.backgroundFillResourceId(idx) != 0
        let borderColor = tables.borderColor(idx)
        let borderWidth = tables.borderWidth(idx)
        let borderRadius = tables.borderRadius(idx)
        let explicitZero = tables.hasExplicitZeroBorderRadius(idx)
        let nodeOpacity = tables.opacity(idx)
        let explicitTextColor: NvColor? = tables.typography.flatMap { typo in
            tables.scene.inheritedRow(typo, forNode: idx, field: NvTables.Typography.color)
                .flatMap { NvColor(typo.color($0, NvTables.Typography.color)) }
        }
        let explicitFontSize: CGFloat = tables.typography.flatMap { typo in
            tables.scene.inheritedRow(typo, forNode: idx, field: NvTables.Typography.fontSize)
                .flatMap { typo.f32($0, NvTables.Typography.fontSize) }
                .flatMap { ($0.isFinite && $0 > 0) ? CGFloat($0) : nil }
        } ?? 14

        var ctx = context
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvSelectModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvSelectModel.cornerRadiusPx))
        let radius = NvOverlayGeometry.clampedCornerRadius(rawRadius, in: rect.size)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = bgFillColor {
            ctx.fill(shape, with: .color(bg))
        }

        // Apply default horizontal padding inside `contentRect` when explicit layout padding is unset.
        let defaultPadX = CGFloat(NvSelectModel.paddingXPx)
        let padL = inner.minX > rect.minX + borderWidth ? inner.minX - rect.minX : min(defaultPadX + borderWidth, rect.width * 0.5)
        let padR = rect.maxX - inner.maxX > borderWidth ? rect.maxX - inner.maxX : min(defaultPadX + borderWidth, rect.width * 0.5)
        let contentBox = CGRect(
            x: rect.minX + padL,
            y: inner.minY,
            width: max(0, rect.width - padL - padR),
            height: inner.height
        )

        Self.draw(
            decoded,
            in: rect,
            contentRect: contentBox,
            cornerRadius: radius,
            isRtl: isRtl,
            isDark: NvSystemAppearance.isDark(),
            hasExplicitBackground: hasExplicitBg,
            hasExplicitBorder: borderWidth > 0,
            textColorOverride: explicitTextColor,
            fontSize: explicitFontSize,
            into: &ctx
        )

        if borderWidth > 0, let stroke = NvSceneRenderer.color(borderColor) {
            let inset = borderWidth * 0.5
            let sr = rect.width > borderWidth && rect.height > borderWidth ? rect.insetBy(dx: inset, dy: inset) : rect
            let strokePath = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset)) : Path(sr)
            ctx.stroke(strokePath, with: .color(stroke), lineWidth: borderWidth)
        }
    }

    public func accessibilityInfo(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        if tables.hasVisualChildren(nodeIndex) { return nil }
        guard let model = NvSelectModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) },
            resolveResource: { tables.flatResource($0, kind: $1) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.displayText.isEmpty ? nil : model.displayText
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvSelectDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUISelectView(descriptor: desc, controller: controller).id(desc.id))
    }

    /// Paints a decoded `NvSelectModel` trigger box, label/placeholder, and RTL-aware chevron using `NvSelectModel` policy.
    public static func draw(
        _ model: NvSelectModel,
        in rect: CGRect,
        contentRect: CGRect? = nil,
        cornerRadius: CGFloat? = nil,
        isRtl: Bool = false,
        isDark: Bool = false,
        hasExplicitBackground: Bool = false,
        hasExplicitBorder: Bool = false,
        textColorOverride: NvColor? = nil,
        fontSize: CGFloat = 14,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let radius = min(cornerRadius ?? CGFloat(NvSelectModel.cornerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)

        if !hasExplicitBackground {
            let bg = NvSelectModel.defaultBgColor(dark: isDark)
            if bg.a > 0, let fill = NvSceneRenderer.color(NvColor(bg)) {
                context.fill(shape, with: .color(fill))
            }
        }
        if !hasExplicitBorder {
            let bw = min(1.0, min(w, h) * 0.25)
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            let border = model.tint ?? NvSelectModel.defaultBorderColor(dark: isDark)
            if let stroke = NvSceneRenderer.color(NvColor(border)) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }

        let inner = contentRect ?? rect.insetBy(dx: min(CGFloat(NvSelectModel.paddingXPx), w * 0.4), dy: 0)
        let chevSz = min(CGFloat(NvSelectModel.chevronSizePx), min(h * 0.5, max(0, inner.width)))
        let chevGap = min(6.0, w * 0.1)
        let chevCy = rect.midY
        let chevCx: CGFloat
        let textLeft: CGFloat
        let textRight: CGFloat
        if isRtl {
            chevCx = inner.minX + chevSz * 0.5
            textLeft = min(inner.minX + chevSz + chevGap, inner.maxX)
            textRight = max(inner.maxX, textLeft)
        } else {
            chevCx = inner.maxX - chevSz * 0.5
            textLeft = inner.minX
            textRight = max(inner.maxX - chevSz - chevGap, textLeft)
        }

        if chevSz >= 4.0 {
            let halfW = chevSz * 0.32
            let halfH = chevSz * 0.18
            let strokeW = min(max(chevSz * 0.14, 1.25), 2.25)
            let chevColor = NvSceneRenderer.color(NvColor(model.tint ?? NvSelectModel.defaultTextColor(dark: isDark))) ?? .primary
            var chev = Path()
            chev.move(to: CGPoint(x: chevCx - halfW, y: chevCy - halfH))
            chev.addLine(to: CGPoint(x: chevCx, y: chevCy + halfH))
            chev.addLine(to: CGPoint(x: chevCx + halfW, y: chevCy - halfH))
            context.stroke(chev, with: .color(chevColor), style: StrokeStyle(lineWidth: strokeW, lineCap: .round, lineJoin: .round))
        }

        let display = model.displayText
        let textW = max(0, textRight - textLeft)
        if !display.isEmpty, textW > 0 {
            let fg: Color = model.isShowingPlaceholder
                ? (NvSceneRenderer.color(NvColor(NvSelectModel.defaultPlaceholderColor(dark: isDark))) ?? .secondary)
                : (NvSceneRenderer.color(textColorOverride ?? NvColor(NvSelectModel.defaultTextColor(dark: isDark))) ?? .primary)
            let resolved = context.resolve(Text(display).font(.system(size: fontSize)).foregroundColor(fg))
            var clipped = context
            clipped.clip(to: Path(CGRect(x: textLeft, y: rect.minY, width: textW, height: h)))
            let anchor: UnitPoint = isRtl ? .trailing : .leading
            let pt = CGPoint(x: isRtl ? textRight : textLeft, y: rect.midY)
            clipped.draw(resolved, at: pt, anchor: anchor)
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.select` overlay descriptor collected by a
    /// registered ``NvSelectOverlayComponent`` in paint order with surface-space bounds.
    func selects() -> [NvSelectDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvSelectDescriptor.self)
        }
    }
}

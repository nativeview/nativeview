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
public struct NvSelectDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvSelectModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let isRtl: Bool
    public let background: NvColor?
    public let resolvedBackground: Color?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat
    /// Corner radius clamped to `NvSelectModel.popupMaxRadiusPx` for popup menu presentation.
    public let popupCornerRadius: CGFloat
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvSelectModel,
        coreDisabled: Bool,
        isRtl: Bool = false,
        background: NvColor? = nil,
        resolvedBackground: Color? = nil,
        borderColor: NvColor? = nil,
        borderWidth: CGFloat = 0,
        borderRadius: CGFloat = 0,
        opacity: Double = 1.0,
        accessibilityLabel: String = "",
        accessibilityHint: String? = nil,
        accessibilityValue: String? = nil,
        accessibilityHidden: Bool = false
    ) {
        self.id = id
        self.frame = frame
        self.visibleClip = visibleClip
        self.model = model
        self.coreDisabled = coreDisabled
        self.isDisabled = model.disabled || coreDisabled
        self.isRtl = isRtl
        self.background = background
        self.resolvedBackground = resolvedBackground ?? NvSceneRenderer.color(background)
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.borderRadius = borderRadius
        let triggerRadius = borderRadius > 0
            ? NvOverlayGeometry.clampedCornerRadius(borderRadius, in: frame.size)
            : CGFloat(NvSelectModel.cornerRadiusPx)
        self.popupCornerRadius = CGFloat(NvSelectModel.clampedPopupCornerRadius(Double(triggerRadius)))
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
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

    @ViewBuilder
    private var nativeMenu: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        Menu {
            ForEach(Array(descriptor.model.options.enumerated()), id: \.offset) { idx, opt in
                Button {
                    dispatchSelection(idx)
                } label: {
                    if descriptor.model.validSelectedIndex == idx {
                        Label(opt.label, systemImage: "checkmark")
                    } else {
                        Text(opt.label)
                    }
                }
                .disabled(opt.disabled)
            }
        } label: {
            HStack(spacing: 6) {
                Text(descriptor.model.displayText)
                    .lineLimit(1)
                    .foregroundStyle(descriptor.model.isShowingPlaceholder ? AnyShapeStyle(.secondary) : AnyShapeStyle(.primary))
                Spacer(minLength: 4)
                Image(systemName: "chevron.up.chevron.down")
                    .font(.caption2)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .menuIndicator(.hidden)
        .contentShape(RoundedRectangle(cornerRadius: descriptor.popupCornerRadius))
        #else
        Text(descriptor.model.displayText)
        #endif
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.displayText

        let base = nativeMenu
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

    /// Sizes the trigger to the widest of its option labels (`sizing_labels`), and its placeholder
    /// while unselected, plus chevron chrome, the same rule as Rust `SelectMeasureHook`.
    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        if input.hasVisualChildren { return nil }
        let fontSize = input.hasExplicitFontSize && input.font_size.isFinite && input.font_size > 0
            ? input.font_size : Float(NvSelectModel.fontSizePx)
        let fontWeight = input.hasExplicitFontWeight && input.font_weight > 0 ? input.font_weight : 400
        let labels = textMeasurer.measureLines(
            input.rowString(NvSelectTables.Select.sizingLabels), fontSize: fontSize, fontWeight: fontWeight)
        // The placeholder only shows (and so only sizes the trigger) without a valid selection.
        let selected = Int32(bitPattern: input.rowBits(NvSelectTables.Select.selectedIndex, fallback: UInt32.max))
        let placeholder = selected >= 0 && Int(selected) < labels.count
            ? NvLeafLineWidths()
            : textMeasurer.measureLines(
                input.rowString(NvSelectTables.Select.placeholder), fontSize: fontSize, fontWeight: fontWeight)
        let text = CGSize(
            width: max(labels.maxWidth, placeholder.maxWidth), height: max(labels.maxHeight, placeholder.maxHeight))
        let paddingX = Double(NvLeafMeasureInput.clampNonNeg(input.padding_x))
        let paddingY = Double(NvLeafMeasureInput.clampNonNeg(input.padding_y))
        let borderWidth = Double(NvLeafMeasureInput.clampNonNeg(input.border_width))
        #if os(macOS)
        let policyHeight = NvSelectModel.defaultHeightPx
        #else
        let policyHeight = max(NvSelectModel.defaultHeightPx, 38)
        #endif
        return input.measureClampedBox(
            defaultWidth: CGFloat(NvSelectModel.preferredTriggerWidth(
                textWidth: Double(text.width), paddingX: paddingX, borderWidth: borderWidth)),
            defaultHeight: CGFloat(max(policyHeight, Double(text.height) + paddingY + borderWidth * 2)),
            minWidth: CGFloat(NvSelectModel.minWidthPx)
        )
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

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl
        let payload = NvSelectDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isSubtreeDisabled(nodeIndex),
            isRtl: isRtl,
            background: tables.background(nodeIndex),
            resolvedBackground: NvSceneRenderer.resolveBackgroundColor(tables, nodeIndex),
            borderColor: tables.borderColor(nodeIndex),
            borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11yLabel ?? model.label,
            accessibilityHint: hint,
            accessibilityValue: explicitValue,
            accessibilityHidden: a11y?.hidden == true
        )
        return NvAnyOverlayDescriptor(
            id: nodeId,
            tableKey: tableKey,
            frame: borderBox,
            visibleClip: visibleClip,
            opacity: opacity,
            payload: payload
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
            isDark: Self.currentIsDarkAppearance(),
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

    private static func currentIsDarkAppearance() -> Bool {
        #if os(macOS)
        return NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        #elseif os(iOS) || os(tvOS) || os(visionOS)
        return UITraitCollection.current.userInterfaceStyle == .dark
        #else
        return false
        #endif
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

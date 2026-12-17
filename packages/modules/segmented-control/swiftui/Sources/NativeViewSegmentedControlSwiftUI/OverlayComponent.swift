#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSegmentedControlApple
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.segmented_control` node in surface coordinates.
public struct NvSegmentedControlDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvSegmentedControlModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let isRtl: Bool
    public let background: NvColor?
    public let resolvedBackground: Color?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvSegmentedControlModel,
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
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }
}

// MARK: - SwiftUI Native Segmented Control View

internal struct NvSwiftUISegmentedControlView: View {
    let descriptor: NvSegmentedControlDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchSelection(_ index: Int) {
        guard !descriptor.isDisabled,
              index >= 0,
              index < descriptor.model.options.count,
              index != descriptor.model.validSelectedIndex,
              !descriptor.model.options[index].disabled
        else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvSegmentedControlTables.SegmentedControl.key,
                event: NvSegmentedControlTables.SegmentedControl.Event.change.rawValue,
                p0: UInt32(index)
            )
        ))
    }

    @ViewBuilder
    private var nativePicker: some View {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        NvAppleSegmentedRepresentable(
            options: descriptor.model.options,
            selectedIndex: descriptor.model.validSelectedIndex,
            isDisabled: descriptor.isDisabled,
            isRtl: descriptor.isRtl,
            tint: descriptor.model.tint,
            onSelect: { dispatchSelection($0) }
        )
        #else
        Text(descriptor.model.displayText)
        #endif
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.displayText

        let base = nativePicker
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

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.segmented_control`
/// (`NvSegmentedControlTables.SegmentedControl.key`) nodes with native `SwiftUI.Picker`
/// (`.pickerStyle(.segmented)`), dispatching `SegmentedControlEvent::Change` with the chosen
/// segment index in `p0` and deferring whenever visual children exist.
public final class NvSegmentedControlOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvSegmentedControlTables.SegmentedControl.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(tvOS) || os(visionOS)
        true
        #else
        false
        #endif
    }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    public var ownsNativePointer: Bool { true }

    public func ownsNativePointer(tables: NvRuntimeTables, table: TableReader, rowIndex: Int, nodeIndex: Int) -> Bool {
        mountsNativeOverlays && !tables.hasVisualChildren(nodeIndex) && !tables.isSubtreeDisabled(nodeIndex)
            && table.bool(rowIndex, NvSegmentedControlTables.SegmentedControl.disabled) != true
    }

    #if os(iOS) || os(tvOS) || os(visionOS)
    private static let cachedIosHeight = NvLockedState<(category: UIContentSizeCategory, height: CGFloat)?>(nil)
    #else
    private static let cachedNativeHeight = NvLockedState<CGFloat?>(nil)
    #endif

    private static func resolveNativeHeight() -> CGFloat {
        let policyH = CGFloat(NvSegmentedControlPolicy.segmentedControlDefaultHeightPx)
        #if os(iOS) || os(tvOS) || os(visionOS)
        guard Thread.isMainThread else {
            return cachedIosHeight.withLock { $0?.height } ?? policyH
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        if let cached = cachedIosHeight.withLock({ $0?.category == category ? $0?.height : nil }) {
            return cached
        }
        let measured: CGFloat = MainActor.assumeIsolated {
            let probe = UISegmentedControl(items: ["Item", "Item"])
            let h = probe.sizeThatFits(.zero).height
            return h > 0 ? max(policyH, ceil(h)) : policyH
        }
        cachedIosHeight.withLock { $0 = (category, measured) }
        return measured
        #else
        if let cached = cachedNativeHeight.value { return cached }
        guard Thread.isMainThread else { return policyH }
        let measured: CGFloat = MainActor.assumeIsolated {
            #if os(macOS)
            let probe = NSSegmentedControl(frame: .zero)
            probe.segmentCount = 2
            probe.setLabel("Item", forSegment: 0)
            probe.setLabel("Item", forSegment: 1)
            let h = probe.fittingSize.height
            return h > 0 ? max(policyH, ceil(h)) : policyH
            #else
            return policyH
            #endif
        }
        cachedNativeHeight.value = measured
        return measured
        #endif
    }

    /// Equal segments fitting the widest `sizing_labels` line (every segment label), the same rule
    /// as Rust `SegmentedControlMeasureHook`, at the native control height.
    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        if input.hasVisualChildren { return nil }
        let fontSize = input.font_size.isFinite && input.font_size > 0 ? input.font_size : 13
        let fontWeight = input.font_weight > 0 ? input.font_weight : 500
        let labels = textMeasurer.measureLines(
            input.rowString(NvSegmentedControlTables.SegmentedControl.sizingLabels),
            fontSize: fontSize, fontWeight: fontWeight)
        let minSegW = CGFloat(NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx)
        let padX = CGFloat(NvSegmentedControlPolicy.segmentedControlSegmentPaddingXPx)
        let inset = CGFloat(NvSegmentedControlPolicy.segmentedControlInnerInsetPx)
        let count = CGFloat(max(labels.count, 1))
        let segW = labels.count == 0 ? minSegW : max(minSegW, labels.maxWidth + padX * 2)
        return input.measureClampedBox(
            defaultWidth: count * segW + inset * 2,
            defaultHeight: Self.resolveNativeHeight(),
            minWidth: count * minSegW + inset * 2)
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
        guard let model = NvSegmentedControlModel.decode(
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
        let payload = NvSegmentedControlDescriptor(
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
        guard let decoded = NvSegmentedControlModel.decode(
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
        } ?? 13

        var ctx = context
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvSegmentedControlModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvSegmentedControlModel.outerRadiusPx))
        let radius = NvOverlayGeometry.clampedCornerRadius(rawRadius, in: rect.size)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = bgFillColor {
            ctx.fill(shape, with: .color(bg))
        }

        Self.draw(
            decoded,
            in: rect,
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
        guard let model = NvSegmentedControlModel.decode(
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
        guard let desc = descriptor.payload(as: NvSegmentedControlDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUISegmentedControlView(descriptor: desc, controller: controller).id(desc.id))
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

    /// Paints a decoded `NvSegmentedControlModel` track, active selection pill, dividers, and segment labels.
    public static func draw(
        _ model: NvSegmentedControlModel,
        in rect: CGRect,
        cornerRadius: CGFloat? = nil,
        isRtl: Bool = false,
        isDark: Bool = false,
        hasExplicitBackground: Bool = false,
        hasExplicitBorder: Bool = false,
        textColorOverride: NvColor? = nil,
        fontSize: CGFloat = 13,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let radius = min(cornerRadius ?? CGFloat(NvSegmentedControlModel.outerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)

        if !hasExplicitBackground {
            if let fill = NvSceneRenderer.color(NvColor(NvSegmentedControlModel.defaultTrackColor(dark: isDark))) {
                context.fill(shape, with: .color(fill))
            }
        }
        if !hasExplicitBorder {
            let bw = min(1.0, min(w, h) * 0.25)
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            if let stroke = NvSceneRenderer.color(NvColor(NvSegmentedControlModel.defaultBorderColor(dark: isDark))) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }

        let count = model.options.count
        guard count > 0 else { return }

        let inset = min(CGFloat(NvSegmentedControlModel.innerInsetPx), min(w, h) * 0.25)
        let inner = rect.insetBy(dx: inset, dy: inset)
        guard inner.width > 0, inner.height > 0 else { return }
        let segW = inner.width / CGFloat(count)
        let pillR = min(CGFloat(NvSegmentedControlModel.pillRadiusPx), min(segW, inner.height) * 0.5)
        let activeIdx = model.validSelectedIndex

        // Dividers between adjacent unselected segments.
        if count > 1, let divColor = NvSceneRenderer.color(NvColor(NvSegmentedControlModel.defaultBorderColor(dark: isDark))) {
            let divH = inner.height * 0.55
            let divY = inner.minY + (inner.height - divH) * 0.5
            for slot in 1..<count {
                let leftLogical = isRtl ? (count - slot) : (slot - 1)
                let rightLogical = isRtl ? (count - 1 - slot) : slot
                if activeIdx == leftLogical || activeIdx == rightLogical { continue }
                let x = inner.minX + CGFloat(slot) * segW
                var line = Path()
                line.move(to: CGPoint(x: x, y: divY))
                line.addLine(to: CGPoint(x: x, y: divY + divH))
                context.stroke(line, with: .color(divColor), lineWidth: 1.0)
            }
        }

        // Active selection pill.
        if let active = activeIdx {
            let slot = isRtl ? (count - 1 - active) : active
            let pillRect = CGRect(x: inner.minX + CGFloat(slot) * segW, y: inner.minY, width: segW, height: inner.height)
            let pillRgba = model.tint ?? NvSegmentedControlModel.defaultPillColor(dark: isDark)
            if let pillColor = NvSceneRenderer.color(NvColor(pillRgba)) {
                let pillPath = pillR > 0 ? Path(roundedRect: pillRect, cornerRadius: pillR) : Path(pillRect)
                context.fill(pillPath, with: .color(pillColor))
            }
        }

        // Segment labels.
        let defaultFg = NvSceneRenderer.color(textColorOverride ?? NvColor(NvSegmentedControlModel.defaultTextColor(dark: isDark))) ?? .primary
        for (i, opt) in model.options.enumerated() where !opt.label.isEmpty {
            let slot = isRtl ? (count - 1 - i) : i
            let segRect = CGRect(x: inner.minX + CGFloat(slot) * segW, y: inner.minY, width: segW, height: inner.height)
            let isSelected = activeIdx == i
            let fg: Color
            if isSelected, let tint = model.tint {
                let luma = (Int(tint.r) * 299 + Int(tint.g) * 587 + Int(tint.b) * 114) / 1000
                fg = luma >= 150 ? Color(.sRGB, red: 0.06, green: 0.09, blue: 0.16, opacity: 1.0) : .white
            } else {
                fg = defaultFg
            }
            var segCtx = context
            if opt.disabled { segCtx.opacity *= NvSegmentedControlModel.disabledAlpha }
            segCtx.clip(to: Path(segRect))
            let weight: Font.Weight = isSelected ? .semibold : .regular
            let resolved = segCtx.resolve(Text(opt.label).font(.system(size: fontSize, weight: weight)).foregroundColor(fg))
            segCtx.draw(resolved, at: CGPoint(x: segRect.midX, y: segRect.midY), anchor: .center)
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.segmented_control` overlay descriptor collected by a
    /// registered ``NvSegmentedControlOverlayComponent`` in paint order with surface-space bounds.
    func segmentedControls() -> [NvSegmentedControlDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvSegmentedControlDescriptor.self)
        }
    }
}

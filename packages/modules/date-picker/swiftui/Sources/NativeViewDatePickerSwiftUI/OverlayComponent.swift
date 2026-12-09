#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewDatePickerApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.date_picker` node in surface coordinates.
public struct NvDatePickerDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvDatePickerModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let isRtl: Bool
    public let minDate: Date?
    public let maxDate: Date?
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
        model: NvDatePickerModel,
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
        self.minDate = model.minDate
        self.maxDate = model.maxDate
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

// MARK: - SwiftUI Native DatePicker View

internal struct NvSwiftUIDatePickerView: View {
    let descriptor: NvDatePickerDescriptor
    let controller: NvSurfaceController
    @State private var snapRev: UInt = 0

    @MainActor
    internal func dispatchDateChange(_ candidateDate: Date) {
        guard !descriptor.isDisabled,
              let packed = NvDatePickerModel.packed(from: candidateDate)
        else { return }
        let clamped = descriptor.model.clamp(packed)
        guard clamped != NvDatePickerModel.dateNone else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvDatePickerTables.DatePicker.key,
                event: NvDatePickerTables.DatePicker.Event.change.rawValue,
                p0: UInt32(clamped)
            )
        ))
    }

    @MainActor
    internal func makeDateBinding() -> Binding<Date> {
        Binding<Date>(
            get: {
                _ = snapRev
                return descriptor.model.displayDate()
            },
            set: { newDate in
                dispatchDateChange(newDate)
                snapRev &+= 1
            }
        )
    }

    private var resolvedTint: Color? {
        NvSceneRenderer.color(NvColor(descriptor.model.tint ?? NvDatePickerModel.defaultTintColor))
    }

    @ViewBuilder
    private var nativePicker: some View {
        #if !os(tvOS) && !os(watchOS)
        let binding = makeDateBinding()
        Group {
            switch (descriptor.minDate, descriptor.maxDate) {
            case let (lo?, hi?):
                let range = lo <= hi ? lo...hi : hi...lo
                DatePicker("", selection: binding, in: range, displayedComponents: .date)
            case let (lo?, nil):
                DatePicker("", selection: binding, in: lo..., displayedComponents: .date)
            case let (nil, hi?):
                DatePicker("", selection: binding, in: ...hi, displayedComponents: .date)
            case (nil, nil):
                DatePicker("", selection: binding, displayedComponents: .date)
            }
        }
        .datePickerStyle(.compact)
        .labelsHidden()
        #else
        Text(descriptor.model.displayText)
        #endif
    }

    var body: some View {
        let _ = snapRev
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.displayText

        let base = nativePicker
            .environment(\.calendar, NvDatePickerModel.utcGregorianCalendar)
            .environment(\.timeZone, NvDatePickerModel.utcTimeZone)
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

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.date_picker`
/// (`NvDatePickerTables.DatePicker.key`) nodes with native `SwiftUI.DatePicker` (UTC Gregorian),
/// dispatching `DatePickerEvent::Change` with the clamped `YYYYMMDD` date in `p0` and deferring
/// whenever visual children exist.
public final class NvDatePickerOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvDatePickerTables.DatePicker.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(visionOS)
        true
        #else
        false
        #endif
    }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    #if os(iOS) || os(visionOS)
    private static let probeLock = NSLock()
    private nonisolated(unsafe) static var cachedIosSize: (category: UIContentSizeCategory, size: CGSize)?

    private static func resolveIosSize() -> CGSize {
        let policyW = CGFloat(NvDatePickerModel.defaultWidthPx)
        let policyH = CGFloat(NvDatePickerModel.defaultHeightPx)
        let fallback = CGSize(width: policyW, height: policyH)
        guard Thread.isMainThread else {
            probeLock.lock(); defer { probeLock.unlock() }
            return cachedIosSize?.size ?? fallback
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        probeLock.lock()
        if let cached = cachedIosSize, cached.category == category { probeLock.unlock(); return cached.size }
        probeLock.unlock()
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = UIDatePicker(frame: .zero)
            probe.datePickerMode = .date
            probe.preferredDatePickerStyle = .compact
            let sz = probe.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude))
            return CGSize(width: max(policyW, ceil(sz.width)), height: max(policyH, ceil(sz.height)))
        }
        probeLock.lock(); cachedIosSize = (category, measured); probeLock.unlock()
        return measured
    }
    #endif

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        #if os(iOS) || os(visionOS)
        let sz = Self.resolveIosSize()
        let w = sz.width, h = sz.height
        #else
        let w = CGFloat(NvDatePickerModel.defaultWidthPx)
        let h = CGFloat(NvDatePickerModel.defaultHeightPx)
        #endif
        return input.measureClampedBox(
            defaultWidth: w,
            defaultHeight: h,
            minWidth: CGFloat(NvDatePickerModel.minWidthPx)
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
        guard let model = NvDatePickerModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl
        let payload = NvDatePickerDescriptor(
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
        guard let decoded = NvDatePickerModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { tables.scene.text($0) }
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
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvDatePickerModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvDatePickerModel.cornerRadiusPx))
        let radius = NvOverlayGeometry.clampedCornerRadius(rawRadius, in: rect.size)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = bgFillColor {
            ctx.fill(shape, with: .color(bg))
        }

        let defaultPadX = CGFloat(NvDatePickerModel.paddingXPx)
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
        guard let model = NvDatePickerModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.displayText.isEmpty ? nil : model.displayText
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvDatePickerDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUIDatePickerView(descriptor: desc, controller: controller).id(desc.id))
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

    /// Paints a decoded `NvDatePickerModel` trigger box, ISO date / placeholder, and RTL-aware calendar glyph.
    public static func draw(
        _ model: NvDatePickerModel,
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

        let radius = min(cornerRadius ?? CGFloat(NvDatePickerModel.cornerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)

        if !hasExplicitBackground {
            let bg = NvDatePickerModel.defaultBgColor(dark: isDark)
            if bg.a > 0, let fill = NvSceneRenderer.color(NvColor(bg)) {
                context.fill(shape, with: .color(fill))
            }
        }
        if !hasExplicitBorder {
            let bw = min(1.0, min(w, h) * 0.25)
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            let border = model.tint ?? NvDatePickerModel.defaultBorderColor(dark: isDark)
            if let stroke = NvSceneRenderer.color(NvColor(border)) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }

        let inner = contentRect ?? rect.insetBy(dx: min(CGFloat(NvDatePickerModel.paddingXPx), w * 0.4), dy: 0)
        let iconSz = min(CGFloat(NvDatePickerModel.iconSizePx), min(h * 0.6, max(0, inner.width)))
        let iconGap = min(6.0, w * 0.1)
        let iconCy = rect.midY
        let iconCx: CGFloat
        let textLeft: CGFloat
        let textRight: CGFloat
        if isRtl {
            iconCx = inner.minX + iconSz * 0.5
            textLeft = min(inner.minX + iconSz + iconGap, inner.maxX)
            textRight = max(inner.maxX, textLeft)
        } else {
            iconCx = inner.maxX - iconSz * 0.5
            textLeft = inner.minX
            textRight = max(inner.maxX - iconSz - iconGap, textLeft)
        }

        if iconSz >= 6.0 {
            let iconColor = NvSceneRenderer.color(NvColor(model.tint ?? NvDatePickerModel.defaultTextColor(dark: isDark))) ?? .primary
            drawCalendarGlyph(cx: iconCx, cy: iconCy, size: iconSz, color: iconColor, into: &context)
        }

        let display = model.displayText
        let textW = max(0, textRight - textLeft)
        if !display.isEmpty, textW > 0 {
            let fg: Color = model.isShowingPlaceholder
                ? (NvSceneRenderer.color(NvColor(NvDatePickerModel.defaultPlaceholderColor(dark: isDark))) ?? .secondary)
                : (NvSceneRenderer.color(textColorOverride ?? NvColor(NvDatePickerModel.defaultTextColor(dark: isDark))) ?? .primary)
            let resolved = context.resolve(Text(display).font(.system(size: fontSize)).foregroundColor(fg))
            var clipped = context
            clipped.clip(to: Path(CGRect(x: textLeft, y: rect.minY, width: textW, height: h)))
            let anchor: UnitPoint = isRtl ? .trailing : .leading
            let pt = CGPoint(x: isRtl ? textRight : textLeft, y: rect.midY)
            clipped.draw(resolved, at: pt, anchor: anchor)
        }
    }

    private static func drawCalendarGlyph(cx: CGFloat, cy: CGFloat, size sz: CGFloat, color: Color, into context: inout GraphicsContext) {
        let half = sz * 0.5
        let left = cx - half
        let top = cy - half + sz * 0.08
        let bodyH = sz * 0.84
        let strokeW = min(max(sz * 0.09, 1.0), 2.0)
        let r = max(sz * 0.14, 1.0)
        let style = StrokeStyle(lineWidth: strokeW, lineCap: .round, lineJoin: .round)

        context.stroke(Path(roundedRect: CGRect(x: left, y: top, width: sz, height: bodyH), cornerRadius: r), with: .color(color), style: style)
        var lines = Path()
        let barY = top + bodyH * 0.32
        lines.move(to: CGPoint(x: left, y: barY))
        lines.addLine(to: CGPoint(x: left + sz, y: barY))
        let ringTop = cy - half
        let ringBot = top + sz * 0.14
        lines.move(to: CGPoint(x: left + sz * 0.28, y: ringTop))
        lines.addLine(to: CGPoint(x: left + sz * 0.28, y: ringBot))
        lines.move(to: CGPoint(x: left + sz * 0.72, y: ringTop))
        lines.addLine(to: CGPoint(x: left + sz * 0.72, y: ringBot))
        context.stroke(lines, with: .color(color), style: style)

        let dotR = max(sz * 0.065, 0.75)
        for rowI in 0..<2 {
            let dy = barY + (bodyH * 0.68) * (rowI == 0 ? 0.35 : 0.72)
            for colI in 0..<2 {
                let dx = left + sz * (colI == 0 ? 0.34 : 0.66)
                context.fill(Path(ellipseIn: CGRect(x: dx - dotR, y: dy - dotR, width: dotR * 2, height: dotR * 2)), with: .color(color))
            }
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.date_picker` overlay descriptor collected by a
    /// registered ``NvDatePickerOverlayComponent`` in paint order with surface-space bounds.
    func datePickers() -> [NvDatePickerDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvDatePickerDescriptor.self)
        }
    }
}

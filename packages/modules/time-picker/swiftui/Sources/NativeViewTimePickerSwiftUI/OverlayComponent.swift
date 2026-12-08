#if os(macOS)
import AppKit
#elseif os(iOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewTimePickerApple
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.time_picker` node in surface coordinates.
public struct NvTimePickerDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvTimePickerModel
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
        model: NvTimePickerModel,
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

// MARK: - SwiftUI Native TimePicker View

internal struct NvSwiftUITimePickerView: View {
    let descriptor: NvTimePickerDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchTimeChange(_ candidateSeconds: Int32) {
        guard !descriptor.isDisabled else { return }
        let clamped = descriptor.model.clamp(candidateSeconds)
        guard clamped != NvTimePickerModel.timeNone, clamped != descriptor.model.clampedValue else { return }
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvTimePickerTables.TimePicker.key,
                event: NvTimePickerTables.TimePicker.Event.change.rawValue,
                p0: NvTimePickerModel.encodeTimePayload(clamped)
            )
        ))
    }

    @ViewBuilder
    private var nativePicker: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        NvAppleTimePickerRepresentable(
            model: descriptor.model,
            isDisabled: descriptor.isDisabled,
            isRtl: descriptor.isRtl,
            onChange: { dispatchTimeChange($0) }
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

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.time_picker`
/// (`NvTimePickerTables.TimePicker.key`) nodes with native `NSDatePicker`/`UIDatePicker`
/// anchored on a UTC zero-DST reference date, dispatching `TimePickerEvent::Change` with the
/// clamped wall-clock seconds in `p0` and deferring whenever visual children exist.
public final class NvTimePickerOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvTimePickerTables.TimePicker.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(visionOS)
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
            && table.bool(rowIndex, NvTimePickerTables.TimePicker.disabled) != true
    }

    private static let probeLock = NSLock()
    #if os(iOS) || os(visionOS)
    private nonisolated(unsafe) static var cachedIosSizes: (category: UIContentSizeCategory, sizes: [Bool: CGSize])?
    #elseif os(macOS)
    private nonisolated(unsafe) static var cachedMacSizes: [Int: CGSize] = [:]
    #endif

    private static func resolveNativeSize(showsSeconds: Bool, use24h: Bool) -> CGSize {
        let policyW = CGFloat(NvTimePickerModel.defaultWidthPx)
        let policyH = CGFloat(NvTimePickerModel.defaultHeightPx)
        let fallback = CGSize(width: policyW, height: policyH)
        #if os(iOS) || os(visionOS)
        guard Thread.isMainThread else {
            probeLock.lock(); defer { probeLock.unlock() }
            return cachedIosSizes?.sizes[use24h] ?? fallback
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        probeLock.lock()
        if let cached = cachedIosSizes, cached.category == category, let sz = cached.sizes[use24h] {
            probeLock.unlock()
            return sz
        }
        probeLock.unlock()
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = UIDatePicker(frame: .zero)
            probe.datePickerMode = .time
            probe.preferredDatePickerStyle = .compact
            probe.calendar = NvTimePickerModel.utcGregorianCalendar
            probe.timeZone = NvTimePickerModel.utcTimeZone
            probe.locale = NvTimePickerModel.locale(use24h: use24h)
            probe.date = NvTimePickerModel.date(fromSeconds: 45_296) ?? Date(timeIntervalSinceReferenceDate: 0)
            let compressed = probe.systemLayoutSizeFitting(UIView.layoutFittingCompressedSize)
            let sz = (compressed.width.isFinite && compressed.width > 0 && compressed.height.isFinite && compressed.height > 0)
                ? compressed
                : probe.sizeThatFits(.zero)
            return CGSize(
                width: (sz.width.isFinite && sz.width > 0) ? ceil(sz.width) : policyW,
                height: (sz.height.isFinite && sz.height > 0) ? ceil(sz.height) : policyH
            )
        }
        probeLock.lock()
        var map = (cachedIosSizes?.category == category) ? (cachedIosSizes?.sizes ?? [:]) : [:]
        map[use24h] = measured
        cachedIosSizes = (category, map)
        probeLock.unlock()
        return measured
        #elseif os(macOS)
        let slot = (showsSeconds ? 2 : 0) + (use24h ? 1 : 0)
        probeLock.lock()
        if let cached = cachedMacSizes[slot] {
            probeLock.unlock()
            return cached
        }
        probeLock.unlock()
        guard Thread.isMainThread else { return fallback }
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = NSDatePicker(frame: .zero)
            probe.datePickerStyle = .textFieldAndStepper
            probe.datePickerElements = showsSeconds ? .hourMinuteSecond : .hourMinute
            probe.calendar = NvTimePickerModel.utcGregorianCalendar
            probe.timeZone = NvTimePickerModel.utcTimeZone
            probe.locale = NvTimePickerModel.locale(use24h: use24h)
            probe.dateValue = NvTimePickerModel.date(fromSeconds: 45_296) ?? Date(timeIntervalSinceReferenceDate: 0)
            let sz = probe.fittingSize
            let minW = CGFloat(NvTimePickerModel.minWidthPx)
            return CGSize(
                width: sz.width > 0 ? max(minW, ceil(sz.width)) : policyW,
                height: sz.height > 0 ? ceil(sz.height) : policyH
            )
        }
        probeLock.lock()
        cachedMacSizes[slot] = measured
        probeLock.unlock()
        return measured
        #else
        return fallback
        #endif
    }

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        let step = input.rowBits(NvTimePickerTables.TimePicker.stepSeconds, fallback: NvTimePickerModel.defaultStepSeconds)
        let use24h = input.rowBits(NvTimePickerTables.TimePicker.use24h, fallback: 0) != 0
        let sz = Self.resolveNativeSize(showsSeconds: NvTimePickerModel.showsSeconds(step), use24h: use24h)
        let policyMinW = CGFloat(NvTimePickerModel.minWidthPx)
        #if os(iOS) || os(visionOS)
        let minW = min(sz.width, policyMinW)
        #else
        let minW = policyMinW
        #endif
        return input.measureClampedBox(
            defaultWidth: sz.width,
            defaultHeight: sz.height,
            minWidth: minW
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
        guard let model = NvTimePickerModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl
        let payload = NvTimePickerDescriptor(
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
        guard let decoded = NvTimePickerModel.decode(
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
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvTimePickerModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvTimePickerModel.cornerRadiusPx))
        let radius = NvOverlayGeometry.clampedCornerRadius(rawRadius, in: rect.size)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = bgFillColor {
            ctx.fill(shape, with: .color(bg))
        }

        let defaultPadX = CGFloat(NvTimePickerModel.paddingXPx)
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
        guard let model = NvTimePickerModel.decode(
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
        guard let desc = descriptor.payload(as: NvTimePickerDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUITimePickerView(descriptor: desc, controller: controller).id(desc.id))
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

    /// Paints a decoded `NvTimePickerModel` trigger box, formatted time / placeholder, and RTL-aware clock glyph.
    public static func draw(
        _ model: NvTimePickerModel,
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

        let radius = min(cornerRadius ?? CGFloat(NvTimePickerModel.cornerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)

        if !hasExplicitBackground {
            let bg = NvTimePickerModel.defaultSurfaceColor(dark: isDark)
            if bg.a > 0, let fill = NvSceneRenderer.color(NvColor(bg)) {
                context.fill(shape, with: .color(fill))
            }
        }
        if !hasExplicitBorder {
            let bw = min(CGFloat(NvTimePickerModel.borderWidthPx), min(w, h) * 0.25)
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            let border = model.tint ?? NvTimePickerModel.defaultBorderColor(dark: isDark)
            if let stroke = NvSceneRenderer.color(NvColor(border)) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }

        let inner = contentRect ?? rect.insetBy(dx: min(CGFloat(NvTimePickerModel.paddingXPx), w * 0.4), dy: 0)
        let iconSz = min(CGFloat(NvTimePickerModel.iconSizePx), min(h * 0.6, max(0, inner.width)))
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
            let iconRgba = model.tint ?? NvTimePickerModel.defaultIconColor(dark: isDark)
            let iconColor = NvSceneRenderer.color(NvColor(iconRgba)) ?? .secondary
            drawClockGlyph(cx: iconCx, cy: iconCy, size: iconSz, color: iconColor, into: &context)
        }

        let display = model.displayText
        let textW = max(0, textRight - textLeft)
        if !display.isEmpty, textW > 0 {
            let fg: Color = model.isShowingPlaceholder
                ? (NvSceneRenderer.color(NvColor(NvTimePickerModel.defaultPlaceholderColor(dark: isDark))) ?? .secondary)
                : (NvSceneRenderer.color(textColorOverride ?? NvColor(NvTimePickerModel.defaultTextColor(dark: isDark))) ?? .primary)
            let resolved = context.resolve(Text(display).font(.system(size: fontSize)).foregroundColor(fg))
            var clipped = context
            clipped.clip(to: Path(CGRect(x: textLeft, y: rect.minY, width: textW, height: h)))
            let anchor: UnitPoint = isRtl ? .trailing : .leading
            let pt = CGPoint(x: isRtl ? textRight : textLeft, y: rect.midY)
            clipped.draw(resolved, at: pt, anchor: anchor)
        }
    }

    private static func drawClockGlyph(cx: CGFloat, cy: CGFloat, size sz: CGFloat, color: Color, into context: inout GraphicsContext) {
        let r = sz * 0.45
        let strokeW = min(max(sz * 0.1, 1.0), 2.0)
        let style = StrokeStyle(lineWidth: strokeW, lineCap: .round, lineJoin: .round)
        context.stroke(Path(ellipseIn: CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)), with: .color(color), style: style)
        var hands = Path()
        hands.move(to: CGPoint(x: cx, y: cy - r * 0.55))
        hands.addLine(to: CGPoint(x: cx, y: cy))
        hands.addLine(to: CGPoint(x: cx + r * 0.45, y: cy + r * 0.2))
        context.stroke(hands, with: .color(color), style: style)
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.time_picker` overlay descriptor collected by a
    /// registered ``NvTimePickerOverlayComponent`` in paint order with surface-space bounds.
    func timePickers() -> [NvTimePickerDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvTimePickerDescriptor.self)
        }
    }
}

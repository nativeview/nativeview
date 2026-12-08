#if os(macOS)
import AppKit
#elseif os(iOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewStepperApple
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.stepper` node in surface coordinates.
public struct NvStepperDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvStepperModel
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
        model: NvStepperModel,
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
        let (lo, hi) = model.normalizedBounds
        self.isDisabled = model.disabled || coreDisabled || hi <= lo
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

// MARK: - SwiftUI Native Stepper View

internal struct NvSwiftUIStepperView: View {
    let descriptor: NvStepperDescriptor
    let controller: NvSurfaceController

    @MainActor
    internal func dispatchStep(_ next: Float) {
        let (lo, hi) = descriptor.model.normalizedBounds
        guard !descriptor.isDisabled, hi > lo else { return }
        let clamped = NvStepperModel.clampValue(next, min: lo, max: hi)
        guard clamped != descriptor.model.clampedValue else { return }
        let bits = NvStepperModel.encodeValue(clamped)
        let now = NvEvent.nowUs()
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: now,
            kind: .tableEvent,
            payload: .tableWords(
                table: NvStepperTables.Stepper.key,
                event: NvStepperTables.Stepper.Event.change.rawValue,
                p0: bits
            )
        ))
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: now,
            kind: .tableEvent,
            payload: .tableWords(
                table: NvStepperTables.Stepper.key,
                event: NvStepperTables.Stepper.Event.commit.rawValue,
                p0: bits
            )
        ))
    }

    @ViewBuilder
    private var nativeStepper: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        NvAppleStepperRepresentable(
            model: descriptor.model,
            isDisabled: descriptor.isDisabled,
            isRtl: descriptor.isRtl,
            onStep: { dispatchStep($0) }
        )
        #else
        Text(descriptor.model.formattedValue)
        #endif
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.formattedValue

        #if os(macOS)
        let styledStepper = nativeStepper
            .disabled(descriptor.isDisabled)
            .opacity(descriptor.isDisabled && descriptor.opacity >= 1.0 ? NvStepperModel.disabledAlpha : 1.0)
        #else
        let styledStepper = nativeStepper
            .disabled(descriptor.isDisabled)
        #endif

        let base = styledStepper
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

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.stepper`
/// (`NvStepperTables.Stepper.key`) nodes with native `NSStepper`/`UIStepper`, dispatching
/// `StepperEvent::Change` and `StepperEvent::Commit` with IEEE-754 `f32` bits in `p0` and
/// deferring whenever visual children exist.
public final class NvStepperOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvStepperTables.Stepper.key }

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
        guard mountsNativeOverlays,
              !tables.hasVisualChildren(nodeIndex),
              !tables.isSubtreeDisabled(nodeIndex),
              table.bool(rowIndex, NvStepperTables.Stepper.disabled) != true,
              let minV = table.f32(rowIndex, NvStepperTables.Stepper.min),
              let maxV = table.f32(rowIndex, NvStepperTables.Stepper.max)
        else { return false }
        let (lo, hi) = NvStepperModel.normalizeBounds(min: minV, max: maxV)
        return hi > lo
    }

    private static let probeLock = NSLock()
    #if os(iOS) || os(visionOS)
    private nonisolated(unsafe) static var cachedIosSize: (category: UIContentSizeCategory, size: CGSize)?
    #elseif os(macOS)
    private nonisolated(unsafe) static var cachedMacSize: CGSize?
    #endif

    private static func resolveNativeSize() -> CGSize {
        let policyW = CGFloat(NvStepperModel.defaultWidthPx)
        let policyH = CGFloat(NvStepperModel.defaultHeightPx)
        let fallback = CGSize(width: policyW, height: policyH)
        #if os(iOS) || os(visionOS)
        guard Thread.isMainThread else {
            probeLock.lock(); defer { probeLock.unlock() }
            return cachedIosSize?.size ?? fallback
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        probeLock.lock()
        if let cached = cachedIosSize, cached.category == category {
            probeLock.unlock()
            return cached.size
        }
        probeLock.unlock()
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = UIStepper(frame: .zero)
            let sz = probe.sizeThatFits(CGSize(width: CGFloat.greatestFiniteMagnitude, height: CGFloat.greatestFiniteMagnitude))
            return CGSize(width: max(policyW, ceil(sz.width)), height: max(policyH, ceil(sz.height)))
        }
        probeLock.lock(); cachedIosSize = (category, measured); probeLock.unlock()
        return measured
        #elseif os(macOS)
        probeLock.lock()
        if let cached = cachedMacSize {
            probeLock.unlock()
            return cached
        }
        probeLock.unlock()
        guard Thread.isMainThread else { return fallback }
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = NSStepper(frame: .zero)
            let sz = probe.fittingSize
            return CGSize(
                width: sz.width > 0 ? ceil(sz.width) : policyW,
                height: sz.height > 0 ? ceil(sz.height) : policyH
            )
        }
        probeLock.lock(); cachedMacSize = measured; probeLock.unlock()
        return measured
        #else
        return fallback
        #endif
    }

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        let sz = Self.resolveNativeSize()
        let policyMinW = CGFloat(NvStepperModel.minWidthPx)
        #if os(macOS)
        let minW = min(sz.width, policyMinW)
        #else
        let minW = policyMinW
        #endif
        return input.measureClampedBox(defaultWidth: sz.width, defaultHeight: sz.height, minWidth: minW)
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
        guard let model = NvStepperModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl
        let payload = NvStepperDescriptor(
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
        guard let decoded = NvStepperModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { tables.scene.text($0) }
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

        var ctx = context
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvStepperModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvStepperModel.cornerRadiusPx))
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
            effectiveDisabled: effectiveDisabled,
            hasExplicitBackground: hasExplicitBg,
            hasExplicitBorder: borderWidth > 0,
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
        guard let model = NvStepperModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.formattedValue
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvStepperDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUIStepperView(descriptor: desc, controller: controller).id(desc.id))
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

    /// Paints a decoded `NvStepperModel` split `-`/`+` pill, divider, and RTL-aware boundary glyphs.
    public static func draw(
        _ model: NvStepperModel,
        in rect: CGRect,
        cornerRadius: CGFloat? = nil,
        isRtl: Bool = false,
        isDark: Bool = false,
        effectiveDisabled: Bool = false,
        hasExplicitBackground: Bool = false,
        hasExplicitBorder: Bool = false,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let radius = min(cornerRadius ?? CGFloat(NvStepperModel.cornerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        let bw = min(CGFloat(NvStepperModel.borderWidthPx), min(w, h) * 0.25)

        if !hasExplicitBackground {
            let bg = NvStepperModel.defaultSurfaceColor(dark: isDark)
            if bg.a > 0, let fill = NvSceneRenderer.color(NvColor(bg)) {
                context.fill(shape, with: .color(fill))
            }
        }
        if !hasExplicitBorder {
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            let border = model.tint ?? NvStepperModel.defaultBorderColor(dark: isDark)
            if let stroke = NvSceneRenderer.color(NvColor(border)) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }

        let midX = rect.midX
        if let divColor = NvSceneRenderer.color(NvColor(NvStepperModel.defaultDividerColor(dark: isDark))) {
            let insetY = h * 0.2
            var div = Path()
            div.move(to: CGPoint(x: midX, y: rect.minY + insetY))
            div.addLine(to: CGPoint(x: midX, y: rect.maxY - insetY))
            context.stroke(div, with: .color(divColor), lineWidth: max(1.0, bw))
        }

        let glyphRgba = model.tint ?? NvStepperModel.defaultGlyphColor(dark: isDark)
        let glyphColor = NvSceneRenderer.color(NvColor(glyphRgba)) ?? .primary
        let arm = min(w * 0.14, h * 0.24)
        let strokeW = min(max(min(w, h) * 0.05, 1.5), 2.5)
        let style = StrokeStyle(lineWidth: strokeW, lineCap: .round)

        let leftCenter = CGPoint(x: rect.minX + w * 0.25, y: rect.midY)
        let rightCenter = CGPoint(x: rect.minX + w * 0.75, y: rect.midY)
        let decCenter = isRtl ? rightCenter : leftCenter
        let incCenter = isRtl ? leftCenter : rightCenter

        let canDec = effectiveDisabled ? false : model.canDecrement
        let canInc = effectiveDisabled ? false : model.canIncrement

        var decCtx = context
        if !effectiveDisabled && !canDec { decCtx.opacity *= NvStepperModel.disabledAlpha }
        var minus = Path()
        minus.move(to: CGPoint(x: decCenter.x - arm, y: decCenter.y))
        minus.addLine(to: CGPoint(x: decCenter.x + arm, y: decCenter.y))
        decCtx.stroke(minus, with: .color(glyphColor), style: style)

        var incCtx = context
        if !effectiveDisabled && !canInc { incCtx.opacity *= NvStepperModel.disabledAlpha }
        var plus = Path()
        plus.move(to: CGPoint(x: incCenter.x - arm, y: incCenter.y))
        plus.addLine(to: CGPoint(x: incCenter.x + arm, y: incCenter.y))
        plus.move(to: CGPoint(x: incCenter.x, y: incCenter.y - arm))
        plus.addLine(to: CGPoint(x: incCenter.x, y: incCenter.y + arm))
        incCtx.stroke(plus, with: .color(glyphColor), style: style)
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.stepper` overlay descriptor collected by a
    /// registered ``NvStepperOverlayComponent`` in paint order with surface-space bounds.
    func steppers() -> [NvStepperDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvStepperDescriptor.self)
        }
    }
}

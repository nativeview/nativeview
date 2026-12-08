#if os(macOS)
import AppKit
#elseif os(iOS) || os(tvOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewColorPickerApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.color_picker` node in surface coordinates.
public struct NvColorPickerDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvColorPickerModel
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
        model: NvColorPickerModel,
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

// MARK: - SwiftUI Native ColorPicker View

internal struct NvSwiftUIColorPickerView: View {
    let descriptor: NvColorPickerDescriptor
    let controller: NvSurfaceController
    @State private var snapRev: UInt = 0

    @MainActor
    internal func dispatchColor(_ candidate: CGColor) {
        guard !descriptor.isDisabled,
              let rgba = NvColorPickerModel.srgbRgba(from: candidate, supportsAlpha: descriptor.model.supportsAlpha)
        else { return }
        let word = rgba.packed
        let ts = NvEvent.nowUs()
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: ts,
            kind: .tableEvent,
            payload: .tableWords(
                table: NvColorPickerTables.ColorPicker.key,
                event: NvColorPickerTables.ColorPicker.Event.change.rawValue,
                p0: word
            )
        ))
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: ts,
            kind: .tableEvent,
            payload: .tableWords(
                table: NvColorPickerTables.ColorPicker.key,
                event: NvColorPickerTables.ColorPicker.Event.commit.rawValue,
                p0: word
            )
        ))
    }

    @MainActor
    internal func makeColorBinding() -> Binding<CGColor> {
        Binding<CGColor>(
            get: {
                _ = snapRev
                return descriptor.model.srgbCGColor
            },
            set: { newCGColor in
                dispatchColor(newCGColor)
                snapRev &+= 1
            }
        )
    }

    @ViewBuilder
    private var nativePicker: some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        ColorPicker(
            descriptor.accessibilityLabel,
            selection: makeColorBinding(),
            supportsOpacity: descriptor.model.supportsAlpha
        )
        .labelsHidden()
        #else
        let c = descriptor.model.normalizedValue
        RoundedRectangle(cornerRadius: CGFloat(NvColorPickerPolicy.colorPickerCornerRadiusPx))
            .fill(NvSceneRenderer.color(NvColor(c)) ?? .clear)
        #endif
    }

    var body: some View {
        let _ = snapRev
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? descriptor.model.hexString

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

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.color_picker`
/// (`NvColorPickerTables.ColorPicker.key`) nodes with native `SwiftUI.ColorPicker`, dispatching
/// `ColorPickerEvent::Change` and `Commit` with packed sRGB RGBA8888 in `p0` and deferring
/// whenever visual children exist.
public final class NvColorPickerOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public static let hexLabelMinWidthPx: CGFloat = 100

    public init() {}

    public var tableKey: Key64 { NvColorPickerTables.ColorPicker.key }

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
            && table.bool(rowIndex, NvColorPickerTables.ColorPicker.disabled) != true
    }

    private static let probeLock = NSLock()
    #if os(iOS) || os(visionOS)
    private nonisolated(unsafe) static var cachedIosSize: (category: UIContentSizeCategory, size: CGSize)?
    #else
    private nonisolated(unsafe) static var cachedNativeSize: CGSize?
    #endif

    private static func resolveNativeSize() -> CGSize {
        let policyW = CGFloat(NvColorPickerPolicy.colorPickerDefaultWidthPx)
        let policyH = CGFloat(NvColorPickerPolicy.colorPickerDefaultHeightPx)
        let fallback = CGSize(width: policyW, height: policyH)
        #if os(iOS) || os(visionOS)
        guard Thread.isMainThread else {
            probeLock.lock(); defer { probeLock.unlock() }
            return cachedIosSize?.size ?? fallback
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        probeLock.lock()
        if let cached = cachedIosSize, cached.category == category { probeLock.unlock(); return cached.size }
        probeLock.unlock()
        let measured: CGSize = MainActor.assumeIsolated {
            let sz = UIColorWell(frame: .zero).sizeThatFits(.zero)
            return CGSize(width: sz.width > 0 ? ceil(sz.width) : policyW, height: sz.height > 0 ? ceil(sz.height) : policyH)
        }
        probeLock.lock(); cachedIosSize = (category, measured); probeLock.unlock()
        return measured
        #else
        probeLock.lock()
        if let cached = cachedNativeSize { probeLock.unlock(); return cached }
        probeLock.unlock()
        guard Thread.isMainThread else { return fallback }
        let measured: CGSize = MainActor.assumeIsolated {
            #if os(macOS)
            let sz = NSColorWell(frame: .zero).fittingSize
            return CGSize(width: sz.width > 0 ? ceil(sz.width) : policyW, height: sz.height > 0 ? ceil(sz.height) : policyH)
            #else
            return fallback
            #endif
        }
        probeLock.lock(); cachedNativeSize = measured; probeLock.unlock()
        return measured
        #endif
    }

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        let sz = Self.resolveNativeSize()
        return input.measureClampedBox(defaultWidth: sz.width, defaultHeight: sz.height, minWidth: sz.width)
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
        guard let model = NvColorPickerModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let isRtl = tables.scene.facts.layoutDirectionAt(UInt32(nodeIndex)) == nvLayoutDirRtl
        let payload = NvColorPickerDescriptor(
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
        guard let decoded = NvColorPickerModel.decode(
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
        let explicitTextColor: NvColor? = tables.typography.flatMap { typo in
            tables.scene.inheritedRow(typo, forNode: idx, field: NvTables.Typography.color)
                .flatMap { NvColor(typo.color($0, NvTables.Typography.color)) }
        }
        let explicitFontSize: CGFloat = tables.typography.flatMap { typo in
            tables.scene.inheritedRow(typo, forNode: idx, field: NvTables.Typography.fontSize)
                .flatMap { typo.f32($0, NvTables.Typography.fontSize) }
                .flatMap { ($0.isFinite && $0 > 0) ? CGFloat($0) : nil }
        } ?? 12

        var ctx = context
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= NvColorPickerModel.disabledAlpha }

        let rawRadius: CGFloat = borderRadius > 0
            ? borderRadius
            : (explicitZero ? 0 : CGFloat(NvColorPickerModel.cornerRadiusPx))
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
        guard let model = NvColorPickerModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.hexString
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvColorPickerDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUIColorPickerView(descriptor: desc, controller: controller).id(desc.id))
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

    /// Paints a decoded `NvColorPickerModel` swatch with alpha checkerboard (when `a < 255`),
    /// border, and optional monospace hex label when `rect.width >= 100`.
    public static func draw(
        _ model: NvColorPickerModel,
        in rect: CGRect,
        cornerRadius: CGFloat? = nil,
        isRtl: Bool = false,
        isDark: Bool = false,
        hasExplicitBackground: Bool = false,
        hasExplicitBorder: Bool = false,
        textColorOverride: NvColor? = nil,
        fontSize: CGFloat = 12,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let radius = min(cornerRadius ?? CGFloat(NvColorPickerModel.cornerRadiusPx), min(w, h) * 0.5)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        let showHex = w >= hexLabelMinWidthPx

        if !hasExplicitBackground {
            if let bg = NvSceneRenderer.color(NvColor(NvColorPickerModel.defaultSurfaceColor(dark: isDark))) {
                context.fill(shape, with: .color(bg))
            }
        }

        let inset = min(3.0, min(w, h) * 0.15)
        let swatchRect: CGRect
        let textRect: CGRect
        if showHex {
            let swSide = max(8.0, min(h - inset * 2.0, w * 0.35))
            if isRtl {
                swatchRect = CGRect(x: rect.maxX - inset - swSide, y: rect.minY + (h - swSide) * 0.5, width: swSide, height: swSide)
                textRect = CGRect(x: rect.minX + inset * 2.0, y: rect.minY, width: max(0, swatchRect.minX - rect.minX - inset * 3.0), height: h)
            } else {
                swatchRect = CGRect(x: rect.minX + inset, y: rect.minY + (h - swSide) * 0.5, width: swSide, height: swSide)
                textRect = CGRect(x: swatchRect.maxX + inset * 2.0, y: rect.minY, width: max(0, rect.maxX - swatchRect.maxX - inset * 3.0), height: h)
            }
        } else {
            swatchRect = rect.insetBy(dx: inset, dy: inset)
            textRect = .zero
        }

        let swR = min(max(0, radius - inset * 0.5), min(swatchRect.width, swatchRect.height) * 0.5)
        let swPath = swR > 0 ? Path(roundedRect: swatchRect, cornerRadius: swR) : Path(swatchRect)
        let norm = model.normalizedValue

        if norm.a < 255, swatchRect.width > 0, swatchRect.height > 0 {
            drawCheckerboard(in: swatchRect, clipPath: swPath, isDark: isDark, into: &context)
        }
        if let fill = NvSceneRenderer.color(NvColor(norm)) {
            context.fill(swPath, with: .color(fill))
        }

        if showHex, textRect.width > 4 {
            let fg = NvSceneRenderer.color(textColorOverride ?? NvColor(NvColorPickerModel.defaultTextColor(dark: isDark))) ?? .primary
            let resolved = context.resolve(
                Text(model.hexString)
                    .font(.system(size: fontSize, design: .monospaced))
                    .foregroundColor(fg)
            )
            var clipped = context
            clipped.clip(to: Path(textRect))
            let anchor: UnitPoint = isRtl ? .trailing : .leading
            let pt = CGPoint(x: isRtl ? textRect.maxX : textRect.minX, y: textRect.midY)
            clipped.draw(resolved, at: pt, anchor: anchor)
        }

        if !hasExplicitBorder {
            let bw = min(CGFloat(NvColorPickerModel.borderWidthPx), min(w, h) * 0.25)
            let half = bw * 0.5
            let sr = rect.insetBy(dx: half, dy: half)
            let border = model.tint ?? NvColorPickerModel.defaultBorderColor(dark: isDark)
            if let stroke = NvSceneRenderer.color(NvColor(border)) {
                let sp = radius > 0 ? Path(roundedRect: sr, cornerRadius: max(0, radius - half)) : Path(sr)
                context.stroke(sp, with: .color(stroke), lineWidth: bw)
            }
        }
    }

    private static func drawCheckerboard(in rect: CGRect, clipPath: Path, isDark: Bool, into context: inout GraphicsContext) {
        let tile = max(2.0, CGFloat(NvColorPickerModel.checkerSizePx))
        let light = NvSceneRenderer.color(NvColor(NvColorPickerModel.defaultCheckerLightColor(dark: isDark))) ?? .white
        let dark = NvSceneRenderer.color(NvColor(NvColorPickerModel.defaultCheckerDarkColor(dark: isDark))) ?? .gray
        var clipped = context
        clipped.clip(to: clipPath)
        clipped.fill(Path(rect), with: .color(light))
        let cols = max(0, Int(ceil(rect.width / tile)))
        let rows = max(0, Int(ceil(rect.height / tile)))
        for r in 0..<rows {
            let y = rect.minY + CGFloat(r) * tile
            for c in 0..<cols where ((r + c) & 1) == 1 {
                let x = rect.minX + CGFloat(c) * tile
                clipped.fill(Path(CGRect(x: x, y: y, width: tile, height: tile)), with: .color(dark))
            }
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.color_picker` overlay descriptor collected by a
    /// registered ``NvColorPickerOverlayComponent`` in paint order with surface-space bounds.
    func colorPickers() -> [NvColorPickerDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvColorPickerDescriptor.self)
        }
    }
}

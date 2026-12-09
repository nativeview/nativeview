#if os(iOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSliderApple
import NativeViewSwiftUI
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.slider` node in surface coordinates.
public struct NvSliderDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvSliderModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
    public let normalizedRange: ClosedRange<Double>
    public let hasValidSpan: Bool
    public let background: NvColor?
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
        model: NvSliderModel,
        coreDisabled: Bool,
        background: NvColor? = nil,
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
        let (lo, hi) = model.normalizedBounds
        self.hasValidSpan = hi > lo
        self.normalizedRange = Double(lo)...(hi > lo ? Double(hi) : Double(lo) + 1.0)
        self.background = background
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

// MARK: - SwiftUI Native Slider View

internal final class NvSliderInteractionBox: @unchecked Sendable {
    var lastInteractedValue: Float?
}

internal struct NvSwiftUISliderView: View {
    let descriptor: NvSliderDescriptor
    let controller: NvSurfaceController
    @State private var snapRev: UInt = 0
    @State private var interaction = NvSliderInteractionBox()

    @MainActor
    internal func dispatchSliderEvent(_ event: NvSliderTables.Slider.Event, rawValue: Float) {
        guard !descriptor.isDisabled, descriptor.hasValidSpan else { return }
        let quantized = descriptor.model.quantize(rawValue)
        interaction.lastInteractedValue = quantized
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .tableEvent,
            payload: .tableWords(
                table: NvSliderTables.Slider.key,
                event: event.rawValue,
                p0: quantized.bitPattern
            )
        ))
    }

    @MainActor
    internal func makeValueBinding() -> Binding<Double> {
        Binding<Double>(
            get: {
                _ = snapRev
                return Double(descriptor.model.quantizedValue)
            },
            set: { newVal in
                dispatchSliderEvent(.change, rawValue: Float(newVal))
                snapRev &+= 1
            }
        )
    }

    @MainActor
    internal func handleEditingChanged(_ editing: Bool) {
        if !editing {
            let commitVal = interaction.lastInteractedValue ?? descriptor.model.quantizedValue
            interaction.lastInteractedValue = nil
            dispatchSliderEvent(.commit, rawValue: commitVal)
            interaction.lastInteractedValue = nil
            snapRev &+= 1
        }
    }

    @MainActor
    internal func clearStaleInteraction() {
        interaction.lastInteractedValue = nil
    }

    private var resolvedTint: Color? {
        if descriptor.isDisabled {
            return NvSceneRenderer.color(NvColor(NvSliderModel.defaultDisabledColor))
        }
        return descriptor.model.tint.flatMap { NvSceneRenderer.color(NvColor($0)) }
    }

    @ViewBuilder
    private var nativeSlider: some View {
        #if !os(tvOS)
        Slider(value: makeValueBinding(), in: descriptor.normalizedRange, onEditingChanged: handleEditingChanged)
            .labelsHidden()
        #else
        ProgressView(value: Double(descriptor.model.fraction), total: 1.0)
        #endif
    }

    var body: some View {
        let _ = snapRev
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let effectivelyDisabled = descriptor.isDisabled || !descriptor.hasValidSpan
        let a11yVal = descriptor.accessibilityValue ?? String(format: "%g", Double(descriptor.model.quantizedValue))

        let oriented: AnyView = descriptor.model.vertical
            ? AnyView(
                nativeSlider
                    .environment(\.layoutDirection, .leftToRight)
                    .frame(width: frame.height, height: frame.width)
                    .rotationEffect(.degrees(-90))
                    .frame(width: frame.width, height: frame.height)
            )
            : AnyView(nativeSlider.frame(width: frame.width, height: frame.height))

        let styled = oriented
            .tint(resolvedTint)
            .disabled(effectivelyDisabled)
            .onChange(of: descriptor.model.quantizedValue) { _ in clearStaleInteraction() }
            .nvOverlayChrome(
                background: descriptor.background,
                borderColor: descriptor.borderColor,
                borderWidth: descriptor.borderWidth,
                cornerRadius: radius
            )
            .accessibilityValue(Text(a11yVal))
            .modifier(NvSliderA11yMeta(label: descriptor.accessibilityLabel, hint: descriptor.accessibilityHint))
            .accessibilityHidden(descriptor.accessibilityHidden)

        let content = ZStack {
            styled
            if effectivelyDisabled {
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

private struct NvSliderA11yMeta: ViewModifier {
    let label: String
    let hint: String?
    func body(content: Content) -> some View {
        let labeled = label.isEmpty ? AnyView(content) : AnyView(content.accessibilityLabel(Text(label)))
        guard let hint, !hint.isEmpty else { return labeled }
        return AnyView(labeled.accessibilityHint(Text(hint)))
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.slider`
/// (`NvSliderTables.Slider.key`) nodes with native `SwiftUI.Slider`, dispatching
/// `SliderEvent::Change` and `SliderEvent::Commit` with `f32::to_bits()` in `p0` and deferring
/// whenever visual children exist.
public final class NvSliderOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvSliderTables.Slider.key }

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
            && table.bool(rowIndex, NvSliderTables.Slider.disabled) != true
    }

    #if os(iOS) || os(visionOS)
    private static let probeLock = NSLock()
    private nonisolated(unsafe) static var cachedIosThickness: (category: UIContentSizeCategory, height: CGFloat)?

    private static func resolveIosThickness() -> CGFloat {
        let base = CGFloat(NvSliderModel.thicknessPx)
        guard Thread.isMainThread else {
            probeLock.lock(); defer { probeLock.unlock() }
            return cachedIosThickness?.height ?? base
        }
        let category = MainActor.assumeIsolated { UIApplication.shared.preferredContentSizeCategory }
        probeLock.lock()
        if let cached = cachedIosThickness, cached.category == category { probeLock.unlock(); return cached.height }
        probeLock.unlock()
        let measured: CGFloat = MainActor.assumeIsolated {
            let h = UISlider(frame: .zero).intrinsicContentSize.height
            return h > 0 ? max(base, ceil(h)) : base
        }
        probeLock.lock(); cachedIosThickness = (category, measured); probeLock.unlock()
        return measured
    }
    #endif

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        let vertical = input.rowBits(NvSliderTables.Slider.vertical) != 0
        let insetX = NvLeafMeasureInput.clampNonNeg(input.padding_x) + NvLeafMeasureInput.clampNonNeg(input.border_width) * 2
        let insetY = NvLeafMeasureInput.clampNonNeg(input.padding_y) + NvLeafMeasureInput.clampNonNeg(input.border_width) * 2
        #if os(iOS) || os(visionOS)
        let thickness = Self.resolveIosThickness()
        #else
        let thickness = CGFloat(NvSliderModel.thicknessPx)
        #endif
        let defLen = CGFloat(NvSliderModel.defaultLengthPx)
        let cw = max(0, (vertical ? thickness : defLen) - insetX)
        let ch = max(0, (vertical ? defLen : thickness) - insetY)
        let thumbW = max(0, CGFloat(NvSliderModel.thumbDiameterPx) - insetX)
        let thumbH = max(0, CGFloat(NvSliderModel.thumbDiameterPx) - insetY)
        var iw = cw
        var ih = ch
        if !vertical {
            if UInt32(input.avail_width_kind) == nvAvailSpaceDefinite { iw = min(cw, NvLeafMeasureInput.clampNonNeg(input.avail_width)) }
            else if UInt32(input.avail_width_kind) == nvAvailSpaceMinContent { iw = thumbW }
        } else {
            if UInt32(input.avail_height_kind) == nvAvailSpaceDefinite { ih = min(ch, NvLeafMeasureInput.clampNonNeg(input.avail_height)) }
            else if UInt32(input.avail_height_kind) == nvAvailSpaceMinContent { ih = thumbH }
        }
        let outW = input.known_width.isFinite ? NvLeafMeasureInput.clampNonNeg(input.known_width) : iw
        let outH = input.known_height.isFinite ? NvLeafMeasureInput.clampNonNeg(input.known_height) : ih
        return CGSize(width: outW, height: outH)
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
        guard let model = NvSliderModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let payload = NvSliderDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isSubtreeDisabled(nodeIndex),
            background: tables.background(nodeIndex),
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
        if paintContext.tables.hasVisualChildren(paintContext.nodeIndex) { return }
        guard let decoded = NvSliderModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let effectiveDisabled = decoded.disabled || paintContext.tables.isSubtreeDisabled(paintContext.nodeIndex)
        let model = NvSliderModel(
            value: decoded.value,
            min: decoded.min,
            max: decoded.max,
            step: decoded.step,
            disabled: effectiveDisabled,
            vertical: decoded.vertical,
            label: decoded.label,
            tint: decoded.tint
        )
        let rect = paintContext.rect
        let inner = paintContext.tables.contentRect(paintContext.nodeIndex, borderBox: rect)
        let bgColor = paintContext.tables.background(paintContext.nodeIndex)
        let borderColor = paintContext.tables.borderColor(paintContext.nodeIndex)
        let borderWidth = paintContext.tables.borderWidth(paintContext.nodeIndex)
        let borderRadius = paintContext.tables.borderRadius(paintContext.nodeIndex)
        let nodeOpacity = paintContext.tables.opacity(paintContext.nodeIndex)

        var ctx = context
        if effectiveDisabled && nodeOpacity >= 1.0 { ctx.opacity *= 0.5 }

        let radius = NvOverlayGeometry.clampedCornerRadius(borderRadius, in: rect.size)
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = NvSceneRenderer.color(bgColor) {
            ctx.fill(shape, with: .color(bg))
        }
        Self.draw(model, in: inner, hasExplicitBackground: bgColor != nil, into: &ctx)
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
        guard let model = NvSliderModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .text,
            label: model.label,
            value: String(format: "%g", Double(model.quantizedValue))
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvSliderDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUISliderView(descriptor: desc, controller: controller).id(desc.id))
    }

    /// Paints a decoded `NvSliderModel` rail, active fill, and circular thumb using `NvSliderPolicy`.
    public static func draw(
        _ model: NvSliderModel,
        in rect: CGRect,
        hasExplicitBackground: Bool = false,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let frac = CGFloat(model.fraction)
        let accent = NvSceneRenderer.color(NvColor(model.effectiveFillColor())) ?? .accentColor
        let track = NvSceneRenderer.color(NvColor(NvSliderModel.defaultTrackColor)) ?? .gray
        let thumbFill = NvSceneRenderer.color(NvColor(NvSliderModel.defaultThumbColor)) ?? .white
        let thumbStroke = NvSceneRenderer.color(NvColor(model.effectiveThumbBorderColor())) ?? .gray

        let thumbD = min(CGFloat(NvSliderModel.thumbDiameterPx), min(w, h))
        let thumbR = max(thumbD * 0.5, 1.0)
        let railThick = max(min(CGFloat(NvSliderModel.railThicknessPx), thumbD), 1.0)
        let railR = railThick * 0.5

        let thumbCenter: CGPoint
        if model.vertical {
            let cx = rect.midX
            let railX = cx - railThick * 0.5
            let travel = max(h - thumbD, 0.0)
            let cy = rect.minY + thumbR + travel * (1.0 - frac)
            let inactiveH = min(max(cy - rect.minY, 0.0), h)
            if !hasExplicitBackground && inactiveH > 0 {
                context.fill(Path(roundedRect: CGRect(x: railX, y: rect.minY, width: railThick, height: inactiveH), cornerRadius: railR), with: .color(track))
            }
            let fillH = min(max(rect.maxY - cy, 0.0), h)
            if fillH > 0 {
                context.fill(Path(roundedRect: CGRect(x: railX, y: cy, width: railThick, height: fillH), cornerRadius: railR), with: .color(accent))
            }
            thumbCenter = CGPoint(x: cx, y: cy)
        } else {
            let cy = rect.midY
            let railY = cy - railThick * 0.5
            let travel = max(w - thumbD, 0.0)
            let cx = rect.minX + thumbR + travel * frac
            let inactiveW = min(max(rect.maxX - cx, 0.0), w)
            if !hasExplicitBackground && inactiveW > 0 {
                context.fill(Path(roundedRect: CGRect(x: cx, y: railY, width: inactiveW, height: railThick), cornerRadius: railR), with: .color(track))
            }
            let fillW = min(max(cx - rect.minX, 0.0), w)
            if fillW > 0 {
                context.fill(Path(roundedRect: CGRect(x: rect.minX, y: railY, width: fillW, height: railThick), cornerRadius: railR), with: .color(accent))
            }
            thumbCenter = CGPoint(x: cx, y: cy)
        }

        let thumbRect = CGRect(x: thumbCenter.x - thumbR, y: thumbCenter.y - thumbR, width: thumbR * 2, height: thumbR * 2)
        context.fill(Path(ellipseIn: thumbRect), with: .color(thumbFill))
        if thumbR > 2.0 {
            context.stroke(Path(ellipseIn: thumbRect.insetBy(dx: 0.5, dy: 0.5)), with: .color(thumbStroke), lineWidth: 1.0)
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.slider` overlay descriptor collected by a
    /// registered ``NvSliderOverlayComponent`` in paint order with surface-space bounds.
    func sliders() -> [NvSliderDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvSliderDescriptor.self)
        }
    }
}

import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewSwiftUI
import NativeViewToggleApple
import SwiftUI

/// Explicit `Visual` overrides read from a node's own table so unstyled native toggles keep
/// platform chrome while explicit backgrounds, borders, and corner radii forward cleanly.
public struct NvToggleStyleOverrides: Equatable, Sendable {
    public let background: NvColor?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat

    public init(
        background: NvColor? = nil,
        borderColor: NvColor? = nil,
        borderWidth: CGFloat = 0,
        borderRadius: CGFloat = 0
    ) {
        self.background = background
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.borderRadius = borderRadius
    }

    public static func decode(tables: NvRuntimeTables, nodeIndex: Int) -> NvToggleStyleOverrides {
        NvToggleStyleOverrides(
            background: tables.background(nodeIndex),
            borderColor: tables.borderColor(nodeIndex),
            borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex)
        )
    }
}

/// Mounted overlay descriptor for one standalone visible `nv.toggle` node in surface coordinates.
public struct NvToggleDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvToggleModel
    public let coreDisabled: Bool
    public let style: NvToggleStyleOverrides
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvToggleModel,
        coreDisabled: Bool,
        style: NvToggleStyleOverrides = NvToggleStyleOverrides(),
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
        self.style = style
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }

    public var isDisabled: Bool { model.disabled || coreDisabled }
}

// MARK: - SwiftUI Native Toggle View

private extension View {
    @ViewBuilder
    func hideToggleLabelsIf(_ hidden: Bool) -> some View {
        if hidden { self.labelsHidden() } else { self }
    }

    @ViewBuilder
    func applySwitchToggleStyle() -> some View {
        #if os(macOS) || os(iOS) || os(visionOS)
        self.toggleStyle(.switch)
        #else
        self
        #endif
    }

    @ViewBuilder
    func applyToggleChrome(style: NvToggleStyleOverrides, cornerRadius: CGFloat) -> some View {
        let withBg = self.background(NvSceneRenderer.color(style.background) ?? .clear)
        let clipped: AnyView = cornerRadius > 0
            ? AnyView(withBg.clipShape(RoundedRectangle(cornerRadius: cornerRadius)))
            : AnyView(withBg)
        if style.borderWidth > 0, let stroke = NvSceneRenderer.color(style.borderColor) {
            clipped.overlay(
                RoundedRectangle(cornerRadius: cornerRadius)
                    .strokeBorder(stroke, lineWidth: style.borderWidth)
            )
        } else {
            clipped
        }
    }

    @ViewBuilder
    func applyToggleA11yLabel(_ label: String) -> some View {
        if !label.isEmpty { self.accessibilityLabel(Text(label)) } else { self }
    }

    @ViewBuilder
    func applyToggleA11yValue(_ value: String?) -> some View {
        if let value, !value.isEmpty { self.accessibilityValue(Text(value)) } else { self }
    }

    @ViewBuilder
    func applyToggleA11yHint(_ hint: String?) -> some View {
        if let hint, !hint.isEmpty { self.accessibilityHint(Text(hint)) } else { self }
    }

    @ViewBuilder
    func absorbToggleDisabledHits(width: CGFloat, height: CGFloat) -> some View {
        #if os(tvOS)
        self
            .frame(width: width, height: height)
            .contentShape(Rectangle())
            .onTapGesture {}
            .accessibilityHidden(true)
        #else
        self
            .frame(width: width, height: height)
            .contentShape(Rectangle())
            .highPriorityGesture(DragGesture(minimumDistance: 0))
            .accessibilityHidden(true)
        #endif
    }
}

internal struct NvSwiftUIToggleView: View {
    let descriptor: NvToggleDescriptor
    let controller: NvSurfaceController
    @State private var snapRev: UInt = 0

    @MainActor
    internal func dispatchPressIfEnabled() {
        guard !descriptor.isDisabled else { return }
        let frame = descriptor.frame
        controller.dispatchEvent(NvEvent(
            surfaceId: controller.surfaceId,
            nodeId: descriptor.id.raw,
            timestampUs: NvEvent.nowUs(),
            kind: .press,
            payload: .point(x: Float(frame.midX), y: Float(frame.midY))
        ))
    }

    private var resolvedTint: Color? {
        descriptor.model.tint.flatMap { NvSceneRenderer.color(NvColor($0)) }
    }

    var body: some View {
        let _ = snapRev
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.style.borderRadius, in: frame.size)

        let nativeToggle = Toggle(
            isOn: Binding(
                get: {
                    _ = snapRev
                    return descriptor.model.checked
                },
                set: { _ in
                    dispatchPressIfEnabled()
                    snapRev &+= 1
                }
            )
        ) {
            Text(descriptor.model.label)
                .lineLimit(1)
                .truncationMode(.tail)
        }
        .applySwitchToggleStyle()
        .hideToggleLabelsIf(descriptor.model.label.isEmpty)
        .tint(resolvedTint)
        .disabled(descriptor.isDisabled)
        .frame(width: frame.width, height: frame.height)
        .applyToggleChrome(style: descriptor.style, cornerRadius: radius)
        .applyToggleA11yLabel(descriptor.accessibilityLabel)
        .applyToggleA11yValue(descriptor.accessibilityValue)
        .applyToggleA11yHint(descriptor.accessibilityHint)
        .accessibilityHidden(descriptor.accessibilityHidden)

        let content = ZStack {
            nativeToggle
            if descriptor.isDisabled {
                Color.clear.absorbToggleDisabledHits(width: frame.width, height: frame.height)
            }
        }

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                content
                    .offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.toggle`
/// (`NvToggleTables.Toggle.key`) nodes with native `SwiftUI.Toggle` on macOS/iOS/visionOS,
/// dispatching `.press` via `NvSurfaceController` and deferring whenever visual children exist.
public final class NvToggleOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvToggleTables.Toggle.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(visionOS)
        true
        #else
        false
        #endif
    }

    public var paintsOwnChrome: Bool { true }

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
        if tables.hasVisualChildren(nodeIndex) {
            return nil
        }
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        guard let model = NvToggleModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let payload = NvToggleDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isDisabled(nodeIndex),
            style: NvToggleStyleOverrides.decode(tables: tables, nodeIndex: nodeIndex),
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
        if paintContext.tables.hasVisualChildren(paintContext.nodeIndex) {
            return
        }
        guard let decoded = NvToggleModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let effectiveDisabled = decoded.disabled || paintContext.tables.isDisabled(paintContext.nodeIndex)
        let model = NvToggleModel(
            checked: decoded.checked,
            disabled: effectiveDisabled,
            label: decoded.label,
            tint: decoded.tint
        )
        let rect = paintContext.rect
        let style = NvToggleStyleOverrides.decode(tables: paintContext.tables, nodeIndex: paintContext.nodeIndex)
        let radius = NvOverlayGeometry.clampedCornerRadius(
            style.borderRadius > 0 ? style.borderRadius : paintContext.cornerRadius,
            in: rect.size
        )
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)
        if let bg = NvSceneRenderer.color(style.background) {
            context.fill(shape, with: .color(bg))
        }
        if radius > 0 {
            var clipped = context
            clipped.clip(to: shape)
            Self.draw(model, in: rect, into: &clipped)
        } else {
            Self.draw(model, in: rect, into: &context)
        }
        if style.borderWidth > 0, let stroke = NvSceneRenderer.color(style.borderColor) {
            let inset = style.borderWidth * 0.5
            let sr = rect.width > style.borderWidth && rect.height > style.borderWidth
                ? rect.insetBy(dx: inset, dy: inset)
                : rect
            let strokePath = radius > 0
                ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset))
                : Path(sr)
            context.stroke(strokePath, with: .color(stroke), lineWidth: style.borderWidth)
        }
    }

    public func accessibilityInfo(
        tables: NvRuntimeTables,
        table: TableReader,
        rowIndex: Int,
        nodeIndex: Int
    ) -> NvOverlayAccessibilityInfo? {
        if tables.hasVisualChildren(nodeIndex) {
            return nil
        }
        guard let model = NvToggleModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.checked ? "1" : "0"
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvToggleDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(NvSwiftUIToggleView(descriptor: desc, controller: controller).id(desc.id))
    }

    /// Paints a decoded `NvToggleModel` capsule track and circular thumb directly into `rect`.
    public static func draw(_ model: NvToggleModel, in rect: CGRect, into context: inout GraphicsContext) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let trackH = min(h, w / 1.5)
        let trackW = min(trackH * 1.8, w)
        guard trackH > 0, trackW > 0 else { return }

        let ox = rect.minX + (w - trackW) * 0.5
        let oy = rect.minY + (h - trackH) * 0.5
        let radius = trackH * 0.5

        let trackRgba: Rgba
        if model.checked {
            let base = model.tint ?? Rgba(r: 0, g: 122, b: 255, a: 255)
            let alpha = model.disabled ? base.a / 2 : base.a
            trackRgba = Rgba(r: base.r, g: base.g, b: base.b, a: alpha)
        } else {
            trackRgba = Rgba(r: 142, g: 142, b: 147, a: model.disabled ? 48 : 96)
        }

        let trackRect = CGRect(x: ox, y: oy, width: trackW, height: trackH)
        context.fill(
            Path(roundedRect: trackRect, cornerRadius: radius),
            with: .color(NvSceneRenderer.color(NvColor(trackRgba)) ?? .clear)
        )

        let inset = min(min(max(trackH * 0.1, 1.5), 3.0), trackH * 0.4)
        let thumbR = max(trackH * 0.5 - inset, 1.0)
        let thumbCx = model.checked ? (ox + trackW - inset - thumbR) : (ox + inset + thumbR)
        let thumbCy = oy + trackH * 0.5
        let thumbRect = CGRect(x: thumbCx - thumbR, y: thumbCy - thumbR, width: thumbR * 2, height: thumbR * 2)
        let thumbAlpha: UInt8 = model.disabled ? 180 : 255
        context.fill(
            Path(ellipseIn: thumbRect),
            with: .color(NvSceneRenderer.color(NvColor(Rgba(r: 255, g: 255, b: 255, a: thumbAlpha))) ?? .clear)
        )
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.toggle` overlay descriptor collected by a
    /// registered ``NvToggleOverlayComponent`` in paint order with surface-space bounds.
    func toggles() -> [NvToggleDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvToggleDescriptor.self)
        }
    }
}

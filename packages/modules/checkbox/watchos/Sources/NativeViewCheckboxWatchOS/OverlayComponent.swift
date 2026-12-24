import CNvAbi
import Foundation
import NativeViewCheckboxApple
import NativeViewHost
import NativeViewHostAbi
import NativeViewWatchOS
import SwiftUI

/// Mounted overlay descriptor for one standalone visible `nv.checkbox` node in surface coordinates.
public struct NvCheckboxDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvCheckboxModel
    public let coreDisabled: Bool
    public let isDisabled: Bool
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
        model: NvCheckboxModel,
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

// MARK: - SwiftUI Native Checkbox View

internal struct NvSwiftUICheckboxView: View {
    let descriptor: NvCheckboxDescriptor
    let controller: NvSurfaceController
    @State private var snapRev: UInt = 0

    @MainActor
    internal func activateIfEnabled() {
        controller.dispatchOverlayPress(nodeId: descriptor.id, frame: descriptor.frame, enabled: !descriptor.isDisabled)
    }

    private var resolvedTint: Color? {
        if descriptor.isDisabled {
            return NvSceneRenderer.color(NvColor(NvCheckboxModel.defaultDisabledColor))
        }
        return descriptor.model.tint.flatMap { NvSceneRenderer.color(NvColor($0)) }
    }

    private var symbolName: String {
        switch descriptor.model.state {
        case .checked: "checkmark.square.fill"
        case .indeterminate: "minus.square.fill"
        case .unchecked: "square"
        }
    }

    @MainActor
    internal func makeMixedBindings() -> [Binding<Bool>] {
        [
            Binding(get: { _ = snapRev; return true }, set: { next in if !next { activateIfEnabled(); snapRev &+= 1 } }),
            Binding(get: { _ = snapRev; return false }, set: { next in if next { activateIfEnabled(); snapRev &+= 1 } }),
        ]
    }

    @ViewBuilder
    private var nativeControl: some View {
        #if os(macOS)
        Group {
            if descriptor.model.isIndeterminate {
                Toggle(sources: makeMixedBindings(), isOn: \.self) { EmptyView() }
            } else {
                Toggle(isOn: Binding(
                    get: { _ = snapRev; return descriptor.model.isChecked },
                    set: { _ in activateIfEnabled(); snapRev &+= 1 }
                )) { EmptyView() }
            }
        }
        .toggleStyle(.checkbox)
        .labelsHidden()
        #else
        let iconRgba = descriptor.model.state == .unchecked
            ? descriptor.model.effectiveBorderColor(disabled: descriptor.isDisabled)
            : descriptor.model.effectiveFillColor(disabled: descriptor.isDisabled)
        let iconColor: Color = NvSceneRenderer.color(NvColor(iconRgba)) ?? (descriptor.model.state == .unchecked ? .secondary : .accentColor)
        Button {
            activateIfEnabled()
            snapRev &+= 1
        } label: {
            Image(systemName: symbolName)
                .resizable()
                .scaledToFit()
                .padding(2)
                .foregroundStyle(iconColor)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(descriptor.model.isChecked ? [.isButton, .isSelected] : .isButton)
        #endif
    }

    var body: some View {
        let _ = snapRev
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.borderRadius, in: frame.size)
        let a11yVal = descriptor.accessibilityValue ?? (descriptor.model.isIndeterminate ? "mixed" : (descriptor.model.isChecked ? "1" : "0"))

        let base = nativeControl
            .tint(resolvedTint)
            .disabled(descriptor.isDisabled)
            .frame(width: frame.width, height: frame.height)
            .nvOverlayChrome(
                background: descriptor.background,
                borderColor: descriptor.borderColor,
                borderWidth: descriptor.borderWidth,
                cornerRadius: radius
            )
            .accessibilityValue(Text(a11yVal))
            .modifier(NvCheckboxA11yMeta(label: descriptor.accessibilityLabel, hint: descriptor.accessibilityHint))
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

private struct NvCheckboxA11yMeta: ViewModifier {
    let label: String
    let hint: String?
    func body(content: Content) -> some View {
        let withLabel: AnyView = label.isEmpty ? AnyView(content) : AnyView(content.accessibilityLabel(Text(label)))
        if let hint, !hint.isEmpty { withLabel.accessibilityHint(Text(hint)) } else { withLabel }
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.checkbox`
/// (`NvCheckboxTables.Checkbox.key`) nodes with native `SwiftUI.Toggle` (`.checkbox` on macOS,
/// tri-state mixed sources) or SF-Symbol `SwiftUI.Button` on iOS/visionOS, dispatching `.press`
/// via `NvSurfaceController` and deferring whenever visual children exist.
public final class NvCheckboxOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvCheckboxTables.Checkbox.key }

    public var mountsNativeOverlays: Bool {
        #if os(macOS) || os(iOS) || os(visionOS)
        true
        #else
        false
        #endif
    }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        #if os(macOS)
        let sz = CGFloat(NvCheckboxModel.defaultBoxSizePx)
        #else
        let sz = max(CGFloat(NvCheckboxModel.defaultBoxSizePx), 24)
        #endif
        return input.measureFixedBox(width: sz, height: sz)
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
        guard let model = NvCheckboxModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let payload = NvCheckboxDescriptor(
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
        guard let decoded = NvCheckboxModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let effectiveDisabled = decoded.disabled || paintContext.tables.isSubtreeDisabled(paintContext.nodeIndex)
        let model = NvCheckboxModel(state: decoded.state, disabled: effectiveDisabled, label: decoded.label, tint: decoded.tint)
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
        let explicitRadius: CGFloat? = (bgColor != nil || borderWidth > 0 || borderRadius > 0) ? borderRadius : nil
        Self.draw(model, in: inner, hasExplicitBackground: bgColor != nil, hasExplicitBorder: borderWidth > 0, explicitRadius: explicitRadius, into: &ctx)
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
        guard let model = NvCheckboxModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        let val = model.isIndeterminate ? "mixed" : (model.isChecked ? "1" : "0")
        return NvOverlayAccessibilityInfo(role: .button, label: model.label, value: val)
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvCheckboxDescriptor.self) else { return AnyView(EmptyView()) }
        return AnyView(NvSwiftUICheckboxView(descriptor: desc, controller: controller).id(desc.id))
    }

    /// Paints a decoded `NvCheckboxModel` box and check/dash mark using generated `NvCheckboxPolicy`.
    public static func draw(
        _ model: NvCheckboxModel,
        in rect: CGRect,
        hasExplicitBackground: Bool = false,
        hasExplicitBorder: Bool = false,
        explicitRadius: CGFloat? = nil,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let boxSz = min(w, h)
        let ox = rect.minX + (w - boxSz) * 0.5
        let oy = rect.minY + (h - boxSz) * 0.5
        let boxRect = CGRect(x: ox, y: oy, width: boxSz, height: boxSz)
        let rawRadius = explicitRadius ?? CGFloat(NvCheckboxModel.cornerRadiusPx)
        let radius = min(rawRadius, boxSz * 0.5)

        if model.state != .unchecked {
            if !hasExplicitBackground {
                let fill = model.effectiveFillColor()
                context.fill(
                    Path(roundedRect: boxRect, cornerRadius: radius),
                    with: .color(NvSceneRenderer.color(NvColor(fill)) ?? .clear)
                )
            }
            let strokeW = min(max(boxSz * 0.12, 1.5), 3.0)
            let checkColor = NvSceneRenderer.color(NvColor(NvCheckboxModel.defaultCheckColor)) ?? .white
            var mark = Path()
            if model.isChecked {
                mark.move(to: CGPoint(x: ox + boxSz * 0.24, y: oy + boxSz * 0.52))
                mark.addLine(to: CGPoint(x: ox + boxSz * 0.43, y: oy + boxSz * 0.72))
                mark.addLine(to: CGPoint(x: ox + boxSz * 0.77, y: oy + boxSz * 0.30))
            } else {
                let midY = oy + boxSz * 0.5
                mark.move(to: CGPoint(x: ox + boxSz * 0.25, y: midY))
                mark.addLine(to: CGPoint(x: ox + boxSz * 0.75, y: midY))
            }
            context.stroke(mark, with: .color(checkColor), style: StrokeStyle(lineWidth: strokeW, lineCap: .round, lineJoin: .round))
        } else {
            if !hasExplicitBackground {
                let fill = NvCheckboxModel.defaultFillColor
                if fill.a > 0 {
                    context.fill(
                        Path(roundedRect: boxRect, cornerRadius: radius),
                        with: .color(NvSceneRenderer.color(NvColor(fill)) ?? .clear)
                    )
                }
            }
            if !hasExplicitBorder {
                let bw = min(CGFloat(NvCheckboxModel.borderWidthPx), boxSz * 0.25)
                let half = bw * 0.5
                let sr = boxRect.insetBy(dx: half, dy: half)
                let strokeColor = NvSceneRenderer.color(NvColor(model.effectiveBorderColor())) ?? .gray
                context.stroke(
                    Path(roundedRect: sr, cornerRadius: max(0, radius - half)),
                    with: .color(strokeColor),
                    lineWidth: bw
                )
            }
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.checkbox` overlay descriptor collected by a
    /// registered ``NvCheckboxOverlayComponent`` in paint order with surface-space bounds.
    func checkboxes() -> [NvCheckboxDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvCheckboxDescriptor.self)
        }
    }
}

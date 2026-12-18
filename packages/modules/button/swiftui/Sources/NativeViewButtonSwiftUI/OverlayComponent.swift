import CNvAbi
import CoreGraphics
import Foundation
import NativeViewButtonApple
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Explicit `Visual` and `Typography` overrides read from a node's own tables so unstyled native
/// buttons preserve platform appearance while explicit styles forward cleanly.
public struct NvButtonStyleOverrides: Equatable, Sendable {
    public let background: NvColor?
    public let borderColor: NvColor?
    public let borderWidth: CGFloat
    public let borderRadius: CGFloat
    public let textColor: NvColor?
    public let fontSize: CGFloat?
    public let fontWeight: UInt16?
    public let italic: Bool
    public let fontFamily: String

    public init(
        background: NvColor? = nil,
        borderColor: NvColor? = nil,
        borderWidth: CGFloat = 0,
        borderRadius: CGFloat = 0,
        textColor: NvColor? = nil,
        fontSize: CGFloat? = nil,
        fontWeight: UInt16? = nil,
        italic: Bool = false,
        fontFamily: String = ""
    ) {
        self.background = background
        self.borderColor = borderColor
        self.borderWidth = borderWidth
        self.borderRadius = borderRadius
        self.textColor = textColor
        self.fontSize = fontSize
        self.fontWeight = fontWeight
        self.italic = italic
        self.fontFamily = fontFamily
    }

    public static func decode(tables: NvRuntimeTables, nodeIndex: Int) -> NvButtonStyleOverrides {
        var textColor: NvColor?
        var fontSize: CGFloat?
        var fontWeight: UInt16?
        var italic = false
        var fontFamily = ""

        if let typography = tables.typography, let r = tables.row(typography, nodeIndex) {
            let mask = typography.explicitMask(r)
            if (mask & NvTables.Typography.color.explicitMask) != 0 {
                textColor = NvColor(typography.color(r, NvTables.Typography.color))
            }
            if (mask & NvTables.Typography.fontSize.explicitMask) != 0,
               let s = typography.f32(r, NvTables.Typography.fontSize),
               s.isFinite, s > 0
            {
                fontSize = CGFloat(s)
            }
            if (mask & NvTables.Typography.fontWeight.explicitMask) != 0,
               let w = typography.u32(r, NvTables.Typography.fontWeight),
               w > 0
            {
                fontWeight = UInt16(truncatingIfNeeded: w)
            }
            if (mask & NvTables.Typography.fontStyle.explicitMask) != 0 {
                italic = (typography.enumValue(r, NvTables.Typography.fontStyle) ?? 0) != NvFontStyle.normal.rawValue
            }
            if (mask & NvTables.Typography.fontFamily.explicitMask) != 0,
               let span = typography.str(r, NvTables.Typography.fontFamily)
            {
                fontFamily = tables.scene.text(span) ?? ""
            }
        }

        return NvButtonStyleOverrides(
            background: tables.background(nodeIndex),
            borderColor: tables.borderColor(nodeIndex),
            borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex),
            textColor: textColor,
            fontSize: fontSize,
            fontWeight: fontWeight,
            italic: italic,
            fontFamily: fontFamily
        )
    }
}

/// Mounted overlay descriptor for one standalone visible `nv.button` node in surface coordinates.
public struct NvButtonDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvButtonModel
    public let coreDisabled: Bool
    public let style: NvButtonStyleOverrides
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvButtonModel,
        coreDisabled: Bool,
        style: NvButtonStyleOverrides,
        opacity: Double,
        accessibilityLabel: String,
        accessibilityHint: String?,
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

    public var isDisabled: Bool { model.isEffectivelyDisabled || coreDisabled }
}

// MARK: - SwiftUI Native Button View

private extension View {
    @ViewBuilder
    func applyButtonStyle(for descriptor: NvButtonDescriptor, cornerRadius: CGFloat) -> some View {
        let hasCustomBg = descriptor.style.background != nil
        if hasCustomBg {
            self
                .buttonStyle(.plain)
                .background(NvSceneRenderer.color(descriptor.style.background) ?? .clear)
                .clipShape(RoundedRectangle(cornerRadius: cornerRadius))
        } else {
            switch descriptor.model.variant {
            case .primary, .destructive:
                self.buttonStyle(.borderedProminent)
            case .secondary:
                self.buttonStyle(.bordered)
            case .outline:
                self.buttonStyle(.plain)
            case .glass:
                #if !os(visionOS)
                if #available(iOS 26.0, macOS 26.0, tvOS 26.0, watchOS 26.0, *) {
                    self.buttonStyle(.glass)
                } else {
                    self.buttonStyle(.bordered)
                }
                #else
                self.buttonStyle(.bordered)
                #endif
            case .ghost:
                #if os(tvOS)
                if #available(tvOS 17.0, *) {
                    self.buttonStyle(.borderless)
                } else {
                    self.buttonStyle(.plain)
                }
                #else
                self.buttonStyle(.borderless)
                #endif
            }
        }
    }

    @ViewBuilder
    func applyButtonControlSize(_ size: NvButtonSize) -> some View {
        #if !os(tvOS)
        switch size {
        case .sm:
            self.controlSize(.small)
        case .md:
            self.controlSize(.regular)
        case .lg:
            self.controlSize(.large)
        }
        #else
        self
        #endif
    }

    @ViewBuilder
    func applyButtonFont(style: NvButtonStyleOverrides, metrics: NvButtonMetrics) -> some View {
        if style.fontSize != nil || style.fontWeight != nil || style.italic || !style.fontFamily.isEmpty {
            let size = style.fontSize ?? CGFloat(metrics.fontSizePx)
            let weight = NvSceneRenderer.swiftUIWeight(style.fontWeight ?? 600)
            let base = !style.fontFamily.isEmpty
                ? Font.custom(style.fontFamily, size: size).weight(weight)
                : Font.system(size: size, weight: weight)
            self.font(style.italic ? base.italic() : base)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyButtonForeground(_ color: Color?) -> some View {
        if let color {
            self.foregroundStyle(color)
        } else {
            self
        }
    }

    @ViewBuilder
    func applyButtonCornerClip(_ radius: CGFloat, apply: Bool) -> some View {
        if apply && radius > 0 {
            self.clipShape(RoundedRectangle(cornerRadius: radius))
        } else {
            self
        }
    }

    @ViewBuilder
    func applyButtonBorderOverlay(color: Color?, width: CGFloat, radius: CGFloat) -> some View {
        if let color, width > 0 {
            self.overlay(
                RoundedRectangle(cornerRadius: radius)
                    .strokeBorder(color, lineWidth: width)
            )
        } else {
            self
        }
    }

    @ViewBuilder
    func applyAccessibilityValue(_ value: String?) -> some View {
        if let value, !value.isEmpty {
            self.accessibilityValue(Text(value))
        } else {
            self
        }
    }

    @ViewBuilder
    func applyAccessibilityHint(_ hint: String?) -> some View {
        if let hint, !hint.isEmpty {
            self.accessibilityHint(Text(hint))
        } else {
            self
        }
    }
}

internal struct NvSwiftUIButtonView: View {
    let descriptor: NvButtonDescriptor
    let controller: NvSurfaceController
    @Environment(\.colorScheme) private var colorScheme

    @MainActor
    internal func dispatchPressIfEnabled() {
        controller.dispatchOverlayPress(nodeId: descriptor.id, frame: descriptor.frame, enabled: !descriptor.isDisabled)
    }

    private var resolvedTint: Color? {
        if let tint = descriptor.model.tint {
            return NvSceneRenderer.color(NvColor(tint))
        }
        if descriptor.model.variant == .destructive {
            return .red
        }
        return nil
    }

    private var resolvedForeground: Color? {
        if let explicit = descriptor.style.textColor {
            return NvSceneRenderer.color(explicit)
        }
        if let tint = descriptor.model.tint,
           descriptor.model.variant == .ghost || descriptor.model.variant == .outline
        {
            return NvSceneRenderer.color(NvColor(tint))
        }
        return nil
    }

    private var resolvedBorder: (color: Color?, width: CGFloat) {
        if descriptor.style.borderWidth > 0, let explicit = descriptor.style.borderColor {
            return (NvSceneRenderer.color(explicit), descriptor.style.borderWidth)
        }
        if descriptor.model.variant == .outline {
            let palette = descriptor.model.palette(dark: colorScheme == .dark)
            let c = descriptor.model.tint ?? palette.border
            return (NvSceneRenderer.color(NvColor(c)), CGFloat(descriptor.model.metrics.borderWidthPx))
        }
        return (nil, 0)
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let metrics = descriptor.model.metrics
        let rawRadius = descriptor.style.borderRadius > 0
            ? descriptor.style.borderRadius
            : CGFloat(metrics.cornerRadiusPx)
        let clampedRadius = NvOverlayGeometry.clampedCornerRadius(rawRadius, in: frame.size)
        let border = resolvedBorder
        let role: ButtonRole? = descriptor.model.variant == .destructive ? .destructive : nil

        let nativeButton = Button(role: role) {
            dispatchPressIfEnabled()
        } label: {
            Group {
                if descriptor.model.loading {
                    ProgressView()
                        #if !os(tvOS)
                        .controlSize(.small)
                        #endif
                } else {
                    Text(descriptor.model.label)
                        .lineLimit(1)
                        .truncationMode(.tail)
                }
            }
            .applyButtonFont(style: descriptor.style, metrics: metrics)
            .applyButtonForeground(resolvedForeground)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
        .frame(width: frame.width, height: frame.height)
        .applyButtonStyle(for: descriptor, cornerRadius: clampedRadius)
        .applyButtonControlSize(descriptor.model.size)
        .tint(resolvedTint)
        .applyButtonCornerClip(clampedRadius, apply: descriptor.style.borderRadius > 0)
        .applyButtonBorderOverlay(color: border.color, width: border.width, radius: clampedRadius)
        .disabled(descriptor.isDisabled)
        .accessibilityLabel(Text(descriptor.accessibilityLabel))
        .applyAccessibilityValue(descriptor.accessibilityValue)
        .applyAccessibilityHint(descriptor.accessibilityHint)
        .accessibilityHidden(descriptor.accessibilityHidden)

        let buttonContent = ZStack {
            nativeButton
            if descriptor.isDisabled {
                Color.clear.nvAbsorbDisabledHits(width: frame.width, height: frame.height)
            }
        }

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                buttonContent
                    .offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.button`
/// (`NvButtonTables.Button.key`) nodes with native `SwiftUI.Button`, forwarding explicit `Visual`
/// and `Typography` overrides and dispatching `.press` via `NvSurfaceController`. Defers when
/// visual children exist (excluding `display: none`) so composite buttons render their children.
public final class NvButtonOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public init() {}

    public var tableKey: Key64 { NvButtonTables.Button.key }

    public var mountsNativeOverlays: Bool { true }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        if input.hasVisualChildren { return nil }
        var sz = Int(input.rowBits(NvButtonTables.Button.size, fallback: 1))
        if sz >= NvButtonPolicy.buttonHeightPx.count { sz = 1 }
        let minH = CGFloat(NvButtonPolicy.buttonHeightPx[sz])
        let padX = CGFloat(NvButtonPolicy.buttonHpadPx[sz])
        let padY = CGFloat(NvButtonPolicy.buttonVpadPx[sz])
        let fontSize: Float = (input.hasExplicitFontSize && input.font_size.isFinite && input.font_size > 0)
            ? input.font_size : Float(NvButtonPolicy.buttonFontSizePx[sz])
        let fontWeight: UInt16 = (input.hasExplicitFontWeight && input.font_weight > 0) ? input.font_weight : 600
        let expPx = NvLeafMeasureInput.clampNonNeg(input.padding_x)
        let expPy = NvLeafMeasureInput.clampNonNeg(input.padding_y)
        let expBw = NvLeafMeasureInput.clampNonNeg(input.border_width)
        let extraPx = max(0, padX * 2 - expPx)
        let extraPy = max(0, padY * 2 - expPy)
        let minCw = max(0, minH - expPx - expBw * 2)
        let minCh = max(0, minH - expPy - expBw * 2)
        let maxTextW: Float
        if input.known_width.isFinite {
            maxTextW = Float(max(0, NvLeafMeasureInput.clampNonNeg(input.known_width) - extraPx))
        } else if UInt32(input.avail_width_kind) == nvAvailSpaceDefinite {
            maxTextW = Float(max(0, NvLeafMeasureInput.clampNonNeg(input.avail_width) - extraPx))
        } else if UInt32(input.avail_width_kind) == nvAvailSpaceMinContent {
            maxTextW = 0
        } else {
            maxTextW = .infinity
        }
        let label = input.rowString(NvButtonTables.Button.label)
        var textW: CGFloat = 0
        var textH: CGFloat = CGFloat(fontSize) * 1.2
        if !label.isEmpty {
            let s = textMeasurer.measure(label, fontSize: fontSize, fontWeight: fontWeight, maxWidth: maxTextW)
            textW = s.width
            textH = s.height
        }
        if input.rowBits(NvButtonTables.Button.loading) != 0 {
            let s = textMeasurer.measure("...", fontSize: fontSize, fontWeight: fontWeight, maxWidth: maxTextW)
            textW = max(textW, s.width)
            textH = max(textH, s.height)
        }
        let outW = input.known_width.isFinite ? NvLeafMeasureInput.clampNonNeg(input.known_width) : max(textW + extraPx, minCw)
        let outH = input.known_height.isFinite ? NvLeafMeasureInput.clampNonNeg(input.known_height) : max(textH + extraPy, minCh)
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
        if tables.hasVisualChildren(nodeIndex) {
            return nil
        }
        let clipped = visibleClip.map { borderBox.intersection($0) } ?? borderBox
        guard !clipped.isNull, clipped.width > 0, clipped.height > 0 else { return nil }
        guard let model = NvButtonModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let a11yLabel = a11y?.label?.isEmpty == false ? a11y?.label : nil
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let payload = NvButtonDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            coreDisabled: tables.isDisabled(nodeIndex),
            style: NvButtonStyleOverrides.decode(tables: tables, nodeIndex: nodeIndex),
            opacity: opacity,
            accessibilityLabel: a11yLabel ?? model.label,
            accessibilityHint: hint,
            accessibilityValue: explicitValue ?? (model.loading ? "busy" : nil),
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
        guard let model = NvButtonModel.decode(
            table: paintContext.table,
            row: paintContext.rowIndex,
            resolveText: { paintContext.tables.scene.text($0) }
        ) else { return }
        let rect = paintContext.rect
        guard rect.width.isFinite, rect.height.isFinite, rect.width > 0, rect.height > 0 else { return }

        let style = NvButtonStyleOverrides.decode(tables: paintContext.tables, nodeIndex: paintContext.nodeIndex)
        let palette = model.palette(dark: context.environment.colorScheme == .dark)
        let metrics = model.metrics
        let disabled = model.isEffectivelyDisabled || paintContext.tables.isDisabled(paintContext.nodeIndex)
        let nodeOpacity = paintContext.tables.opacity(paintContext.nodeIndex)
        let effOpacity = (disabled && nodeOpacity >= 1.0) ? 0.5 : 1.0

        var ctx = context
        if effOpacity < 1.0 { ctx.opacity *= effOpacity }

        let radius = NvOverlayGeometry.clampedCornerRadius(
            style.borderRadius > 0 ? style.borderRadius : CGFloat(metrics.cornerRadiusPx),
            in: rect.size
        )
        let shape = radius > 0 ? Path(roundedRect: rect, cornerRadius: radius) : Path(rect)

        let fillRgba: Rgba = {
            if let explicit = style.background { return Rgba(packed: explicit.packed) }
            if (model.variant == .primary || model.variant == .destructive), let tint = model.tint { return tint }
            return palette.fill
        }()
        if let fill = NvSceneRenderer.color(NvColor(fillRgba)) {
            ctx.fill(shape, with: .color(fill))
        }

        let defaultBorder: Rgba = (model.variant == .outline || model.variant == .secondary)
            ? (model.tint ?? palette.border)
            : palette.border
        let borderW = style.borderWidth > 0 ? style.borderWidth : (defaultBorder.a > 0 ? CGFloat(metrics.borderWidthPx) : 0)
        let borderColor = style.borderColor ?? NvColor(defaultBorder)
        if borderW > 0, let stroke = NvSceneRenderer.color(borderColor) {
            let inset = borderW * 0.5
            let sr = rect.width > borderW && rect.height > borderW ? rect.insetBy(dx: inset, dy: inset) : rect
            let strokePath = radius > 0
                ? Path(roundedRect: sr, cornerRadius: max(0, radius - inset))
                : Path(sr)
            ctx.stroke(strokePath, with: .color(stroke), lineWidth: borderW)
        }

        let fgColor: NvColor? = {
            if let explicit = style.textColor { return explicit }
            if (model.variant == .ghost || model.variant == .outline), let tint = model.tint {
                return NvColor(tint)
            }
            return NvColor(palette.foreground)
        }()
        guard let fg = fgColor else { return }

        if model.loading, let dotFill = NvSceneRenderer.color(fg) {
            let dotR = min(max(rect.height * 0.08, 2.0), 4.0)
            let spacing = dotR * 3.2
            for dx in [-spacing, 0, spacing] {
                let dotRect = CGRect(
                    x: rect.midX + dx - dotR,
                    y: rect.midY - dotR,
                    width: dotR * 2,
                    height: dotR * 2
                )
                ctx.fill(Path(ellipseIn: dotRect), with: .color(dotFill))
            }
        } else if !model.label.isEmpty {
            let spec = NvTypographySpec(
                fontFamily: style.fontFamily,
                fontSize: style.fontSize ?? CGFloat(metrics.fontSizePx),
                fontWeight: style.fontWeight ?? 600,
                italic: style.italic,
                maxLines: 1,
                align: .center,
                whiteSpace: .noWrap
            )
            let measured = NvTypographyEngine.shared.measure(text: model.label, spec: spec, maxWidth: rect.width)
            let dy = max(0, (rect.height - measured.height) * 0.5)
            let drawBox = CGRect(x: rect.minX, y: rect.minY + dy, width: rect.width, height: max(1, rect.height - dy))
            ctx.withCGContext { cg in
                NvTypographyEngine.shared.draw(text: model.label, spec: spec, color: fg, in: drawBox, into: cg)
            }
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
        guard let model = NvButtonModel.decode(
            table: table,
            row: rowIndex,
            resolveText: { tables.scene.text($0) }
        ) else { return nil }
        return NvOverlayAccessibilityInfo(
            role: .button,
            label: model.label,
            value: model.loading ? "busy" : nil
        )
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        guard let desc = descriptor.payload(as: NvButtonDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(NvSwiftUIButtonView(descriptor: desc, controller: controller).id(desc.id))
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.button` overlay descriptor collected by a
    /// registered ``NvButtonOverlayComponent`` in paint order with surface-space bounds.
    func buttons() -> [NvButtonDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvButtonDescriptor.self)
        }
    }
}

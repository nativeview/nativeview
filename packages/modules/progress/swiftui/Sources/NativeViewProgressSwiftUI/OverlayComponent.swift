#if os(macOS)
import AppKit
#elseif os(iOS) || os(visionOS)
import UIKit
#endif
import CNvAbi
import CoreGraphics
import Foundation
import NativeViewHost
import NativeViewProgressApple
import NativeViewSwiftUI
import SwiftUI

/// Explicit `Visual` overrides read from a node's own table so unstyled native progress views keep
/// platform chrome while explicit backgrounds, borders, and corner radii forward cleanly.
public struct NvProgressStyleOverrides: Equatable, Sendable {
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

    public static func decode(tables: NvRuntimeTables, nodeIndex: Int) -> NvProgressStyleOverrides {
        NvProgressStyleOverrides(
            background: tables.background(nodeIndex),
            borderColor: tables.borderColor(nodeIndex),
            borderWidth: tables.borderWidth(nodeIndex),
            borderRadius: tables.borderRadius(nodeIndex)
        )
    }
}

/// Mounted overlay descriptor for one standalone visible `nv.progress` node in surface coordinates.
public struct NvProgressDescriptor: Identifiable, Equatable, Sendable {
    public let id: NodeId
    public let frame: CGRect
    public let visibleClip: CGRect?
    public let model: NvProgressModel
    public let fixedNowEpochS: Int64?
    public let style: NvProgressStyleOverrides
    public let opacity: Double
    public let accessibilityLabel: String
    public let accessibilityHint: String?
    public let accessibilityValue: String?
    public let accessibilityHidden: Bool

    public init(
        id: NodeId,
        frame: CGRect,
        visibleClip: CGRect?,
        model: NvProgressModel,
        fixedNowEpochS: Int64? = nil,
        style: NvProgressStyleOverrides = NvProgressStyleOverrides(),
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
        self.fixedNowEpochS = fixedNowEpochS
        self.style = style
        self.opacity = opacity.isFinite ? min(1.0, max(0.0, opacity)) : 1.0
        self.accessibilityLabel = accessibilityLabel
        self.accessibilityHint = accessibilityHint
        self.accessibilityValue = accessibilityValue
        self.accessibilityHidden = accessibilityHidden
    }
}

// MARK: - SwiftUI Native Progress View

private extension View {
    @ViewBuilder
    func applyProgressA11yLabel(_ label: String) -> some View {
        if !label.isEmpty { self.accessibilityLabel(Text(label)) } else { self }
    }

    @ViewBuilder
    func applyProgressA11yValue(_ value: String?) -> some View {
        if let value, !value.isEmpty { self.accessibilityValue(Text(value)) } else { self }
    }

    @ViewBuilder
    func applyProgressA11yHint(_ hint: String?) -> some View {
        if let hint, !hint.isEmpty { self.accessibilityHint(Text(hint)) } else { self }
    }
}

internal struct NvSwiftUIProgressView: View {
    let descriptor: NvProgressDescriptor

    private var resolvedTint: Color? {
        descriptor.model.tint.flatMap { NvSceneRenderer.color(NvColor($0)) }
    }

    @ViewBuilder
    private var nativeIndicator: some View {
        let model = descriptor.model
        if model.indeterminate {
            if descriptor.frame.width > descriptor.frame.height * 1.5 || descriptor.frame.height < 16 {
                ProgressView()
                    .progressViewStyle(.linear)
            } else {
                ProgressView()
            }
        } else if let now = descriptor.fixedNowEpochS, model.hasTimerInterval {
            ProgressView(value: model.fraction(at: now) ?? 0.0, total: 1.0)
                .progressViewStyle(.linear)
        } else if let interval = model.timerInterval {
            ProgressView(timerInterval: interval, countsDown: model.countsDown) {
                EmptyView()
            } currentValueLabel: {
                EmptyView()
            }
            .labelsHidden()
            .progressViewStyle(.linear)
        } else if model.hasTimerInterval {
            TimelineView(.periodic(from: .now, by: 1.0)) { context in
                let now = Int64(context.date.timeIntervalSince1970)
                ProgressView(value: model.fraction(at: now) ?? 0.0, total: 1.0)
                    .progressViewStyle(.linear)
            }
        } else {
            ProgressView(value: model.fraction(at: 0) ?? 0.0, total: 1.0)
                .progressViewStyle(.linear)
        }
    }

    var body: some View {
        let frame = descriptor.frame
        let outer = descriptor.visibleClip.map { frame.intersection($0) } ?? frame
        let radius = NvOverlayGeometry.clampedCornerRadius(descriptor.style.borderRadius, in: frame.size)

        let indicator = nativeIndicator
            .tint(resolvedTint)
            .frame(width: frame.width, height: frame.height)
            .nvOverlayChrome(
                background: descriptor.style.background,
                borderColor: descriptor.style.borderColor,
                borderWidth: descriptor.style.borderWidth,
                cornerRadius: radius
            )
            .applyProgressA11yLabel(descriptor.accessibilityLabel)
            .applyProgressA11yValue(descriptor.accessibilityValue)
            .applyProgressA11yHint(descriptor.accessibilityHint)
            .accessibilityHidden(descriptor.accessibilityHidden)

        Color.clear
            .frame(width: outer.width, height: outer.height)
            .overlay(alignment: .topLeading) {
                indicator
                    .offset(x: frame.minX - outer.minX, y: frame.minY - outer.minY)
            }
            .clipped()
    }
}

// MARK: - NvSwiftUIOverlayComponent

/// Opt-in SwiftUI `NvSwiftUIOverlayComponent` realizing standalone `nv.progress`
/// (`NvProgressTables.Progress.key`) nodes with native `SwiftUI.ProgressView` across determinate,
/// timer-interval, and indeterminate modes, keeping passive canvas fallback and deferring whenever
/// visual children exist.
public final class NvProgressOverlayComponent: NvSwiftUIOverlayComponent, Sendable {
    public static let defaultFallbackColor = NvColor(Rgba(r: 0, g: 0, b: 0, a: 255))!

    /// Optional pinned wall-clock timestamp (Unix seconds) for deterministic timer-interval rendering.
    public let fixedNowEpochS: Int64?

    public init(fixedNowEpochS: Int64? = nil) {
        self.fixedNowEpochS = fixedNowEpochS
    }

    public var tableKey: Key64 { NvProgressTables.Progress.key }

    public var mountsNativeOverlays: Bool { true }

    public var paintsOwnChrome: Bool { true }

    public var hasLeafMeasurer: Bool { true }

    private static let probeLock = NSLock()
    private nonisolated(unsafe) static var cachedBarHeight: CGFloat?
    private nonisolated(unsafe) static var cachedSpinnerSize: CGSize?

    private static func resolveBarHeight() -> CGFloat {
        probeLock.lock()
        if let cached = cachedBarHeight { probeLock.unlock(); return cached }
        probeLock.unlock()
        #if os(macOS)
        let fallback: CGFloat = 16
        #else
        let fallback = CGFloat(NvProgressPolicy.progressDefaultHeightPx)
        #endif
        guard Thread.isMainThread else { return fallback }
        let measured: CGFloat = MainActor.assumeIsolated {
            #if os(macOS)
            let probe = NSProgressIndicator(frame: .zero)
            probe.style = .bar
            let h = probe.fittingSize.height
            return h > 0 ? h : fallback
            #elseif os(iOS) || os(visionOS)
            let probe = UIProgressView(progressViewStyle: .default)
            let h = probe.sizeThatFits(CGSize(width: CGFloat(NvProgressPolicy.progressDefaultWidthPx), height: 0)).height
            return h > 0 ? ceil(h) : fallback
            #else
            return fallback
            #endif
        }
        probeLock.lock(); cachedBarHeight = measured; probeLock.unlock()
        return measured
    }

    #if os(iOS) || os(visionOS)
    private static func resolveSpinnerSize() -> CGSize {
        probeLock.lock()
        if let cached = cachedSpinnerSize { probeLock.unlock(); return cached }
        probeLock.unlock()
        let fallback = CGSize(width: 20, height: 20)
        guard Thread.isMainThread else { return fallback }
        let measured: CGSize = MainActor.assumeIsolated {
            let probe = UIActivityIndicatorView(style: .medium)
            let sz = probe.sizeThatFits(.zero)
            return CGSize(width: sz.width > 0 ? ceil(sz.width) : 20, height: sz.height > 0 ? ceil(sz.height) : 20)
        }
        probeLock.lock(); cachedSpinnerSize = measured; probeLock.unlock()
        return measured
    }
    #endif

    public func measureLeaf(_ input: NvLeafMeasureInput, textMeasurer: NvLeafTextMeasurer) -> CGSize? {
        _ = textMeasurer
        if input.hasVisualChildren { return nil }
        #if os(iOS) || os(visionOS)
        if input.rowBits(NvProgressTables.Progress.indeterminate) != 0 {
            let sz = Self.resolveSpinnerSize()
            return input.measureFixedBox(width: sz.width, height: sz.height)
        }
        #endif
        return input.measureClampedBox(
            defaultWidth: CGFloat(NvProgressPolicy.progressDefaultWidthPx),
            defaultHeight: Self.resolveBarHeight(),
            minWidth: 0
        )
    }

    public func isTimeVarying(in tables: NvRuntimeTables, nodeIndex: Int) -> Bool {
        guard fixedNowEpochS == nil,
              !tables.hasVisualChildren(nodeIndex),
              let ov = tables.registeredOverlayComponent(at: nodeIndex),
              let model = NvProgressModel.decode(table: ov.table, row: ov.row)
        else { return false }
        return model.hasTimerInterval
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
        guard let model = NvProgressModel.decode(table: table, row: rowIndex) else { return nil }

        let a11y = tables.accessibility(nodeIndex)
        let label = a11y?.label?.isEmpty == false ? a11y!.label! : ""
        let hint = a11y?.hint?.isEmpty == true ? nil : a11y?.hint
        let explicitValue = a11y?.value?.isEmpty == false ? a11y?.value : nil
        let payload = NvProgressDescriptor(
            id: nodeId,
            frame: borderBox,
            visibleClip: visibleClip,
            model: model,
            fixedNowEpochS: fixedNowEpochS,
            style: NvProgressStyleOverrides.decode(tables: tables, nodeIndex: nodeIndex),
            opacity: opacity,
            accessibilityLabel: label,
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
        guard let model = NvProgressModel.decode(table: paintContext.table, row: paintContext.rowIndex) else {
            return
        }
        let nowEpochS = fixedNowEpochS ?? Int64(Date().timeIntervalSince1970)
        let fgFallback = paintContext.tables.textStyle(paintContext.nodeIndex).color ?? Self.defaultFallbackColor
        let rect = paintContext.rect
        let style = NvProgressStyleOverrides.decode(tables: paintContext.tables, nodeIndex: paintContext.nodeIndex)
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
            Self.draw(model, at: nowEpochS, in: rect, fallbackColor: fgFallback, into: &clipped)
        } else {
            Self.draw(model, at: nowEpochS, in: rect, fallbackColor: fgFallback, into: &context)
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
        guard let model = NvProgressModel.decode(table: table, row: rowIndex) else { return nil }
        let nowEpochS = fixedNowEpochS ?? Int64(Date().timeIntervalSince1970)
        let explicitValue = tables.accessibility(nodeIndex)?.value
        let hasExplicitValue = explicitValue?.isEmpty == false
        let value = hasExplicitValue ? explicitValue : model.fraction(at: nowEpochS).map { "\(Int(($0 * 100.0).rounded()))%" }
        return NvOverlayAccessibilityInfo(role: .text, label: "Progress", value: value)
    }

    @MainActor
    public func makeView(descriptor: NvAnyOverlayDescriptor, controller: NvSurfaceController) -> AnyView {
        _ = controller
        guard let desc = descriptor.payload(as: NvProgressDescriptor.self) else {
            return AnyView(EmptyView())
        }
        return AnyView(NvSwiftUIProgressView(descriptor: desc).id(desc.id))
    }

    /// Paints a decoded `NvProgressModel` evaluated at `nowEpochS` directly into `rect`.
    public static func draw(
        _ model: NvProgressModel,
        at nowEpochS: Int64,
        in rect: CGRect,
        fallbackColor: NvColor = defaultFallbackColor,
        into context: inout GraphicsContext
    ) {
        let w = rect.width
        let h = rect.height
        guard w.isFinite, h.isFinite, w > 0, h > 0 else { return }

        let fg = NvColor(model.tint) ?? fallbackColor
        let fgColor = NvSceneRenderer.color(fg) ?? .clear
        let bgColor = Color(.sRGB, red: fg.red, green: fg.green, blue: fg.blue, opacity: max(fg.alpha * 0.2, 24.0 / 255.0))

        let barH: CGFloat = h <= 12.0 ? h : 8.0
        let top = rect.minY + (h - barH) * 0.5
        let rad = min(barH * 0.5, w * 0.5)
        let trackRect = CGRect(x: rect.minX, y: top, width: w, height: barH)
        let trackPath = Path(roundedRect: trackRect, cornerRadius: rad)
        context.fill(trackPath, with: .color(bgColor))

        let segment: (CGFloat, CGFloat)?
        if let frac = model.fraction(at: nowEpochS) {
            segment = frac > 0 ? (rect.minX, w * CGFloat(frac)) : nil
        } else {
            segment = (rect.minX + w * 0.325, w * 0.35)
        }

        if let (segX, segW) = segment, segW > 0 {
            var barCtx = context
            barCtx.clip(to: trackPath)
            let segRect = CGRect(x: segX, y: top, width: segW, height: barH)
            barCtx.fill(Path(roundedRect: segRect, cornerRadius: rad), with: .color(fgColor))
        }
    }
}

public extension NvSceneStore {
    /// Returns every live visible standalone `nv.progress` overlay descriptor collected by a
    /// registered ``NvProgressOverlayComponent`` in paint order with surface-space bounds.
    func progressIndicators() -> [NvProgressDescriptor] {
        sceneOverlays(includeOverlays: true, includeSelectableText: false).overlays.compactMap {
            $0.payload(as: NvProgressDescriptor.self)
        }
    }
}

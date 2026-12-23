import CoreGraphics
import Foundation
import NativeViewChartsApple
import SwiftUI

/// Standalone SwiftUI chart view backed by `NvChartCanvasRenderer` (shared with
/// `NvChartPaintComponent`). Requires zero `NvSurfaceController` or `NvSceneView`.
public struct NvChart: View {
    public nonisolated let model: NvChartModel?
    public nonisolated let cornerRadius: CGFloat
    public nonisolated let onSelect: (@Sendable (NvChartSelection) -> Void)?

    /// Creates a chart view from an already-constructed `NvChartModel`.
    public nonisolated init(
        model: NvChartModel,
        cornerRadius: CGFloat = 0,
        onSelect: (@Sendable (NvChartSelection) -> Void)? = nil
    ) {
        self.model = model
        self.cornerRadius = cornerRadius
        self.onSelect = onSelect
    }

    /// Creates a chart view from a decoded `NvChartSpecModel` and `NvChartPalette`.
    public nonisolated init(
        spec: NvChartSpecModel,
        palette: NvChartPalette = .defaultDark,
        title: String = "",
        ariaLabel: String = "",
        selected: NvChartSelection? = nil,
        cornerRadius: CGFloat = 0,
        onSelect: (@Sendable (NvChartSelection) -> Void)? = nil
    ) {
        self.model = NvChartModel(
            spec: spec,
            palette: palette,
            title: title,
            ariaLabel: ariaLabel,
            selected: selected
        )
        self.cornerRadius = cornerRadius
        self.onSelect = onSelect
    }

    /// Creates a chart view from flat binary `ChartSpec` bytes (and optional `ChartPalette` bytes
    /// or decoded `NvChartPalette`). Malformed spec bytes render empty without crashing.
    public nonisolated init(
        specBytes: [UInt8],
        palette: NvChartPalette = .defaultDark,
        title: String = "",
        ariaLabel: String = "",
        selected: NvChartSelection? = nil,
        cornerRadius: CGFloat = 0,
        onSelect: (@Sendable (NvChartSelection) -> Void)? = nil
    ) {
        if let spec = NvChartSpecModel.decode(bytes: specBytes) {
            self.model = NvChartModel(
                spec: spec,
                palette: palette,
                title: title,
                ariaLabel: ariaLabel,
                selected: selected
            )
        } else {
            self.model = nil
        }
        self.cornerRadius = cornerRadius
        self.onSelect = onSelect
    }

    /// Creates a chart view from flat binary `ChartSpec` and optional `ChartPalette` bytes.
    public nonisolated init(
        specBytes: [UInt8],
        paletteBytes: [UInt8]?,
        title: String = "",
        ariaLabel: String = "",
        selected: NvChartSelection? = nil,
        cornerRadius: CGFloat = 0,
        onSelect: (@Sendable (NvChartSelection) -> Void)? = nil
    ) {
        let palette = paletteBytes.flatMap { NvChartPalette.decode(bytes: $0) } ?? .defaultDark
        self.init(
            specBytes: specBytes,
            palette: palette,
            title: title,
            ariaLabel: ariaLabel,
            selected: selected,
            cornerRadius: cornerRadius,
            onSelect: onSelect
        )
    }

    public var body: some View {
        GeometryReader { proxy in
            let size = proxy.size
            Canvas { context, canvasSize in
                guard let model else { return }
                NvChartCanvasRenderer.draw(
                    model,
                    in: CGRect(origin: .zero, size: canvasSize),
                    cornerRadius: cornerRadius,
                    into: &context
                )
            }
            .contentShape(Rectangle())
            .gesture(
                SpatialTapGesture().onEnded { value in
                    _ = handleTap(at: value.location, in: size)
                },
                including: isInteractive ? .gesture : .none
            )
        }
        .accessibilityElement(children: .ignore)
        .accessibilityLabel(resolvedAccessibilityLabel)
    }

    private var isInteractive: Bool {
        guard onSelect != nil, let kind = model?.spec.kind else { return false }
        return kind == .treemap || kind == .heatmap
    }

    /// Resolves a tap at `point` inside `size` and invokes `onSelect` when a selectable tile/cell is hit.
    @discardableResult
    public nonisolated func handleTap(at point: CGPoint, in size: CGSize) -> NvChartSelection? {
        guard let onSelect,
              let spec = model?.spec,
              spec.kind == .treemap || spec.kind == .heatmap,
              size.width > 0, size.height > 0
        else { return nil }
        guard let hit = NvChartLayout.hitTestChart(
            spec: spec,
            width: Double(size.width),
            height: Double(size.height),
            x: Double(point.x),
            y: Double(point.y)
        ) else { return nil }
        onSelect(hit)
        return hit
    }

    public nonisolated var resolvedAccessibilityLabel: String {
        guard let model else { return "chart" }
        if !model.ariaLabel.isEmpty { return model.ariaLabel }
        if !model.title.isEmpty { return model.title }
        return "\(model.spec.kind) chart"
    }
}

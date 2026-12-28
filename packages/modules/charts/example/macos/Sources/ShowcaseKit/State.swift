import CoreGraphics
import Foundation
import NativeViewChartsApple
import NativeViewHost
import SwiftUI

/// Canonical ordered list of all 10 `NvChartKind` visualizations matching `charts/example/src/state.rs`.
public let orderedChartKinds: [NvChartKind] = [
    .line,
    .area,
    .bar,
    .stackedBar,
    .sparkline,
    .treemap,
    .heatmap,
    .pie,
    .donut,
    .composed,
]

public extension NvChartKind {
    var showcaseLabel: String {
        switch self {
        case .line: "Line"
        case .area: "Area"
        case .bar: "Bar"
        case .stackedBar: "StackedBar"
        case .sparkline: "Sparkline"
        case .treemap: "Treemap"
        case .heatmap: "Heatmap"
        case .pie: "Pie"
        case .donut: "Donut"
        case .composed: "Composed"
        }
    }

    var showcaseTitle: String {
        switch self {
        case .line: "Request Throughput (Linear / Log10)"
        case .area: "Cumulative Traffic Volume"
        case .bar: "Regional Throughput Comparison"
        case .stackedBar: "Service Latency Breakdown"
        case .sparkline: "Frame Pacing Trend"
        case .treemap: "Workspace Module Footprint"
        case .heatmap: "Host Latency Matrix"
        case .pie: "Traffic Distribution"
        case .donut: "Plan Revenue Split"
        case .composed: "Orders & Conversion Rate"
        }
    }

    var showcaseSubtitle: String {
        switch self {
        case .line:
            "Solid and dashed multi-series polyline spanning two orders of magnitude with SLA threshold."
        case .area:
            "Translucent filled multi-series area chart with gridlines, axes, legend, and target threshold."
        case .bar:
            "Grouped two-series regional bar comparison with reference cap line and axis labels."
        case .stackedBar:
            "Three-series stacked latency breakdown across batches with budget marker."
        case .sparkline:
            "Compact inline trendline series without axes or legend chrome."
        case .treemap:
            "Two-level squarified treemap with grouped tiles, KB details, and diagonal hatching."
        case .heatmap:
            "2D latency intensity matrix with host columns, kind rows, and annotated cells."
        case .pie:
            "Polar pie chart with proportional slices and semantic palette slots."
        case .donut:
            "Polar donut chart with inner cutout, slice padding, and center metric slot."
        case .composed:
            "Mixed bar and line series sharing categories with dual left/right Y-axes."
        }
    }

    var supportsYScale: Bool {
        switch self {
        case .line, .area, .bar, .stackedBar, .composed: true
        case .sparkline, .treemap, .heatmap, .pie, .donut: false
        }
    }

    var nextShowcaseKind: NvChartKind {
        let idx = orderedChartKinds.firstIndex(of: self) ?? 0
        return orderedChartKinds[(idx + 1) % orderedChartKinds.count]
    }
}

public extension NvAxisScale {
    var showcaseLabel: String {
        switch self {
        case .linear: "Linear"
        case .log10: "Log10"
        }
    }

    var toggled: NvAxisScale {
        self == .linear ? .log10 : .linear
    }
}

/// Palette presets selectable in the showcase toolbar (`Dark`, `Light`, `Ocean`).
public enum ChartPalettePreset: String, CaseIterable, Identifiable, Sendable {
    case dark
    case light
    case ocean

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .dark: "Dark"
        case .light: "Light"
        case .ocean: "Ocean"
        }
    }

    public var swatchColor: Color {
        switch self {
        case .dark: Color(.sRGB, red: 24 / 255, green: 24 / 255, blue: 27 / 255, opacity: 1)
        case .light: Color(.sRGB, red: 244 / 255, green: 244 / 255, blue: 245 / 255, opacity: 1)
        case .ocean: Color(.sRGB, red: 15 / 255, green: 41 / 255, blue: 66 / 255, opacity: 1)
        }
    }

    /// Deep-navy high-contrast custom palette matching `charts/example/src/state.rs`.
    public static let oceanPalette = NvChartPalette(
        bg: Rgba(r: 0x08, g: 0x18, b: 0x2A, a: 0xFF),
        surface: Rgba(r: 0x0F, g: 0x29, b: 0x42, a: 0xFF),
        grid: Rgba(r: 0x7D, g: 0xD3, b: 0xFC, a: 0x33),
        axis: Rgba(r: 0x38, g: 0xBD, b: 0xF8, a: 0xFF),
        text: Rgba(r: 0xE0, g: 0xF2, b: 0xFE, a: 0xFF),
        textMuted: Rgba(r: 0x7D, g: 0xD3, b: 0xFC, a: 0xFF),
        focus: Rgba(r: 0xFB, g: 0xBF, b: 0x24, a: 0xFF),
        threshold: Rgba(r: 0xF4, g: 0x3F, b: 0x5E, a: 0xFF),
        series: [
            Rgba(r: 0x22, g: 0xD3, b: 0xEE, a: 0xFF),
            Rgba(r: 0xFB, g: 0x92, b: 0x3C, a: 0xFF),
            Rgba(r: 0xA3, g: 0xE6, b: 0x35, a: 0xFF),
            Rgba(r: 0xE8, g: 0x79, b: 0xF9, a: 0xFF),
            Rgba(r: 0xF4, g: 0x3F, b: 0x5E, a: 0xFF),
            Rgba(r: 0x94, g: 0xA3, b: 0xB8, a: 0xFF),
        ]
    )

    public var palette: NvChartPalette {
        switch self {
        case .dark: .defaultDark
        case .light: .defaultLight
        case .ocean: Self.oceanPalette
        }
    }
}

/// Active rendering surface selectable in the showcase UI.
public enum ChartRenderMode: String, CaseIterable, Identifiable, Sendable {
    case sceneCanvas
    case swiftCharts

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .sceneCanvas: "Scene Canvas"
        case .swiftCharts: "Swift Charts"
        }
    }
}

/// Telemetry extracted from an encoded `nv.res.chart_spec` resource.
public struct ChartSpecMetrics: Equatable, Sendable {
    public let opCount: UInt32
    public let pointCount: Int
    public let byteCount: Int

    public init(opCount: UInt32, pointCount: Int, byteCount: Int) {
        self.opCount = opCount
        self.pointCount = pointCount
        self.byteCount = byteCount
    }
}

/// Immutable spec-shaping parameters (separate from `palette` so palette switches preserve spec cache).
public struct ChartSpecParams: Equatable, Sendable {
    public var kind: NvChartKind
    public var yScale: NvAxisScale
    public var revision: UInt32

    public init(
        kind: NvChartKind = .line,
        yScale: NvAxisScale = .linear,
        revision: UInt32 = 0
    ) {
        self.kind = kind
        self.yScale = yScale
        self.revision = revision
    }
}

/// Complete showcase configuration for the macOS SwiftUI charts app.
public struct ChartsShowcaseConfig: Equatable, Sendable {
    public static let defaultStageSize = CGSize(width: 718, height: 280)

    public var kind: NvChartKind
    public var yScale: NvAxisScale
    public var palette: ChartPalettePreset
    public var revision: UInt32
    public var selected: NvChartSelection?
    public var renderMode: ChartRenderMode

    public init(
        kind: NvChartKind = .line,
        yScale: NvAxisScale = .linear,
        palette: ChartPalettePreset = .dark,
        revision: UInt32 = 0,
        selected: NvChartSelection? = nil,
        renderMode: ChartRenderMode = .sceneCanvas
    ) {
        self.kind = kind
        self.yScale = yScale
        self.palette = palette
        self.revision = revision
        self.selected = selected
        self.renderMode = renderMode
    }

    public var specParams: ChartSpecParams {
        ChartSpecParams(kind: kind, yScale: yScale, revision: revision)
    }

    public mutating func selectKind(_ next: NvChartKind) {
        guard kind != next else { return }
        kind = next
        selected = nil
    }

    public mutating func cycleKind() {
        kind = kind.nextShowcaseKind
        selected = nil
    }

    public mutating func toggleScale() {
        yScale = yScale.toggled
    }

    public mutating func stepData() {
        revision &+= 1
    }

    public mutating func resetData() {
        revision = 0
        selected = nil
    }
}

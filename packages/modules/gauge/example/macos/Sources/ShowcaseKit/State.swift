import CoreGraphics
import Foundation
import NativeViewGaugeApple
import NativeViewHost
import SwiftUI

/// Distinct warm gold inherited text color applied on the stage root so `GaugeTintPreset.inherited`
/// (`tint == nil`) visibly inherits ancestor `Typography.color`.
public let gaugeInheritedTextColor = Rgba(r: 250, g: 204, b: 21, a: 255)

/// Canonical ordered list of all 4 `NvGaugeTables.Values.GaugeStyle` variants.
public let orderedGaugeStyles: [NvGaugeTables.Values.GaugeStyle] = [
    .circular,
    .circularCapacity,
    .linear,
    .linearCapacity,
]

public extension NvGaugeTables.Values.GaugeStyle {
    var showcaseLabel: String {
        switch self {
        case .circular: "Circular"
        case .circularCapacity: "CircularCapacity"
        case .linear: "Linear"
        case .linearCapacity: "LinearCapacity"
        }
    }

    var showcaseSubtitle: String {
        switch self {
        case .circular:
            "Open circular progress ring with centered value text inheriting ancestor typography color."
        case .circularCapacity:
            "Closed circular capacity ring emphasizing filled proportion of total capacity."
        case .linear:
            "Horizontal rounded linear bar displaying current normalized position within bounds."
        case .linearCapacity:
            "Horizontal linear capacity meter emphasizing filled capacity across the full domain."
        }
    }

    var isCircular: Bool {
        self == .circular || self == .circularCapacity
    }

    var nextShowcaseStyle: Self {
        let idx = orderedGaugeStyles.firstIndex(of: self) ?? 0
        return orderedGaugeStyles[(idx + 1) % orderedGaugeStyles.count]
    }
}

/// Discrete fill percentage steps (`0%`–`100%`) matching `gauge/example/src/state.rs`.
public enum GaugeStep: Int, CaseIterable, Identifiable, Sendable {
    case p0 = 0
    case p25 = 25
    case p50 = 50
    case p75 = 75
    case p100 = 100

    public var id: Int { rawValue }

    public var fraction: Float { Float(rawValue) / 100.0 }

    public var label: String { "\(rawValue)%" }

    public var next: Self {
        switch self {
        case .p0: .p25
        case .p25: .p50
        case .p50: .p75
        case .p75: .p100
        case .p100: .p0
        }
    }
}

/// Numeric domain presets exercising standard `0..100` and signed thermal `-20..120` °C bounds.
public enum GaugeRangePreset: String, CaseIterable, Identifiable, Sendable {
    case percent
    case thermal

    public var id: String { rawValue }

    public var bounds: (min: Float, max: Float) {
        switch self {
        case .percent: (0.0, 100.0)
        case .thermal: (-20.0, 120.0)
        }
    }

    public var label: String {
        switch self {
        case .percent: "0..100 (%)"
        case .thermal: "-20..120 (°C)"
        }
    }

    public var metricLabel: String {
        switch self {
        case .percent: "System Load"
        case .thermal: "Core Temperature"
        }
    }

    public func value(for step: GaugeStep) -> Float {
        let b = bounds
        return b.min + (b.max - b.min) * step.fraction
    }

    public func formatValue(for step: GaugeStep) -> String {
        let rounded = Int(value(for: step).rounded())
        switch self {
        case .percent: return "\(rounded)%"
        case .thermal: return "\(rounded)°C"
        }
    }

    public var toggled: Self {
        self == .percent ? .thermal : .percent
    }
}

/// Tint presets selectable in the showcase toolbar (`Inherited` omits `tint` so ancestor color applies).
public enum GaugeTintPreset: String, CaseIterable, Identifiable, Sendable {
    case ocean
    case emerald
    case amber
    case inherited

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .ocean: "Ocean"
        case .emerald: "Emerald"
        case .amber: "Amber"
        case .inherited: "Inherited"
        }
    }

    public var rgba: Rgba? {
        switch self {
        case .ocean: Rgba(r: 56, g: 189, b: 248, a: 255)
        case .emerald: Rgba(r: 16, g: 185, b: 129, a: 255)
        case .amber: Rgba(r: 249, g: 115, b: 22, a: 255)
        case .inherited: nil
        }
    }

    public var swatchColor: Color {
        let c = rgba ?? gaugeInheritedTextColor
        return Color(
            .sRGB,
            red: Double(c.r) / 255.0,
            green: Double(c.g) / 255.0,
            blue: Double(c.b) / 255.0,
            opacity: 1.0
        )
    }
}

/// Active rendering surface selectable in the showcase UI.
public enum GaugeRenderMode: String, CaseIterable, Identifiable, Sendable {
    case sceneCanvas
    case swiftUIGauge

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .sceneCanvas: "Scene Canvas"
        case .swiftUIGauge: "SwiftUI Gauge"
        }
    }
}

/// Immutable configuration driving the macOS SwiftUI gauge showcase.
public struct GaugeShowcaseConfig: Equatable, Sendable {
    public static let defaultStageSize = CGSize(width: 640, height: 220)

    public var style: NvGaugeTables.Values.GaugeStyle
    public var step: GaugeStep
    public var range: GaugeRangePreset
    public var tint: GaugeTintPreset
    public var renderMode: GaugeRenderMode

    public init(
        style: NvGaugeTables.Values.GaugeStyle = .circular,
        step: GaugeStep = .p50,
        range: GaugeRangePreset = .percent,
        tint: GaugeTintPreset = .ocean,
        renderMode: GaugeRenderMode = .sceneCanvas
    ) {
        self.style = style
        self.step = step
        self.range = range
        self.tint = tint
        self.renderMode = renderMode
    }

    public var model: NvGaugeModel {
        let b = range.bounds
        return NvGaugeModel(
            value: range.value(for: step),
            min: b.min,
            max: b.max,
            style: style,
            label: range.metricLabel,
            valueText: range.formatValue(for: step),
            tint: tint.rgba
        )
    }

    public var normalizedFraction: Double {
        model.normalizedFraction
    }

    public mutating func cycleStyle() {
        style = style.nextShowcaseStyle
    }

    public mutating func stepForward() {
        step = step.next
    }

    public mutating func toggleRange() {
        range = range.toggled
    }
}

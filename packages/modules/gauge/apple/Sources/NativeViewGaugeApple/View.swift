#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Presentation density for linear-capacity gauges (full `.linearCapacity` vs compact `.accessoryLinearCapacity`).
public enum NvGaugeDensity: Sendable {
    case accessory
    case standard
}

/// Standalone SwiftUI gauge component (zero `NvSurfaceController` or `AnyView` required).
public struct NvGauge: View {
    public nonisolated let model: NvGaugeModel
    public nonisolated let density: NvGaugeDensity
    public nonisolated let tintOverride: Color?

    /// Creates a standalone gauge directly from typed value, range, style, labels, and optional tint.
    public nonisolated init(
        value: Float,
        min: Float = 0,
        max: Float = 1,
        style: NvGaugeTables.Values.GaugeStyle = .circular,
        label: String = "",
        valueText: String = "",
        tint: Color? = nil,
        density: NvGaugeDensity = .accessory
    ) {
        self.model = NvGaugeModel(
            value: value,
            min: min,
            max: max,
            style: style,
            label: label,
            valueText: valueText,
            tint: nil
        )
        self.density = density
        self.tintOverride = tint
    }

    /// Creates a gauge from a decoded `NvGaugeModel`.
    public nonisolated init(
        model: NvGaugeModel,
        density: NvGaugeDensity = .accessory,
        tintOverride: Color? = nil
    ) {
        self.model = model
        self.density = density
        self.tintOverride = tintOverride
    }

    /// Creates a gauge from a generated `NvGaugeTables.Gauge.Row`.
    public nonisolated init(
        row: NvGaugeTables.Gauge.Row,
        label: String = "",
        valueText: String = "",
        density: NvGaugeDensity = .accessory,
        tintOverride: Color? = nil
    ) {
        self.model = NvGaugeModel(row: row, label: label, valueText: valueText)
        self.density = density
        self.tintOverride = tintOverride
    }

    public var body: some View {
        styledGauge
    }

    private var resolvedTint: Color? {
        if let tintOverride { return tintOverride }
        guard let t = model.tint else { return nil }
        return Color(
            .sRGB,
            red: Double(t.r) / 255.0,
            green: Double(t.g) / 255.0,
            blue: Double(t.b) / 255.0,
            opacity: Double(t.a) / 255.0
        )
    }

    #if !os(tvOS)
    @ViewBuilder
    private var styledGauge: some View {
        let base = Gauge(value: model.normalizedFraction, in: 0.0...1.0) {
            if !model.label.isEmpty {
                Text(model.label)
            }
        } currentValueLabel: {
            if !model.valueText.isEmpty {
                Text(model.valueText)
            }
        }
        applyStyle(to: base)
            .tint(resolvedTint)
    }

    @ViewBuilder
    private func applyStyle<V: View>(to gauge: V) -> some View {
        switch model.style {
        case .circular:
            gauge.gaugeStyle(.accessoryCircular)
        case .circularCapacity:
            gauge.gaugeStyle(.accessoryCircularCapacity)
        case .linear:
            gauge.gaugeStyle(.accessoryLinear)
        case .linearCapacity:
            switch density {
            case .accessory:
                gauge.gaugeStyle(.accessoryLinearCapacity)
            case .standard:
                gauge.gaugeStyle(.linearCapacity)
            }
        }
    }
    #else
    @ViewBuilder
    private var styledGauge: some View {
        ProgressView(value: model.normalizedFraction, total: 1.0) {
            if !model.label.isEmpty {
                Text(model.label)
            }
        } currentValueLabel: {
            if !model.valueText.isEmpty {
                Text(model.valueText)
            }
        }
        .tint(resolvedTint)
    }
    #endif
}

/// Alias for `NvGauge` retained for WidgetKit / showcase call sites.
public typealias NvGaugeView = NvGauge
#endif

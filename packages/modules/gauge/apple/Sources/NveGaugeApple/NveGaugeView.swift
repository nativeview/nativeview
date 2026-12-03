#if canImport(SwiftUI)
import NveHost
import SwiftUI

/// Presentation density for linear-capacity gauges (full `.linearCapacity` vs compact `.accessoryLinearCapacity`).
public enum NveGaugeDensity: Sendable {
    case accessory
    case standard
}

/// Concrete SwiftUI renderer for a decoded `NveGaugeModel` (zero `AnyView`).
public struct NveGaugeView: View {
    public nonisolated let model: NveGaugeModel
    public nonisolated let density: NveGaugeDensity
    public nonisolated let tintOverride: Color?

    public nonisolated init(
        model: NveGaugeModel,
        density: NveGaugeDensity = .accessory,
        tintOverride: Color? = nil
    ) {
        self.model = model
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
#endif

#if canImport(SwiftUI)
import NveHost
import SwiftUI

/// Concrete SwiftUI renderer for a decoded `NveProgressModel` (zero `AnyView`).
///
/// Lowers cleanly to:
/// - `ProgressView()` when `indeterminate`
/// - `ProgressView(timerInterval:countsDown:)` when a valid `[start, end]` timer interval is active
/// - `ProgressView(value:total:)` with clamped finite bounds otherwise
public struct NveProgressView: View {
    public nonisolated let model: NveProgressModel
    public nonisolated let tintOverride: Color?

    public nonisolated init(model: NveProgressModel, tintOverride: Color? = nil) {
        self.model = model
        self.tintOverride = tintOverride
    }

    public var body: some View {
        progressBody
            .progressViewStyle(.linear)
            .tint(resolvedTint)
    }

    @ViewBuilder
    private var progressBody: some View {
        if model.indeterminate {
            ProgressView()
        } else if let interval = model.timerInterval {
            ProgressView(timerInterval: interval, countsDown: model.countsDown) {
                EmptyView()
            } currentValueLabel: {
                EmptyView()
            }
        } else if model.hasTimerInterval {
            let nowEpochS = Int64(Date().timeIntervalSince1970)
            ProgressView(value: model.fraction(at: nowEpochS) ?? 0.0, total: 1.0)
        } else {
            let pair = model.safeDeterminateValues
            ProgressView(value: pair.value, total: pair.total)
        }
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
}
#endif

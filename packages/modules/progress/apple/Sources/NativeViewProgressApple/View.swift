#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete SwiftUI renderer for a decoded `NvProgressModel` (zero `AnyView`).
///
/// Lowers cleanly to:
/// - `ProgressView()` when `indeterminate`
/// - `ProgressView(value:total:)` evaluated at `snapshotEpochS` when `snapshotEpochS` is supplied
///   (used by interactive WidgetKit entries to avoid iOS `WidgetRenderer_Default` timer-bar freezes)
/// - `ProgressView(timerInterval:countsDown:)` when a valid `[start, end]` timer interval is active
/// - `ProgressView(value:total:)` with clamped finite bounds otherwise
public struct NvProgressView: View {
    public nonisolated let model: NvProgressModel
    public nonisolated let tintOverride: Color?
    public nonisolated let snapshotEpochS: Int64?

    public nonisolated init(
        model: NvProgressModel,
        tintOverride: Color? = nil,
        snapshotEpochS: Int64? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.snapshotEpochS = snapshotEpochS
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
        } else if let snapshotEpochS, model.hasTimerInterval {
            ProgressView(value: model.fraction(at: snapshotEpochS) ?? 0.0, total: 1.0)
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

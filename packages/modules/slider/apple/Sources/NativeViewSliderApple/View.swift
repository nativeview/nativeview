#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

internal final class NvSliderDisplayInteraction: @unchecked Sendable {
    var lastInteractedValue: Float?
}

/// Concrete standalone SwiftUI slider view for app hosts and previews.
public struct NvSliderDisplayView: View {
    public nonisolated let model: NvSliderModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Float) -> Void)?
    public nonisolated let onCommit: (@Sendable (Float) -> Void)?
    @State private var interaction = NvSliderDisplayInteraction()

    public nonisolated init(
        model: NvSliderModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Float) -> Void)? = nil,
        onCommit: (@Sendable (Float) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
        self.onCommit = onCommit
    }

    @MainActor
    internal func makeValueBinding() -> Binding<Double> {
        Binding<Double>(
            get: { Double(model.quantizedValue) },
            set: { newVal in
                let q = model.quantize(Float(newVal))
                interaction.lastInteractedValue = q
                onChange?(q)
            }
        )
    }

    @MainActor
    internal func handleEditingChanged(_ editing: Bool) {
        if !editing {
            let commitVal = interaction.lastInteractedValue ?? model.quantizedValue
            interaction.lastInteractedValue = nil
            onCommit?(commitVal)
        }
    }

    @MainActor
    internal func clearStaleInteraction() {
        interaction.lastInteractedValue = nil
    }

    public var body: some View {
        let (lo, hi) = model.normalizedBounds
        let safeHi = hi > lo ? Double(hi) : Double(lo) + 1.0
        let range = Double(lo)...safeHi
        let tint: Color? = tintOverride ?? model.tint.map {
            Color(.sRGB, red: Double($0.r) / 255.0, green: Double($0.g) / 255.0, blue: Double($0.b) / 255.0, opacity: Double($0.a) / 255.0)
        }
        #if !os(tvOS)
        let slider = Slider(value: makeValueBinding(), in: range, onEditingChanged: handleEditingChanged)
            .labelsHidden()
            .disabled(model.disabled || hi <= lo)
            .tint(tint)
            .onChange(of: model.quantizedValue) { _ in clearStaleInteraction() }
        if model.vertical {
            slider
                .environment(\.layoutDirection, .leftToRight)
                .rotationEffect(.degrees(-90))
        } else {
            slider
        }
        #else
        ProgressView(value: Double(model.fraction), total: 1.0)
            .tint(tint)
        #endif
    }
}
#endif

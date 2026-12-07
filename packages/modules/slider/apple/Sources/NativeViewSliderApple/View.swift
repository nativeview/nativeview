#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI slider view for app hosts and previews.
public struct NvSliderDisplayView: View {
    public nonisolated let model: NvSliderModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Float) -> Void)?
    public nonisolated let onCommit: (@Sendable (Float) -> Void)?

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

    public var body: some View {
        let (lo, hi) = model.normalizedBounds
        let safeHi = hi > lo ? Double(hi) : Double(lo) + 1.0
        let range = Double(lo)...safeHi
        let binding = Binding<Double>(
            get: { Double(model.quantizedValue) },
            set: { newVal in
                let q = model.quantize(Float(newVal))
                onChange?(q)
            }
        )
        let tint: Color? = tintOverride ?? model.tint.map {
            Color(.sRGB, red: Double($0.r) / 255.0, green: Double($0.g) / 255.0, blue: Double($0.b) / 255.0, opacity: Double($0.a) / 255.0)
        }
        #if !os(tvOS)
        Group {
            if model.step.isFinite && model.step > 0 && Double(model.step) <= (safeHi - Double(lo)) {
                Slider(value: binding, in: range, step: Double(model.step), onEditingChanged: { editing in
                    if !editing { onCommit?(model.quantizedValue) }
                })
            } else {
                Slider(value: binding, in: range, onEditingChanged: { editing in
                    if !editing { onCommit?(model.quantizedValue) }
                })
            }
        }
        .labelsHidden()
        .disabled(model.disabled || hi <= lo)
        .tint(tint)
        #else
        ProgressView(value: Double(model.fraction), total: 1.0)
            .tint(tint)
        #endif
    }
}
#endif

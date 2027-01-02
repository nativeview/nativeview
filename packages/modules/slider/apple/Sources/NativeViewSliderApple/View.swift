#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI
#if canImport(UIKit) && (os(iOS) || os(visionOS))
import UIKit
#endif

@MainActor
internal final class NvSliderDisplayInteraction {
    var lastInteractedValue: Float?
    nonisolated init() {}
}

/// Concrete standalone SwiftUI slider view for app hosts and previews.
public struct NvSliderDisplayView: View {
    public nonisolated let model: NvSliderModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onChange: (@Sendable (Float) -> Void)?
    public nonisolated let onCommit: (@Sendable (Float) -> Void)?
    public nonisolated let onStretch: (@Sendable (Float) -> Void)?
    @State private var interaction = NvSliderDisplayInteraction()

    public nonisolated init(
        model: NvSliderModel,
        tintOverride: Color? = nil,
        onChange: (@Sendable (Float) -> Void)? = nil,
        onCommit: (@Sendable (Float) -> Void)? = nil,
        onStretch: (@Sendable (Float) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onChange = onChange
        self.onCommit = onCommit
        self.onStretch = onStretch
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

    @ViewBuilder
    private func swiftUISlider(range: ClosedRange<Double>, lo: Double, hi: Double) -> some View {
        #if !os(tvOS) && compiler(>=6.2)
        if #available(iOS 26.0, macOS 26.0, watchOS 26.0, visionOS 26.0, *) {
            let neutral: Double? = model.neutralValue.flatMap { $0.isFinite ? Double(min(max($0, Float(lo)), Float(hi))) : nil }
            if model.tickCount >= 2 {
                let count = min(Int(model.tickCount), NvSliderPolicy.sliderMaxRenderedTicks)
                let tickValues = (0..<count).map { idx in lo + (hi - lo) * (Double(idx) / Double(count - 1)) }
                Slider(
                    value: makeValueBinding(),
                    in: range,
                    neutralValue: neutral,
                    label: { EmptyView() },
                    ticks: {
                        SliderTickContentForEach(tickValues, id: \.self) { v in
                            SliderTick(v)
                        }
                    },
                    onEditingChanged: handleEditingChanged
                )
                .labelsHidden()
                .sliderThumbVisibility(model.isFluid ? .hidden : .visible)
            } else if let neutral {
                Slider(
                    value: makeValueBinding(),
                    in: range,
                    neutralValue: neutral,
                    label: { EmptyView() },
                    onEditingChanged: handleEditingChanged
                )
                .labelsHidden()
                .sliderThumbVisibility(model.isFluid ? .hidden : .visible)
            } else {
                Slider(value: makeValueBinding(), in: range, onEditingChanged: handleEditingChanged)
                    .labelsHidden()
                    .sliderThumbVisibility(model.isFluid ? .hidden : .visible)
            }
        } else {
            Slider(value: makeValueBinding(), in: range, onEditingChanged: handleEditingChanged)
                .labelsHidden()
        }
        #elseif !os(tvOS)
        let _ = (lo, hi)
        Slider(value: makeValueBinding(), in: range, onEditingChanged: handleEditingChanged)
            .labelsHidden()
        #else
        let _ = (lo, hi)
        ProgressView(value: Double(model.fraction), total: 1.0)
        #endif
    }

    public var body: some View {
        let (lo, hi) = model.normalizedBounds
        let safeHi = hi > lo ? Double(hi) : Double(lo) + 1.0
        let range = Double(lo)...safeHi
        let tint: Color? = tintOverride ?? (
            model.disabled
                ? NvSliderModel.defaultDisabledColor.swiftUIColor
                : model.tint.map(\.swiftUIColor)
        )
        #if os(iOS) || os(visionOS)
        let usesUiKit = model.isFluid || model.tickCount >= 2 || model.neutralValue != nil
        let control: AnyView = usesUiKit
            ? AnyView(
                NvUiKitSliderRepresentable(
                    model: model,
                    disabled: model.disabled || hi <= lo,
                    tint: tint.map { UIColor($0) },
                    onChange: { q in
                        interaction.lastInteractedValue = q
                        onChange?(q)
                    },
                    onCommit: { q in
                        interaction.lastInteractedValue = nil
                        onCommit?(q)
                    },
                    onStretch: onStretch.map { cb in { @MainActor s in cb(s) } }
                )
            )
            : AnyView(
                swiftUISlider(range: range, lo: Double(lo), hi: safeHi)
                    .disabled(model.disabled || hi <= lo)
                    .tint(tint)
            )
        let configured = control.onChange(of: model.quantizedValue) { _ in clearStaleInteraction() }
        if model.vertical {
            configured
                .environment(\.layoutDirection, .leftToRight)
                .rotationEffect(.degrees(-90))
        } else {
            configured
        }
        #elseif !os(tvOS)
        let slider = swiftUISlider(range: range, lo: Double(lo), hi: safeHi)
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

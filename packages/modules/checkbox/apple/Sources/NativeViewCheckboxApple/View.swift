#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

/// Concrete standalone SwiftUI tri-state checkbox view for app hosts and previews.
public struct NvCheckboxDisplayView: View {
    public nonisolated let model: NvCheckboxModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onToggle: (@Sendable (Bool) -> Void)?

    public nonisolated init(
        model: NvCheckboxModel,
        tintOverride: Color? = nil,
        onToggle: (@Sendable (Bool) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onToggle = onToggle
    }

    @MainActor
    internal func makeMixedBindings() -> [Binding<Bool>] {
        let nextTarget = model.toggledTargetValue
        return [
            Binding(get: { true }, set: { next in if !next { onToggle?(nextTarget) } }),
            Binding(get: { false }, set: { next in if next { onToggle?(nextTarget) } }),
        ]
    }

    private static func srgbColor(_ c: Rgba) -> Color {
        Color(.sRGB, red: Double(c.r) / 255.0, green: Double(c.g) / 255.0, blue: Double(c.b) / 255.0, opacity: Double(c.a) / 255.0)
    }

    public var body: some View {
        let tint: Color? = tintOverride ?? (
            model.disabled
                ? Self.srgbColor(NvCheckboxModel.defaultDisabledColor)
                : model.tint.map(Self.srgbColor)
        )
        #if os(macOS)
        Group {
            if model.isIndeterminate {
                Toggle(sources: makeMixedBindings(), isOn: \.self) { Text(model.label) }
            } else {
                Toggle(isOn: Binding(get: { model.isChecked }, set: { onToggle?($0) })) { Text(model.label) }
            }
        }
        .toggleStyle(.checkbox)
        .modifier(NvCheckboxLabelVisibility(hidden: model.label.isEmpty))
        .disabled(model.disabled)
        .tint(tint)
        #else
        let symbol = model.isChecked ? "checkmark.square.fill" : (model.isIndeterminate ? "minus.square.fill" : "square")
        let iconColor: Color = model.state == .unchecked
            ? Self.srgbColor(model.effectiveBorderColor())
            : (tintOverride ?? Self.srgbColor(model.effectiveFillColor()))
        Button {
            onToggle?(model.toggledTargetValue)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: symbol)
                    .foregroundStyle(iconColor)
                if !model.label.isEmpty { Text(model.label) }
            }
        }
        .buttonStyle(.plain)
        .disabled(model.disabled)
        .tint(tint)
        #endif
    }
}

private struct NvCheckboxLabelVisibility: ViewModifier {
    let hidden: Bool
    func body(content: Content) -> some View {
        if hidden { content.labelsHidden() } else { content }
    }
}
#endif

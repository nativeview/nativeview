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

    public var body: some View {
        let tint: Color? = tintOverride ?? model.tint.map {
            Color(.sRGB, red: Double($0.r) / 255.0, green: Double($0.g) / 255.0, blue: Double($0.b) / 255.0, opacity: Double($0.a) / 255.0)
        }
        #if os(macOS)
        Group {
            if model.isIndeterminate {
                let mixedSources: [Binding<Bool>] = [
                    Binding(get: { true }, set: { _ in onToggle?(true) }),
                    Binding(get: { false }, set: { _ in onToggle?(true) }),
                ]
                Toggle(sources: mixedSources, isOn: \.self) { Text(model.label) }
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
        Button {
            onToggle?(model.toggledTargetValue)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: symbol)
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

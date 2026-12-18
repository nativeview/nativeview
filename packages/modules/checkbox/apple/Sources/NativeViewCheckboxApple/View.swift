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


    public var body: some View {
        let tint: Color? = tintOverride ?? (
            model.disabled
                ? NvCheckboxModel.defaultDisabledColor.swiftUIColor
                : model.tint.map(\.swiftUIColor)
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
            ? model.effectiveBorderColor().swiftUIColor
            : (tintOverride ?? model.effectiveFillColor().swiftUIColor)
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

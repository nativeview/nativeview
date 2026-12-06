#if canImport(SwiftUI)
import NativeViewHost
import SwiftUI

private func resolvedToggleTint(model: NvToggleModel, tintOverride: Color?) -> Color? {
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

private extension View {
    @ViewBuilder
    func hideLabelsIf(_ hidden: Bool) -> some View {
        if hidden {
            self.labelsHidden()
        } else {
            self
        }
    }
}

#if canImport(AppIntents)
import AppIntents

/// Concrete interactive WidgetKit toggle view generic over any caller-supplied `AppIntent`.
///
/// Generic over `Intent: AppIntent` so `NativeViewToggleApple` has zero dependency on
/// `packages/modules/widgets` or `NativeViewWidgetsProviderApple`.
@available(iOS 17.0, macOS 14.0, watchOS 10.0, tvOS 17.0, visionOS 1.0, *)
public struct NvToggleWidgetView<Intent: AppIntent>: View {
    public nonisolated let model: NvToggleModel
    public nonisolated let intent: Intent
    public nonisolated let tintOverride: Color?

    public nonisolated init(model: NvToggleModel, intent: Intent, tintOverride: Color? = nil) {
        self.model = model
        self.intent = intent
        self.tintOverride = tintOverride
    }

    public var body: some View {
        Toggle(isOn: model.checked, intent: intent) {
            HStack(spacing: 6) {
                Image(systemName: model.checked ? "checkmark.circle.fill" : "circle")
                    .imageScale(.small)
                Text(model.label)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            .font(.footnote.weight(.medium))
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .hideLabelsIf(model.label.isEmpty)
        .disabled(model.disabled)
        .tint(resolvedToggleTint(model: model, tintOverride: tintOverride))
    }
}
#endif

/// Concrete non-intent SwiftUI toggle view for standard app hosts (`swiftui-kit`) or static previews.
public struct NvToggleDisplayView: View {
    public nonisolated let model: NvToggleModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onToggle: (@Sendable (Bool) -> Void)?

    public nonisolated init(
        model: NvToggleModel,
        tintOverride: Color? = nil,
        onToggle: (@Sendable (Bool) -> Void)? = nil
    ) {
        self.model = model
        self.tintOverride = tintOverride
        self.onToggle = onToggle
    }

    public var body: some View {
        Toggle(
            isOn: Binding(
                get: { model.checked },
                set: { newValue in onToggle?(newValue) }
            )
        ) {
            Text(model.label)
        }
        .hideLabelsIf(model.label.isEmpty)
        .disabled(model.disabled)
        .tint(resolvedToggleTint(model: model, tintOverride: tintOverride))
    }
}
#endif

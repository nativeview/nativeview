#if canImport(SwiftUI)
import NveHost
import SwiftUI

#if canImport(AppIntents)
import AppIntents

/// Concrete interactive WidgetKit toggle view generic over any caller-supplied `AppIntent`.
///
/// Generic over `Intent: AppIntent` so `NveToggleApple` has zero dependency on
/// `packages/modules/widgets` or `NveWidgetsProviderApple`.
@available(iOS 17.0, macOS 14.0, watchOS 10.0, tvOS 17.0, visionOS 1.0, *)
public struct NveToggleWidgetView<Intent: AppIntent>: View {
    public nonisolated let model: NveToggleModel
    public nonisolated let intent: Intent
    public nonisolated let tintOverride: Color?

    public nonisolated init(model: NveToggleModel, intent: Intent, tintOverride: Color? = nil) {
        self.model = model
        self.intent = intent
        self.tintOverride = tintOverride
    }

    public var body: some View {
        Toggle(isOn: model.checked, intent: intent) {
            Text(model.label)
        }
        .disabled(model.disabled)
        .tint(resolvedTint)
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

/// Concrete non-intent SwiftUI toggle view for standard app hosts (`swiftui-kit`) or static previews.
public struct NveToggleDisplayView: View {
    public nonisolated let model: NveToggleModel
    public nonisolated let tintOverride: Color?
    public nonisolated let onToggle: (@Sendable (Bool) -> Void)?

    public nonisolated init(
        model: NveToggleModel,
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
        .disabled(model.disabled)
        .tint(resolvedTint)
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

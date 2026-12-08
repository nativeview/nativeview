import NativeViewHapticsApple
import SwiftUI

/// Prevents a combined click + long-press button from double-firing on hold followed by release.
public struct LongPressTriggerGate: Sendable {
    private var isPressing = false
    private var handledByLongPress = false

    public init() {}

    /// Marks the beginning of a new press interaction so a prior cancelled hold never eats a new click.
    public mutating func beginPressIfNeeded() {
        if !isPressing {
            isPressing = true
            handledByLongPress = false
        }
    }

    /// Marks the end of the pointer press interaction.
    public mutating func endPress() {
        isPressing = false
    }

    /// Consumes a completed long-press gesture and returns `true` to trigger the haptic once.
    public mutating func handleLongPressEnded() -> Bool {
        handledByLongPress = true
        return true
    }

    /// Returns `true` when the button release should trigger the haptic (i.e. not already fired by long press).
    public mutating func shouldTriggerOnClick() -> Bool {
        defer {
            handledByLongPress = false
            isPressing = false
        }
        return !handledByLongPress
    }
}

/// Interactive macOS SwiftUI showcase exercising `NativeViewHapticsApple` (`AppleHapticsHost`).
public struct HapticsShowcaseView: View {
    @StateObject private var controller: HapticsShowcaseController
    @State private var longPressGate = LongPressTriggerGate()

    @MainActor
    public init(controller: HapticsShowcaseController? = nil) {
        _controller = StateObject(wrappedValue: controller ?? HapticsShowcaseController())
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                headerSection
                capabilityCard
                impactSection
                notificationAndSelectionSection
                declarativeInteractionsSection
                prepareSection
                eventLogSection
            }
            .padding(16)
        }
        .background(Color(.sRGB, red: 15 / 255, green: 23 / 255, blue: 42 / 255, opacity: 1.0))
        .preferredColorScheme(.dark)
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .center) {
                Text("NativeView Haptics Showcase")
                    .font(.title3.weight(.semibold))
                    .foregroundStyle(.white)
                Spacer()
                HStack(spacing: 6) {
                    badge(
                        controller.isMuted ? "Muted" : "Enabled",
                        tint: controller.isMuted ? .orange : .green
                    )
                    badge("Fires: \(controller.totalFiredCount)", tint: .blue)
                    badge("Prepared: \(controller.preparedCount)", tint: .purple)
                }
            }
            Text("Direct-FFI AppleHapticsHost exercising impact, notification, selection, declarative interaction, and prepare APIs on macOS.")
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(spacing: 16) {
                Toggle("Mute Haptics", isOn: $controller.isMuted)
                    .toggleStyle(.switch)
                    .controlSize(.small)
                Toggle("Auto-Prepare Before Trigger", isOn: $controller.autoPrepareOnTrigger)
                    .toggleStyle(.switch)
                    .controlSize(.small)
                Spacer()
            }
            .font(.caption)
            .foregroundStyle(.white.opacity(0.9))
        }
    }

    private var capabilityCard: some View {
        cardContainer(title: "Host Capability") {
            HStack(alignment: .top, spacing: 12) {
                VStack(alignment: .leading, spacing: 3) {
                    Text("\(controller.capability.backendName) · \(controller.capability.apiSummary)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.white)
                    Text(controller.capability.note)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                VStack(alignment: .trailing, spacing: 3) {
                    badge(
                        controller.capability.performerAvailable ? "Performer Ready" : "Unavailable",
                        tint: controller.capability.performerAvailable ? .mint : .orange
                    )
                    Text("surface #\(controller.surface.surface_id) (gen \(controller.surface.reload_gen))")
                        .font(.caption2.monospaced())
                        .foregroundStyle(.secondary)
                }
            }
            if let error = controller.lastError {
                Text("Last error: \(error)")
                    .font(.caption.monospaced())
                    .foregroundStyle(.red)
            }
        }
    }

    private var impactSection: some View {
        cardContainer(title: "Impact Styles (ImpactStyle)") {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 5), spacing: 8) {
                ForEach(HapticsCatalog.impacts) { preset in
                    Button {
                        controller.triggerImpact(preset.style)
                    } label: {
                        VStack(spacing: 3) {
                            Text(preset.label)
                                .font(.callout.weight(.medium))
                            Text(preset.patternSummary)
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.indigo)
                }
            }
        }
    }

    private var notificationAndSelectionSection: some View {
        HStack(alignment: .top, spacing: 12) {
            cardContainer(title: "Notifications (NotificationHaptic)") {
                HStack(spacing: 8) {
                    ForEach(HapticsCatalog.notifications) { preset in
                        Button {
                            controller.triggerNotification(preset.kind)
                        } label: {
                            VStack(spacing: 2) {
                                Text(preset.label)
                                    .font(.callout.weight(.medium))
                                Text(preset.patternSummary)
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 6)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(notificationTint(for: preset.kind))
                    }
                }
            }
            cardContainer(title: "Selection Tick") {
                Button {
                    controller.triggerSelection()
                } label: {
                    VStack(spacing: 2) {
                        Text("Selection")
                            .font(.callout.weight(.medium))
                        Text("Alignment")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
                }
                .buttonStyle(.borderedProminent)
                .tint(.cyan)
            }
            .frame(width: 190)
        }
    }

    private var declarativeInteractionsSection: some View {
        cardContainer(title: "Declarative Interactions (HapticInteraction)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    interactionButton(.tap, subtitle: "PressActivate")
                    interactionButton(.pressDown, subtitle: "PressDown")
                    Button {
                        if longPressGate.shouldTriggerOnClick() {
                            controller.triggerDeclarative(.longPress)
                        }
                    } label: {
                        VStack(spacing: 2) {
                            Text("Long Press")
                                .font(.callout.weight(.medium))
                            Text("Click or Hold")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 8)
                    }
                    .buttonStyle(.bordered)
                    .simultaneousGesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { _ in longPressGate.beginPressIfNeeded() }
                            .onEnded { _ in longPressGate.endPress() }
                    )
                    .simultaneousGesture(
                        LongPressGesture(minimumDuration: 0.45).onEnded { _ in
                            if longPressGate.handleLongPressEnded() {
                                controller.triggerDeclarative(.longPress)
                            }
                        }
                    )
                }

                HStack(spacing: 16) {
                    Toggle(
                        isOn: Binding(
                            get: { controller.switchOn },
                            set: { controller.setSwitchOn($0) }
                        )
                    ) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Switch Toggle (ToggleOn / ToggleOff)")
                                .font(.callout.weight(.medium))
                            Text("State: \(controller.switchOn ? "On" : "Off")")
                                .font(.caption2)
                                .foregroundStyle(.secondary)
                        }
                    }
                    .toggleStyle(.switch)

                    Divider().frame(height: 28)

                    VStack(alignment: .leading, spacing: 4) {
                        Text("Scroll Snap Detents")
                            .font(.caption.weight(.medium))
                            .foregroundStyle(.secondary)
                        HStack(spacing: 6) {
                            ForEach(0..<5, id: \.self) { detent in
                                Button("\(detent + 1)") {
                                    controller.selectSnapDetent(detent)
                                }
                                .buttonStyle(.borderedProminent)
                                .tint(controller.selectedSnapDetent == detent ? .teal : .gray.opacity(0.35))
                                .controlSize(.small)
                            }
                        }
                    }
                }
            }
        }
    }

    private var prepareSection: some View {
        cardContainer(title: "Generator Pre-Warming (prepare)") {
            HStack(spacing: 10) {
                Picker("Style", selection: $controller.selectedPrepareStyle) {
                    ForEach(HapticsCatalog.prepareStyles) { preset in
                        Text(preset.label).tag(preset.style)
                    }
                }
                .labelsHidden()
                .frame(maxWidth: 220)

                Button("Prepare Selected") {
                    controller.prepare(controller.selectedPrepareStyle)
                }
                .buttonStyle(.bordered)

                Button("Prepare All (12)") {
                    controller.prepareAllStyles()
                }
                .buttonStyle(.borderedProminent)
                .tint(.purple)

                Spacer()
            }
        }
    }

    private var eventLogSection: some View {
        cardContainer(title: "Live Trigger History (\(controller.events.count))") {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Most recent triggers dispatched through \(controller.capability.backendName).")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Clear Log") {
                        controller.clearLog()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .disabled(controller.events.isEmpty)
                }

                if controller.events.isEmpty {
                    Text("No haptics fired yet. Activate any control above to inspect dispatch events.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .padding(.vertical, 12)
                } else {
                    VStack(spacing: 4) {
                        ForEach(controller.events.prefix(12)) { entry in
                            HStack(spacing: 8) {
                                Text("#\(entry.id)")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                                    .frame(width: 34, alignment: .leading)
                                badge(entry.category.rawValue, tint: categoryTint(for: entry.category))
                                Text(entry.label)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(.white)
                                Text(entry.detail)
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                                Spacer()
                                badge(entry.outcome.label, tint: outcomeTint(for: entry.outcome))
                            }
                            .padding(.vertical, 4)
                            .padding(.horizontal, 8)
                            .background(Color.white.opacity(0.04), in: RoundedRectangle(cornerRadius: 6))
                        }
                    }
                }
            }
        }
    }

    private func interactionButton(_ interaction: HapticInteraction, subtitle: String) -> some View {
        Button {
            controller.triggerDeclarative(interaction)
        } label: {
            VStack(spacing: 2) {
                Text(interaction.label)
                    .font(.callout.weight(.medium))
                Text(subtitle)
                    .font(.caption2)
                    .foregroundStyle(.secondary)
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, 8)
        }
        .buttonStyle(.bordered)
    }

    private func cardContainer<Content: View>(
        title: String,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text(title)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.white.opacity(0.85))
            content()
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(
            Color(.sRGB, red: 30 / 255, green: 41 / 255, blue: 59 / 255, opacity: 1.0),
            in: RoundedRectangle(cornerRadius: 10)
        )
        .overlay(
            RoundedRectangle(cornerRadius: 10)
                .strokeBorder(Color.white.opacity(0.08), lineWidth: 1)
        )
    }

    private func badge(_ text: String, tint: Color) -> some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(tint.opacity(0.2), in: Capsule())
            .foregroundStyle(tint)
    }

    private func notificationTint(for kind: NotificationHaptic) -> Color {
        switch kind {
        case .success: .green
        case .warning: .orange
        case .error: .red
        }
    }

    private func categoryTint(for category: HapticEventCategory) -> Color {
        switch category {
        case .impact: .indigo
        case .notification: .orange
        case .selection: .cyan
        case .interaction: .teal
        case .prepare: .purple
        }
    }

    private func outcomeTint(for outcome: HapticEventOutcome) -> Color {
        switch outcome {
        case .dispatched: .green
        case .muted: .orange
        case .failed: .red
        }
    }
}

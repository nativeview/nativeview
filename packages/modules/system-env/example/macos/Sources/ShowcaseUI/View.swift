import NativeViewSystemEnvApple
import SwiftUI

/// Interactive Apple SwiftUI showcase (macOS & iOS) backed by `SystemEnvShowcaseController` and `AppleSystemEnvHost`.
public struct SystemEnvShowcaseView: View {
    @StateObject private var controller: SystemEnvShowcaseController

    public init(controller: SystemEnvShowcaseController? = nil) {
        _controller = StateObject(wrappedValue: controller ?? SystemEnvShowcaseController())
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                snapshotCardsSection
                simulationSection
                eventLogSection
            }
            #if os(iOS)
            .padding(14)
            #else
            .padding(20)
            #endif
            .frame(maxWidth: 920, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .clipped()
        .preferredColorScheme(preferredScheme)
    }

    private var preferredScheme: ColorScheme? {
        guard let override = controller.overrideTheme else {
            return nil
        }
        switch override.colorScheme {
        case .light: return .light
        case .dark: return .dark
        case .unspecified: return nil
        }
    }

    private var accentColor: Color {
        let c = SystemEnvCatalog.rgbaComponents(controller.activeTheme.accentRgba)
        return Color(red: c.r, green: c.g, blue: c.b, opacity: c.a)
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            ViewThatFits(in: .horizontal) {
                HStack(alignment: .center, spacing: 10) {
                    Text("NativeView SystemEnv Showcase")
                        .font(.title2.weight(.semibold))
                    headerBadges
                    Spacer()
                    headerActions
                }
                VStack(alignment: .leading, spacing: 8) {
                    Text("NativeView SystemEnv Showcase")
                        .font(.title3.weight(.semibold))
                    headerBadges
                    headerActions
                }
            }

            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    Text("Host: \(controller.hostDescription)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text("theme_changed: \(controller.themeEventCount) • locale_changed: \(controller.localeEventCount)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text("Host: \(controller.hostDescription)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Text("theme_changed: \(controller.themeEventCount) • locale_changed: \(controller.localeEventCount)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
            }

            if let error = controller.lastError {
                Text("Host Error: \(error)")
                    .font(.caption.monospaced())
                    .foregroundStyle(.red)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    private var headerBadges: some View {
        HStack(spacing: 8) {
            statusPill(
                controller.hasAnyOverride ? "Override Active" : "Live OS",
                tint: controller.hasAnyOverride ? .orange : .green
            )
            statusPill(
                controller.isObservingOS ? "OS Observer On" : "Manual Sink",
                tint: controller.isObservingOS ? .blue : .secondary
            )
        }
    }

    private var headerActions: some View {
        HStack(spacing: 8) {
            Button("Refresh Live OS") {
                controller.refreshFromLiveOS(clearOverrides: true)
            }
            .buttonStyle(.borderedProminent)
            .tint(accentColor)

            if controller.hasAnyOverride {
                Button("Clear Overrides") {
                    controller.clearOverrides()
                }
                .buttonStyle(.bordered)
            }
        }
    }

    private var snapshotCardsSection: some View {
        #if os(iOS)
        VStack(alignment: .leading, spacing: 14) {
            themeSnapshotCard
            localeSnapshotCard
        }
        #else
        HStack(alignment: .top, spacing: 14) {
            themeSnapshotCard
            localeSnapshotCard
        }
        #endif
    }

    private var themeSnapshotCard: some View {
        let theme = controller.activeTheme
        return GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                metricRow("Color Scheme", SystemEnvCatalog.colorSchemeLabel(theme.colorScheme))
                metricRow("Contrast", SystemEnvCatalog.contrastLabel(theme.contrast))
                metricRow("Reduced Motion", theme.reducedMotion ? "Enabled" : "Off")
                metricRow("Reduced Transparency", theme.reducedTransparency ? "Enabled" : "Off")
                HStack {
                    Text("Accent Color")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    Spacer()
                    RoundedRectangle(cornerRadius: 4)
                        .fill(accentColor)
                        .frame(width: 20, height: 20)
                        .overlay(
                            RoundedRectangle(cornerRadius: 4)
                                .strokeBorder(Color.primary.opacity(0.25), lineWidth: 1)
                        )
                    Text(SystemEnvCatalog.accentHex(theme.accentRgba))
                        .font(.subheadline.monospaced())
                }
                metricRow("Font Scale", SystemEnvCatalog.fontScaleText(theme.fontScaleX1000))
                metricRow("Display Scale (DPR)", SystemEnvCatalog.scaleFactorText(theme.scaleFactorX100))
            }
            .padding(4)
        } label: {
            HStack {
                Text("Theme Snapshot (RawThemeSnapshot)")
                    .font(.headline)
                Spacer()
                if controller.isThemeOverridden {
                    statusPill("Simulated", tint: .orange)
                }
            }
        }
        .frame(maxWidth: .infinity)
    }

    private var localeSnapshotCard: some View {
        let locale = controller.activeLocale
        let isRtl = locale.textDirection == .rtl
        return GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                metricRow("BCP-47 Tag", locale.tag)
                metricRow("Language", locale.language)
                metricRow("Region", locale.region.isEmpty ? "—" : locale.region)
                HStack {
                    Text("Text Direction")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                    Spacer()
                    statusPill(
                        SystemEnvCatalog.directionLabel(locale.textDirection),
                        tint: isRtl ? .purple : .blue
                    )
                }
                metricRow("Clock Preference", locale.uses24hClock ? "24-hour" : "12-hour")
                metricRow("Timezone", locale.timezone)

                Divider()

                HStack {
                    Text(isRtl ? "اتجاه النص من اليمين إلى اليسار" : "Directional layout preview")
                        .font(.caption)
                    Spacer()
                    Text(isRtl ? "RTL" : "LTR")
                        .font(.caption2.monospaced().weight(.semibold))
                }
                .padding(8)
                .background(accentColor.opacity(0.12), in: RoundedRectangle(cornerRadius: 6))
                .environment(\.layoutDirection, isRtl ? .rightToLeft : .leftToRight)
            }
            .padding(4)
        } label: {
            HStack {
                Text("Locale Snapshot (LocaleSnapshot)")
                    .font(.headline)
                Spacer()
                if controller.isLocaleOverridden {
                    statusPill("Simulated", tint: .orange)
                }
            }
        }
        .frame(maxWidth: .infinity)
    }

    private var simulationSection: some View {
        let theme = controller.activeTheme
        let fontScaleBinding = Binding<Double>(
            get: { Double(controller.activeTheme.fontScaleX1000) / 1000.0 },
            set: { controller.setFontScale($0) }
        )
        let dprBinding = Binding<Double>(
            get: { Double(controller.activeTheme.scaleFactorX100) / 100.0 },
            set: { controller.setScaleFactor($0) }
        )
        let reducedMotionBinding = Binding<Bool>(
            get: { controller.activeTheme.reducedMotion },
            set: { controller.setReducedMotion($0) }
        )
        let reducedTransparencyBinding = Binding<Bool>(
            get: { controller.activeTheme.reducedTransparency },
            set: { controller.setReducedTransparency($0) }
        )
        let contrastBinding = Binding<Bool>(
            get: { controller.activeTheme.contrast == .high },
            set: { controller.setContrast($0 ? .high : .standard) }
        )

        return GroupBox("Interactive Simulation & Override Presets") {
            VStack(alignment: .leading, spacing: 14) {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Theme Presets")
                        .font(.subheadline.weight(.semibold))
                    #if os(iOS)
                    LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                        ForEach(SystemEnvCatalog.themePresets) { preset in
                            Button {
                                controller.applyThemePreset(preset)
                            } label: {
                                Text(preset.label)
                                    .font(.caption.weight(.medium))
                                    .lineLimit(2)
                                    .multilineTextAlignment(.center)
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    #else
                    HStack(spacing: 8) {
                        ForEach(SystemEnvCatalog.themePresets) { preset in
                            Button(preset.label) {
                                controller.applyThemePreset(preset)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    #endif
                }

                #if os(iOS)
                VStack(alignment: .leading, spacing: 10) {
                    HStack(spacing: 8) {
                        Text("Scheme:")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        Button("Light") { controller.setColorScheme(.light) }
                            .buttonStyle(.bordered)
                            .tint(theme.colorScheme == .light ? accentColor : nil)
                        Button("Dark") { controller.setColorScheme(.dark) }
                            .buttonStyle(.bordered)
                            .tint(theme.colorScheme == .dark ? accentColor : nil)
                    }
                    Toggle("High Contrast", isOn: contrastBinding)
                    Toggle("Reduced Motion", isOn: reducedMotionBinding)
                    Toggle("Reduced Transparency", isOn: reducedTransparencyBinding)
                }

                VStack(alignment: .leading, spacing: 10) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Font Scale: \(SystemEnvCatalog.fontScaleText(theme.fontScaleX1000))")
                            .font(.caption.monospaced())
                        Slider(value: fontScaleBinding, in: 0.50...3.50, step: 0.05)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Display Scale (DPR): \(SystemEnvCatalog.scaleFactorText(theme.scaleFactorX100))")
                            .font(.caption.monospaced())
                        Slider(value: dprBinding, in: 0.50...4.00, step: 0.25)
                    }
                }
                #else
                HStack(spacing: 16) {
                    HStack(spacing: 6) {
                        Text("Scheme:")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                        Button("Light") { controller.setColorScheme(.light) }
                            .buttonStyle(.bordered)
                            .tint(theme.colorScheme == .light ? accentColor : nil)
                        Button("Dark") { controller.setColorScheme(.dark) }
                            .buttonStyle(.bordered)
                            .tint(theme.colorScheme == .dark ? accentColor : nil)
                    }
                    Toggle("High Contrast", isOn: contrastBinding)
                    Toggle("Reduced Motion", isOn: reducedMotionBinding)
                    Toggle("Reduced Transparency", isOn: reducedTransparencyBinding)
                }

                HStack(spacing: 24) {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Font Scale: \(SystemEnvCatalog.fontScaleText(theme.fontScaleX1000))")
                            .font(.caption.monospaced())
                        Slider(value: fontScaleBinding, in: 0.50...3.50, step: 0.05)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Display Scale (DPR): \(SystemEnvCatalog.scaleFactorText(theme.scaleFactorX100))")
                            .font(.caption.monospaced())
                        Slider(value: dprBinding, in: 0.50...4.00, step: 0.25)
                    }
                }
                #endif

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    Text("Locale Presets")
                        .font(.subheadline.weight(.semibold))
                    #if os(iOS)
                    LazyVGrid(columns: [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)], spacing: 8) {
                        ForEach(SystemEnvCatalog.localePresets) { preset in
                            Button {
                                controller.applyLocalePreset(preset)
                            } label: {
                                Text("\(preset.label) (\(SystemEnvCatalog.directionLabel(preset.snapshot.textDirection)))")
                                    .font(.caption.weight(.medium))
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    #else
                    HStack(spacing: 8) {
                        ForEach(SystemEnvCatalog.localePresets) { preset in
                            Button("\(preset.label) (\(SystemEnvCatalog.directionLabel(preset.snapshot.textDirection)))") {
                                controller.applyLocalePreset(preset)
                            }
                            .buttonStyle(.bordered)
                        }
                    }
                    #endif
                }
            }
            .padding(4)
        }
    }

    private var eventLogSection: some View {
        GroupBox {
            if controller.events.isEmpty {
                Text("No retained events recorded yet.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(6)
            } else {
                VStack(alignment: .leading, spacing: 8) {
                    ForEach(controller.events.prefix(15)) { entry in
                        #if os(iOS)
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 6) {
                                statusPill(
                                    entry.kind.rawValue,
                                    tint: entry.kind == .themeChanged ? .blue : .purple
                                )
                                statusPill(
                                    entry.source.rawValue,
                                    tint: entry.source == .liveOS ? .green : .orange
                                )
                                Spacer(minLength: 4)
                                Text("\(entry.wireBytesCount) B\(entry.retained ? " • retained" : "")")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(.secondary)
                            }
                            Text(entry.summary)
                                .font(.caption.monospaced())
                                .lineLimit(2)
                        }
                        .padding(.vertical, 4)
                        #else
                        HStack(alignment: .firstTextBaseline, spacing: 8) {
                            statusPill(
                                entry.kind.rawValue,
                                tint: entry.kind == .themeChanged ? .blue : .purple
                            )
                            statusPill(
                                entry.source.rawValue,
                                tint: entry.source == .liveOS ? .green : .orange
                            )
                            Text(entry.summary)
                                .font(.caption.monospaced())
                                .lineLimit(2)
                            Spacer()
                            Text("\(entry.wireBytesCount) B\(entry.retained ? " • retained" : "")")
                                .font(.caption2.monospaced())
                                .foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 3)
                        #endif
                    }
                }
                .padding(4)
            }
        } label: {
            HStack {
                Text("Retained Change-Event Log")
                    .font(.headline)
                Spacer()
                Button("Clear Log") {
                    controller.clearLog()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
    }

    private func metricRow(_ label: String, _ value: String) -> some View {
        HStack {
            Text(label)
                .font(.subheadline)
                .foregroundStyle(.secondary)
            Spacer()
            Text(value)
                .font(.subheadline.monospaced())
        }
    }

    private func statusPill(_ text: String, tint: Color) -> some View {
        Text(text)
            .font(.caption2.weight(.semibold))
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .foregroundStyle(tint)
            .background(tint.opacity(0.15), in: Capsule())
    }
}

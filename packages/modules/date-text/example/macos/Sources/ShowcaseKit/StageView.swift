import AppKit
import Foundation
import NativeViewDateTextApple
import NativeViewDateTextSwiftUI
import NativeViewHost
import NativeViewSwiftUI
import SwiftUI

/// Interactive macOS SwiftUI showcase rendering live `nv.date_text` nodes through
/// `NvDateTextPaintComponent` (`NativeViewDateTextSwiftUI`) and `NvDateTextView` (`NativeViewDateTextApple`).
public struct DateTextShowcaseView: View {
    @State private var config: DateTextShowcaseConfig
    @StateObject private var bridge: DateTextShowcaseSceneBridge
    private let fixedNowEpochS: Int64?

    public init(
        initialConfig: DateTextShowcaseConfig = DateTextShowcaseConfig(),
        fixedNowEpochS: Int64? = DateTextEpochPreset.leapDay2024.epochS
    ) {
        self.fixedNowEpochS = fixedNowEpochS
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(
            wrappedValue: Self.makeBridge(initialConfig: initialConfig, fixedNowEpochS: fixedNowEpochS)
        )
    }

    private static func makeBridge(
        initialConfig: DateTextShowcaseConfig,
        fixedNowEpochS: Int64?
    ) -> DateTextShowcaseSceneBridge {
        do {
            return try DateTextShowcaseSceneBridge(
                initialConfig: initialConfig,
                fixedNowEpochS: fixedNowEpochS
            )
        } catch {
            fatalError("Failed to initialize DateTextShowcaseSceneBridge: \(error)")
        }
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                headerRow
                Text(config.mode.showcaseSubtitle)
                    .font(.caption)
                    .foregroundStyle(.secondary)

                liveStage
                comparisonStrip
                controlsPanel
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
        .onChange(of: config) { next in
            bridge.update(config: next)
        }
    }

    private var headerRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 8) {
                Text("NativeView DateText Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                Spacer(minLength: 12)
                statusPills
            }
            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView DateText Showcase")
                    .font(.title3.weight(.semibold))
                statusPills
            }
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill("Mode: \(config.mode.wireName)", tint: .accentColor)
            statusPill("ISO: \(config.iso8601Label)", tint: .green)
            statusPill(config.isTimeVarying ? "Clock: live" : "Clock: static", tint: .indigo)
            statusPill("Ref: \(config.referencePreview())", tint: .orange)
        }
    }

    private func statusPill(_ label: String, tint: Color) -> some View {
        Text(label)
            .font(.caption.weight(.medium).monospacedDigit())
            .lineLimit(1)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(tint.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
    }

    private var stageMetadataText: String {
        let m = config.primaryModel
        let sign = config.nudgeS >= 0 ? "+" : ""
        return "start=\(m.startEpochS) target=\(m.targetEpochS) fallback=\"\(m.fallback)\" nudge=\(sign)\(config.nudgeS)s"
    }

    @ViewBuilder
    private var liveStage: some View {
        VStack(alignment: .leading, spacing: 8) {
            Group {
                switch config.renderMode {
                case .sceneCanvas:
                    GeometryReader { geo in
                        NvSceneCanvasView(controller: bridge.controller)
                            .onAppear { bridge.update(config: config, stageSize: geo.size) }
                            .onChange(of: geo.size) { nextSize in
                                bridge.update(config: config, stageSize: nextSize)
                            }
                    }
                case .swiftUIDateText:
                    ZStack {
                        Color(.sRGB, red: 15 / 255, green: 23 / 255, blue: 42 / 255, opacity: 1)
                        NvDateTextView(model: config.primaryModel)
                            .font(.system(size: 38, weight: .bold).monospacedDigit())
                            .foregroundStyle(
                                Color(
                                    .sRGB,
                                    red: Double(dateTextStageColor.r) / 255.0,
                                    green: Double(dateTextStageColor.g) / 255.0,
                                    blue: Double(dateTextStageColor.b) / 255.0,
                                    opacity: 1
                                )
                            )
                            .lineLimit(1)
                            .minimumScaleFactor(0.6)
                            .padding(.horizontal, 20)
                    }
                }
            }
            .frame(height: DateTextShowcaseConfig.defaultStageSize.height)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.16), lineWidth: 1)
            )

            Text(stageMetadataText)
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .truncationMode(.middle)
        }
    }

    private var comparisonStrip: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("All 6 Modes Live Comparison")
                .font(.subheadline.weight(.semibold))
            LazyVGrid(
                columns: Array(repeating: GridItem(.flexible(), spacing: 8), count: 3),
                spacing: 8
            ) {
                ForEach(orderedDateTextModes, id: \.self) { item in
                    comparisonCard(for: item)
                }
            }
        }
    }

    private func comparisonCard(for item: NvDateTextTables.Values.DateTextMode) -> some View {
        let selected = config.mode == item
        let itemModel = config.model(for: item)
        return Button {
            config.mode = item
        } label: {
            VStack(alignment: .leading, spacing: 4) {
                Text(item.showcaseLabel)
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                comparisonCardValue(model: itemModel)
                    .frame(maxWidth: .infinity, minHeight: 24, maxHeight: 24, alignment: .leading)
            }
            .padding(10)
            .background(
                Color(.sRGB, red: 15 / 255, green: 23 / 255, blue: 42 / 255, opacity: 1),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(
                        selected
                            ? Color(.sRGB, red: 56 / 255, green: 189 / 255, blue: 248 / 255, opacity: 1)
                            : Color.white.opacity(0.16),
                        lineWidth: selected ? 1.5 : 1
                    )
            )
            .environment(\.colorScheme, .dark)
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private func comparisonCardValue(model: NvDateTextModel) -> some View {
        switch config.renderMode {
        case .sceneCanvas:
            let cardStyle = NvTextStyle(
                color: NvColor(dateTextCompareColor),
                fontSize: 15,
                fontWeight: 700,
                italic: false,
                align: .left,
                maxLines: 1,
                decoration: 0
            )
            let isStatic = model.mode == .time
                || model.mode == .date
                || (model.startEpochS == 0 && model.targetEpochS == 0)
            if let pinnedNow = fixedNowEpochS {
                Canvas { ctx, size in
                    NvDateTextPaintComponent.draw(
                        model,
                        at: pinnedNow,
                        style: cardStyle,
                        in: CGRect(origin: .zero, size: size),
                        into: &ctx
                    )
                }
            } else if isStatic {
                Canvas { ctx, size in
                    NvDateTextPaintComponent.draw(
                        model,
                        at: config.anchorEpochS,
                        style: cardStyle,
                        in: CGRect(origin: .zero, size: size),
                        into: &ctx
                    )
                }
            } else {
                TimelineView(.periodic(from: .now, by: 1.0)) { timeline in
                    let nowS = Int64(timeline.date.timeIntervalSince1970)
                    Canvas { ctx, size in
                        NvDateTextPaintComponent.draw(
                            model,
                            at: nowS,
                            style: cardStyle,
                            in: CGRect(origin: .zero, size: size),
                            into: &ctx
                        )
                    }
                }
            }
        case .swiftUIDateText:
            NvDateTextView(model: model)
                .font(.system(size: 14, weight: .bold).monospacedDigit())
                .foregroundStyle(.white)
                .lineLimit(1)
                .minimumScaleFactor(0.75)
        }
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 8) {
                Text("DateText Mode")
                    .font(.subheadline.weight(.semibold))
                Picker("DateText Mode", selection: $config.mode) {
                    ForEach(orderedDateTextModes, id: \.self) { mode in
                        Text(mode.showcaseLabel).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }

            Divider()

            VStack(alignment: .leading, spacing: 8) {
                Text("Timestamp Preset")
                    .font(.subheadline.weight(.semibold))
                HStack(spacing: 8) {
                    ForEach(DateTextTimestampPreset.allCases) { preset in
                        Button(preset.label) {
                            config.selectPreset(preset)
                        }
                        .buttonStyle(.bordered)
                        .tint(config.preset == preset ? .accentColor : .secondary)
                        .controlSize(.small)
                    }
                }
            }

            Divider()

            HStack(alignment: .top, spacing: 16) {
                VStack(alignment: .leading, spacing: 8) {
                    Text("UTC Reference Epoch")
                        .font(.subheadline.weight(.semibold))
                    HStack(spacing: 6) {
                        ForEach(DateTextEpochPreset.allCases) { epoch in
                            Button(epoch.label) {
                                config.selectEpoch(epoch)
                            }
                            .buttonStyle(.bordered)
                            .tint(config.selectedEpochPreset == epoch ? .accentColor : .secondary)
                            .controlSize(.small)
                        }
                        if fixedNowEpochS == nil {
                            Button("Live Now") {
                                config.setAnchorEpoch(Int64(Date().timeIntervalSince1970))
                            }
                            .buttonStyle(.bordered)
                            .tint(config.selectedEpochPreset == nil ? .accentColor : .secondary)
                            .controlSize(.small)
                        }
                    }
                }

                Spacer(minLength: 8)

                VStack(alignment: .leading, spacing: 8) {
                    Text("Target Nudge")
                        .font(.subheadline.weight(.semibold))
                    HStack(spacing: 6) {
                        Button("-60s") {
                            config.nudge(by: -dateTextNudgeStepS)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button("+60s") {
                            config.nudge(by: dateTextNudgeStepS)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button("Reset") {
                            config.resetNudge()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                        .disabled(config.nudgeS == 0)
                    }
                }
            }

            Divider()

            HStack(spacing: 12) {
                Text("gen \(bridge.generation)")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)

                Spacer()

                Picker("Renderer", selection: $config.renderMode) {
                    ForEach(DateTextRenderMode.allCases) { mode in
                        Text(mode.label).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 240)
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

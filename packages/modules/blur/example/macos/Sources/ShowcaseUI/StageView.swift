import NativeViewBlurApple
import NativeViewBlurSwiftUI
import NativeViewSwiftUI
import SwiftUI

/// Reusable Apple SwiftUI showcase exercising `NativeViewBlurSwiftUI` (`NvBlurOverlayComponent` +
/// live AppKit `NSVisualEffectView` on macOS / UIKit `UIVisualEffectView` on iOS) across all 6
/// `NvBlurMaterial` variants, interactive intensity slider, translucent tint presets, and
/// `Circular` vs `Continuous` corner curves.
public struct BlurShowcaseView: View {
    @State private var config: BlurShowcaseConfig
    @StateObject private var bridge: BlurShowcaseSceneBridge

    public init(initialConfig: BlurShowcaseConfig = BlurShowcaseConfig()) {
        _config = State(initialValue: initialConfig)
        _bridge = StateObject(wrappedValue: Self.makeBridge(initialConfig: initialConfig))
    }

    private static func makeBridge(initialConfig: BlurShowcaseConfig) -> BlurShowcaseSceneBridge {
        do {
            return try BlurShowcaseSceneBridge(initialConfig: initialConfig)
        } catch {
            fatalError("Failed to initialize BlurShowcaseSceneBridge: \(error)")
        }
    }

    private var showcaseBackgroundColor: Color {
        #if canImport(AppKit)
        Color(nsColor: .windowBackgroundColor)
        #elseif canImport(UIKit)
        Color(uiColor: .systemBackground)
        #else
        Color.clear
        #endif
    }

    private var platformEffectName: String {
        #if canImport(AppKit)
        "AppKit NSVisualEffectView"
        #elseif canImport(UIKit)
        "UIKit UIVisualEffectView"
        #else
        "SwiftUI Material"
        #endif
    }

    private var outerPadding: CGFloat {
        #if os(iOS)
        16
        #else
        20
        #endif
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerRow
                Text(
                    "Live NvBlurOverlayComponent mounting \(platformEffectName) through NvSceneCanvasView over a layered backdrop."
                )
                .font(.caption)
                .foregroundStyle(.secondary)

                liveStage
                materialStrip
                controlsPanel
            }
            .padding(outerPadding)
        }
        .background(showcaseBackgroundColor)
        .onChange(of: config) { next in
            bridge.update(config: next)
        }
    }

    private var statusPills: some View {
        HStack(spacing: 6) {
            statusPill(ShowcaseMaterials.label(for: config.material), tint: .accentColor)
            statusPill(
                String(format: "%d%% (~%.1fpx)", Int((config.sanitizedProps.intensity * 100).rounded()), config.effectiveBlurPx),
                tint: .green
            )
            statusPill(config.tint.label, tint: .secondary)
            statusPill(config.cornerCurve.label, tint: .indigo)
        }
    }

    private var headerRow: some View {
        ViewThatFits(in: .horizontal) {
            HStack(alignment: .center, spacing: 8) {
                Text("NativeView Blur Showcase")
                    .font(.title2.weight(.semibold))
                    .lineLimit(1)
                    .fixedSize(horizontal: true, vertical: false)
                Spacer(minLength: 12)
                statusPills
                    .fixedSize(horizontal: true, vertical: false)
            }

            VStack(alignment: .leading, spacing: 8) {
                Text("NativeView Blur Showcase")
                    .font(.title3.weight(.semibold))
                ScrollView(.horizontal, showsIndicators: false) {
                    statusPills
                }
            }
        }
    }

    private func statusPill(_ label: String, tint: Color) -> some View {
        Text(label)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(tint.opacity(0.16), in: Capsule())
            .overlay(Capsule().strokeBorder(tint.opacity(0.35), lineWidth: 1))
    }

    private var liveStage: some View {
        GeometryReader { geo in
            NvSceneCanvasView(controller: bridge.controller)
                .environment(\.colorScheme, .dark)
                .onAppear { bridge.update(config: config, stageSize: geo.size) }
                .onChange(of: geo.size) { nextSize in
                    bridge.update(config: config, stageSize: nextSize)
                }
        }
        .frame(height: ShowcaseBackdrop.stageSize.height)
        .clipShape(RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .strokeBorder(Color.white.opacity(0.16), lineWidth: 1)
        )
    }

    private var materialStrip: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Materials (6 tiers)")
                    .font(.subheadline.weight(.semibold))
                Spacer()
                Button("Cycle Material") {
                    config.material = ShowcaseMaterials.next(after: config.material)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }

            LazyVGrid(columns: [GridItem(.adaptive(minimum: 102), spacing: 8)], spacing: 8) {
                ForEach(ShowcaseMaterials.all, id: \.self) { mat in
                    let selected = config.material == mat
                    Button {
                        config.material = mat
                    } label: {
                        ZStack {
                            LinearGradient(
                                colors: [Color.cyan, Color.pink, Color.orange],
                                startPoint: .topLeading,
                                endPoint: .bottomTrailing
                            )
                            RoundedRectangle(cornerRadius: 10, style: config.cornerCurve.swiftUIStyle)
                                .fill(mat.swiftUIMaterial)
                                .opacity(Double(config.sanitizedProps.intensity))
                                .padding(4)
                            if let tintOverlay = config.tint.overlayColor {
                                RoundedRectangle(cornerRadius: 10, style: config.cornerCurve.swiftUIStyle)
                                    .fill(tintOverlay)
                                    .opacity(Double(config.sanitizedProps.intensity))
                                    .padding(4)
                            }
                            VStack(spacing: 2) {
                                Text(ShowcaseMaterials.label(for: mat))
                                    .font(.caption.weight(.semibold))
                                Text(String(format: "%.0fpx", ShowcaseMaterials.baseBlurPx(for: mat)))
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .padding(.vertical, 8)
                        }
                        .frame(height: 54)
                        .clipShape(RoundedRectangle(cornerRadius: 12, style: config.cornerCurve.swiftUIStyle))
                        .overlay(
                            RoundedRectangle(cornerRadius: 12, style: config.cornerCurve.swiftUIStyle)
                                .strokeBorder(selected ? Color.accentColor : Color.primary.opacity(0.15), lineWidth: selected ? 2.5 : 1)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var controlsPanel: some View {
        VStack(alignment: .leading, spacing: 14) {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Intensity")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(String(format: "%.2f (%d%%)", config.sanitizedProps.intensity, Int((config.sanitizedProps.intensity * 100).rounded())))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 10) {
                        intensitySlider
                            .frame(minWidth: 160)
                        intensityPresetRow(expandButtons: false)
                            .fixedSize(horizontal: true, vertical: false)
                    }

                    VStack(alignment: .leading, spacing: 8) {
                        intensitySlider
                        intensityPresetRow(expandButtons: true)
                    }
                }
            }

            Divider()

            ViewThatFits(in: .horizontal) {
                HStack(alignment: .top, spacing: 24) {
                    tintOverlaySection(compactGrid: false)
                        .fixedSize(horizontal: true, vertical: false)
                    Spacer(minLength: 12)
                    cornerCurveSection(fixedWidth: 180)
                }

                VStack(alignment: .leading, spacing: 14) {
                    tintOverlaySection(compactGrid: true)
                    cornerCurveSection(fixedWidth: nil)
                }
            }

            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Corner Radius")
                        .font(.subheadline.weight(.semibold))
                    Spacer()
                    Text(String(format: "%.0f pt", config.cornerRadius))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { Double(config.cornerRadius) },
                        set: { config.cornerRadius = CGFloat($0) }
                    ),
                    in: 0.0...48.0,
                    step: 1.0
                )
            }
        }
        .padding(14)
        .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }

    private var intensitySlider: some View {
        Slider(
            value: Binding(
                get: { Double(config.intensity) },
                set: { config.intensity = Float($0) }
            ),
            in: 0.0...1.0
        )
    }

    private func intensityPresetRow(expandButtons: Bool) -> some View {
        HStack(spacing: 8) {
            ForEach([Float(0.0), 0.25, 0.6, 1.0], id: \.self) { preset in
                Button {
                    config.intensity = preset
                } label: {
                    Text("\(Int((preset * 100).rounded()))%")
                        .lineLimit(1)
                        .frame(maxWidth: expandButtons ? .infinity : nil)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
    }

    private func tintOverlaySection(compactGrid: Bool) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Tint Overlay")
                .font(.subheadline.weight(.semibold))
            if compactGrid {
                let all = ShowcaseTint.allCases
                let rowStarts = Array(stride(from: 0, to: all.count, by: 2))
                VStack(spacing: 8) {
                    ForEach(rowStarts, id: \.self) { start in
                        HStack(spacing: 8) {
                            tintButton(for: all[start], expand: true)
                            if start + 1 < all.count {
                                tintButton(for: all[start + 1], expand: true)
                            } else {
                                Color.clear
                                    .frame(maxWidth: .infinity, maxHeight: 0)
                            }
                        }
                    }
                }
            } else {
                HStack(spacing: 8) {
                    ForEach(ShowcaseTint.allCases) { tint in
                        tintButton(for: tint, expand: false)
                    }
                }
            }
        }
    }

    private func tintButton(for tint: ShowcaseTint, expand: Bool) -> some View {
        let selected = config.tint == tint
        return Button {
            config.tint = tint
        } label: {
            HStack(spacing: 6) {
                Circle()
                    .fill(tint.swatchColor)
                    .overlay(Circle().strokeBorder(Color.primary.opacity(0.35), lineWidth: 1))
                    .frame(width: 12, height: 12)
                Text(tint.label)
                    .font(.caption)
                    .lineLimit(1)
            }
            .frame(maxWidth: expand ? .infinity : nil, alignment: .leading)
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(
                selected ? Color.accentColor.opacity(0.22) : Color.secondary.opacity(0.12),
                in: RoundedRectangle(cornerRadius: 8, style: .continuous)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .strokeBorder(selected ? Color.accentColor : Color.clear, lineWidth: 1.5)
            )
        }
        .buttonStyle(.plain)
    }

    private func cornerCurveSection(fixedWidth: CGFloat?) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Corner Curve")
                .font(.subheadline.weight(.semibold))
            Picker("Corner Curve", selection: $config.cornerCurve) {
                ForEach(ShowcaseCornerCurve.allCases) { curve in
                    Text(curve.label).tag(curve)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .frame(width: fixedWidth)
        }
    }
}

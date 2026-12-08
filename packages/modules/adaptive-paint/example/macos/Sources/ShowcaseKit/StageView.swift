import NativeViewAdaptivePaintApple
import SwiftUI

public struct StageView: View {
    @ObservedObject public var model: ShowcaseModel

    public init(model: ShowcaseModel) {
        self.model = model
    }

    private let columns = [
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
        GridItem(.flexible(), spacing: 10),
    ]

    public var body: some View {
        let surface = model.resolvedSurface
        let row = model.encodedRow

        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                sandboxSection(surface: surface, row: row)
                swatchGallerySection
            }
            .padding(18)
        }
        .frame(minWidth: 820, minHeight: 580, alignment: .topLeading)
        .preferredColorScheme(model.appearance.colorScheme)
    }

    private var headerSection: some View {
        HStack(alignment: .center, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text("NativeView Adaptive Paint — macOS Showcase")
                    .font(.title2.bold())
                Text(
                    "nv.adaptive_paint: \(NvAdaptivePaintTables.AdaptivePaint.words) words "
                        + "(\(NvAdaptivePaintTables.AdaptivePaint.dense ? "dense" : "sparse")) | "
                        + "\(NvSystemColor.allCases.count) SystemColor roles | "
                        + "\(NvSemanticTone.allCases.count) SemanticTone buckets"
                )
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(.secondary)
            }
            Spacer()
            Picker("Appearance", selection: $model.appearance) {
                ForEach(ShowcaseAppearance.allCases) { mode in
                    Text(mode.title).tag(mode)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .accessibilityLabel("Appearance")
            .frame(width: 300)
        }
    }

    private func sandboxSection(surface: ResolvedSurface, row: AdaptivePaintRow) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 8) {
                ForEach(ResolutionTier.allCases) { tier in
                    Button(tier.title) {
                        model.tierMode = tier
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(model.tierMode == tier ? .accentColor : .gray)
                }
            }

            if model.tierMode == .systemColor {
                HStack(spacing: 14) {
                    Picker("Background", selection: $model.bgSystemRole) {
                        ForEach(ShowcaseModel.activeSystemRoles, id: \.rawValue) { role in
                            Text(AdaptivePaintResolver.roleLabel(role)).tag(role)
                        }
                    }
                    Picker("Foreground", selection: $model.fgSystemRole) {
                        ForEach(ShowcaseModel.activeSystemRoles, id: \.rawValue) { role in
                            Text(AdaptivePaintResolver.roleLabel(role)).tag(role)
                        }
                    }
                    Picker("Border", selection: $model.borderSystemRole) {
                        ForEach(ShowcaseModel.activeSystemRoles, id: \.rawValue) { role in
                            Text(AdaptivePaintResolver.roleLabel(role)).tag(role)
                        }
                    }
                }
                .font(.caption)
            } else if model.tierMode == .explicitPair {
                HStack(spacing: 14) {
                    Picker("Background Tone", selection: $model.bgTone) {
                        ForEach(NvSemanticTone.allCases, id: \.rawValue) { tone in
                            Text(AdaptivePaintResolver.toneLabel(tone)).tag(tone)
                        }
                    }
                    Picker("Foreground Tone", selection: $model.fgTone) {
                        ForEach(NvSemanticTone.allCases, id: \.rawValue) { tone in
                            Text(AdaptivePaintResolver.toneLabel(tone)).tag(tone)
                        }
                    }
                }
                .font(.caption)
            }

            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Live 3-Tier Precedence Card")
                        .font(.headline)
                        .foregroundStyle(surface.foreground.swiftUIColor)
                    Spacer()
                    Text(surface.background.tier.title)
                        .font(.system(.caption, design: .monospaced).bold())
                        .padding(.horizontal, 8)
                        .padding(.vertical, 3)
                        .background(surface.border.swiftUIColor.opacity(0.28))
                        .foregroundStyle(surface.foreground.swiftUIColor)
                        .clipShape(RoundedRectangle(cornerRadius: 6))
                }

                Text(
                    "bg=\(surface.background.hexString)  "
                        + "fg=\(surface.foreground.hexString)  "
                        + "border=\(surface.border.hexString)  "
                        + "bgTone=\(AdaptivePaintResolver.toneLabel(surface.bgTone))  "
                        + "fgTone=\(AdaptivePaintResolver.toneLabel(surface.fgTone))"
                )
                .font(.system(.caption, design: .monospaced))
                .foregroundStyle(surface.foreground.swiftUIColor)

                Text("row words: \(row.hexWords)")
                    .font(.system(.caption2, design: .monospaced))
                    .foregroundStyle(surface.foreground.swiftUIColor.opacity(0.8))
            }
            .padding(14)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(surface.background.swiftUIColor)
            .overlay(
                RoundedRectangle(cornerRadius: 10)
                    .stroke(surface.border.swiftUIColor, lineWidth: 2)
            )
            .clipShape(RoundedRectangle(cornerRadius: 10))
        }
    }

    private var swatchGallerySection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("AppKit SystemColor Swatches (click to inspect in Tier 1)")
                .font(.headline)

            LazyVGrid(columns: columns, spacing: 10) {
                ForEach(model.swatches) { entry in
                    Button {
                        model.selectSwatch(entry.role)
                    } label: {
                        VStack(alignment: .leading, spacing: 6) {
                            HStack(spacing: 4) {
                                RoundedRectangle(cornerRadius: 4)
                                    .fill(AdaptivePaintResolver.swiftUIColor(for: entry.light))
                                    .frame(height: 22)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 4)
                                            .stroke(Color.primary.opacity(0.18), lineWidth: 0.75)
                                    )
                                RoundedRectangle(cornerRadius: 4)
                                    .fill(AdaptivePaintResolver.swiftUIColor(for: entry.dark))
                                    .frame(height: 22)
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 4)
                                            .stroke(Color.primary.opacity(0.18), lineWidth: 0.75)
                                    )
                            }
                            Text(AdaptivePaintResolver.roleLabel(entry.role))
                                .font(.caption.bold())
                                .lineLimit(1)
                            Text("L \(entry.lightHex)  D \(entry.darkHex)")
                                .font(.system(size: 10, design: .monospaced))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                        .padding(8)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .background(Color(nsColor: .controlBackgroundColor))
                        .overlay(
                            RoundedRectangle(cornerRadius: 8)
                                .stroke(Color(nsColor: .separatorColor), lineWidth: 1)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 8))
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }
}

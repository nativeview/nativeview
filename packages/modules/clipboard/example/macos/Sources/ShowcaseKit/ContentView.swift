#if canImport(AppKit)
import AppKit
#elseif canImport(UIKit)
import UIKit
#endif
import NativeViewClipboardApple
import SwiftUI

/// Interactive Apple SwiftUI showcase view for `NativeViewClipboardApple` on macOS and iOS.
public struct ClipboardShowcaseView: View {
    @ObservedObject private var controller: ClipboardShowcaseController

    public init(controller: ClipboardShowcaseController) {
        self.controller = controller
    }

    private var headerTitle: String {
        #if os(iOS)
        "Clipboard Showcase (iOS SwiftUI)"
        #else
        "Clipboard Showcase (macOS SwiftUI)"
        #endif
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerCard
                formatInspectorCard
                plainTextCard
                richTextCard
                pngImageCard
                fileListCard
                validationProbesCard
                readoutCard
            }
            #if os(iOS)
            .padding(16)
            #else
            .padding(20)
            #endif
        }
        #if os(macOS)
        .frame(minWidth: 720, minHeight: 680)
        #endif
        .onAppear {
            #if os(iOS)
            controller.probeFormats()
            #else
            controller.refreshAll()
            #endif
        }
    }

    private var headerCard: some View {
        GroupBox(headerTitle) {
            VStack(alignment: .leading, spacing: 10) {
                ViewThatFits(in: .horizontal) {
                    HStack {
                        backendPicker
                            .frame(maxWidth: 320)
                        Spacer()
                        headerActionButtons
                    }
                    VStack(alignment: .leading, spacing: 8) {
                        backendPicker
                        headerActionButtons
                    }
                }

                HStack(spacing: 12) {
                    Text("Last operation: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Text("Ops: \(controller.operationCount)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }

                if let error = controller.lastError {
                    Text("Host Error: \(error)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.red)
                        .fixedSize(horizontal: false, vertical: true)
                }

                if !controller.validationErrors.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(controller.validationErrors, id: \.self) { message in
                            Text("Validation: \(message)")
                                .font(.caption)
                                .foregroundStyle(.orange)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private var backendPicker: some View {
        Picker(
            "Backend",
            selection: Binding(
                get: { controller.mode },
                set: { controller.switchMode($0) }
            )
        ) {
            ForEach(ClipboardBackendMode.allCases) { mode in
                Text(mode.rawValue).tag(mode)
            }
        }
        .pickerStyle(.segmented)
    }

    private var headerActionButtons: some View {
        HStack(spacing: 8) {
            Button("Refresh") { controller.refreshAll() }
                #if os(iOS)
                .buttonStyle(.bordered)
                .controlSize(.small)
                #endif
            Button("Clear", role: .destructive) { controller.clearClipboard() }
                #if os(iOS)
                .buttonStyle(.bordered)
                .controlSize(.small)
                #endif
        }
    }

    private var formatInspectorCard: some View {
        GroupBox("Format Presence (hasText & hasFormat)") {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 10) {
                    statusPill(title: "hasText", active: controller.hasText)
                    Divider().frame(height: 18)
                    ForEach(allClipboardFormats, id: \.rawValue) { format in
                        statusPill(
                            title: clipboardFormatLabel(format),
                            active: controller.formatPresence[format] ?? false
                        )
                    }
                    Spacer()
                    Button("Probe") { controller.probeFormats() }
                }
                VStack(alignment: .leading, spacing: 8) {
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 68), spacing: 6)],
                        alignment: .leading,
                        spacing: 6
                    ) {
                        statusPill(title: "hasText", active: controller.hasText)
                        ForEach(allClipboardFormats, id: \.rawValue) { format in
                            statusPill(
                                title: clipboardFormatLabel(format),
                                active: controller.formatPresence[format] ?? false
                            )
                        }
                    }
                    Button("Probe Formats") { controller.probeFormats() }
                        #if os(iOS)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        #endif
                }
            }
            .padding(8)
        }
    }

    private var plainTextCard: some View {
        GroupBox("Plain Text") {
            VStack(alignment: .leading, spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(TextPreset.all) { preset in
                            Button(preset.label) {
                                controller.draftPlainText = preset.text
                                controller.writePlainText(preset.text)
                            }
                            #if os(iOS)
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            #endif
                        }
                    }
                }

                TextField("UTF-8 plain text", text: $controller.draftPlainText)
                    .textFieldStyle(.roundedBorder)

                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 8) {
                        plainTextActionButtons
                    }
                    LazyVGrid(
                        columns: [GridItem(.adaptive(minimum: 120), spacing: 6)],
                        alignment: .leading,
                        spacing: 6
                    ) {
                        plainTextActionButtons
                    }
                }
            }
            .padding(8)
        }
    }

    @ViewBuilder
    private var plainTextActionButtons: some View {
        Button("Write Plain Text") {
            controller.writePlainText(controller.draftPlainText)
        }
        .buttonStyle(.borderedProminent)
        #if os(iOS)
        .controlSize(.small)
        #endif
        Button("Read Plain Text") { controller.readPlainText() }
            #if os(iOS)
            .buttonStyle(.bordered)
            .controlSize(.small)
            #endif
        Button("Check hasText") { controller.checkHasText() }
            #if os(iOS)
            .buttonStyle(.bordered)
            .controlSize(.small)
            #endif
    }

    private var richTextCard: some View {
        GroupBox("Rich Text (Plain + HTML + RTF)") {
            VStack(alignment: .leading, spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(RichPreset.all) { preset in
                            Button(preset.label) {
                                controller.draftRichPlain = preset.payload.plainText ?? ""
                                controller.draftRichHtml = preset.payload.html ?? ""
                                controller.draftRichRtf = preset.payload.rtf ?? ""
                                controller.writeRich(preset.payload)
                            }
                            #if os(iOS)
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            #endif
                        }
                    }
                }

                TextField("Plain text fallback", text: $controller.draftRichPlain)
                    .textFieldStyle(.roundedBorder)
                TextField("HTML markup", text: $controller.draftRichHtml)
                    .textFieldStyle(.roundedBorder)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                TextField("RTF payload", text: $controller.draftRichRtf)
                    .textFieldStyle(.roundedBorder)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif

                HStack(spacing: 8) {
                    Button("Write Rich") { controller.writeDraftRich() }
                        .buttonStyle(.borderedProminent)
                        #if os(iOS)
                        .controlSize(.small)
                        #endif
                    Button("Read Rich") { controller.readRich() }
                        #if os(iOS)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        #endif
                }
            }
            .padding(8)
        }
    }

    private var pngImageCard: some View {
        GroupBox("PNG Image (NvClipboardPolicy cap: \(ClipboardPolicyLimits.maxImagePngBytes / (1024 * 1024)) MiB)") {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 12) {
                    pngActionButtons
                    pngPreviewSummary
                    Spacer()
                }
                VStack(alignment: .leading, spacing: 8) {
                    HStack(spacing: 8) {
                        pngActionButtons
                    }
                    HStack(spacing: 8) {
                        pngPreviewSummary
                    }
                }
            }
            .padding(8)
        }
    }

    @ViewBuilder
    private var pngActionButtons: some View {
        Button("Write Sample 1x1 PNG") { controller.writeSamplePng() }
            .buttonStyle(.borderedProminent)
            #if os(iOS)
            .controlSize(.small)
            #endif
        Button("Read PNG") { controller.readPng() }
            #if os(iOS)
            .buttonStyle(.bordered)
            .controlSize(.small)
            #endif
    }

    @ViewBuilder
    private var pngPreviewSummary: some View {
        if let bytes = controller.lastPngBytes, let image = controller.lastPngImage {
            previewImageView(image)
                .resizable()
                .interpolation(.none)
                .frame(width: 24, height: 24)
                .overlay(RoundedRectangle(cornerRadius: 4).stroke(.secondary, lineWidth: 1))
            Text("\(bytes.count) bytes (valid PNG header)")
                .font(.caption.monospacedDigit())
                .foregroundStyle(.secondary)
        } else {
            Text("No PNG loaded")
                .font(.caption)
                .foregroundStyle(.secondary)
        }
    }

    private func previewImageView(_ image: ClipboardPreviewImage) -> Image {
        #if canImport(AppKit)
        Image(nsImage: image)
        #elseif canImport(UIKit)
        Image(uiImage: image)
        #endif
    }

    private var fileListCard: some View {
        GroupBox("File List (NvClipboardPolicy max: \(ClipboardPolicyLimits.maxFileListCount) entries)") {
            VStack(alignment: .leading, spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 8) {
                        ForEach(FileListPreset.all) { preset in
                            Button(preset.label) {
                                controller.draftFilesText = preset.paths.joined(separator: "\n")
                                controller.writeFiles(preset.paths)
                            }
                            #if os(iOS)
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            #endif
                        }
                    }
                }

                TextEditor(text: $controller.draftFilesText)
                    .font(.body.monospaced())
                    .frame(height: 68)
                    #if os(iOS)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    #endif
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary, lineWidth: 1))

                HStack(spacing: 8) {
                    Button("Write Files") { controller.writeDraftFiles() }
                        .buttonStyle(.borderedProminent)
                        #if os(iOS)
                        .controlSize(.small)
                        #endif
                    Button("Read Files") { controller.readFiles() }
                        #if os(iOS)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        #endif
                }
            }
            .padding(8)
        }
    }

    private var validationProbesCard: some View {
        GroupBox("Contract Validation Probes") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 135))], alignment: .leading, spacing: 8) {
                ForEach(InvalidPayloadCase.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runInvalidPayloadProbe(probe)
                    }
                    #if os(iOS)
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    #endif
                }
            }
            .padding(8)
        }
    }

    private var readoutCard: some View {
        GroupBox("Live Readout") {
            VStack(alignment: .leading, spacing: 6) {
                readoutRow("Plain", controller.lastPlainText ?? "<empty>")
                readoutRow("HTML", controller.lastRich?.html ?? "<empty>")
                readoutRow("RTF", controller.lastRich?.rtf ?? "<empty>")
                readoutRow(
                    "PNG",
                    controller.lastPngBytes.map { "\($0.count) bytes" } ?? "<empty>"
                )
                readoutRow(
                    "Files",
                    controller.lastFiles?.joined(separator: ", ") ?? "<empty>"
                )
            }
            .padding(8)
        }
    }

    private func readoutRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text("\(label):")
                .font(.caption.weight(.semibold))
                .frame(width: 52, alignment: .trailing)
            Text(value)
                .font(.caption.monospaced())
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
            Spacer()
        }
    }

    private func statusPill(title: String, active: Bool) -> some View {
        Text(title)
            .font(.caption.weight(.medium))
            .lineLimit(1)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(active ? Color.accentColor.opacity(0.2) : Color.secondary.opacity(0.12))
            .foregroundStyle(active ? Color.accentColor : .secondary)
            .clipShape(Capsule())
    }
}

import AppKit
import NativeViewClipboardApple
import SwiftUI

/// Interactive macOS SwiftUI showcase view for `NativeViewClipboardApple`.
public struct ClipboardShowcaseView: View {
    @ObservedObject private var controller: ClipboardShowcaseController

    public init(controller: ClipboardShowcaseController) {
        self.controller = controller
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
            .padding(20)
        }
        .frame(minWidth: 720, minHeight: 680)
        .onAppear {
            controller.refreshAll()
        }
    }

    private var headerCard: some View {
        GroupBox("Clipboard Showcase (macOS SwiftUI)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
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
                    .frame(maxWidth: 320)

                    Spacer()

                    Button("Refresh") { controller.refreshAll() }
                    Button("Clear", role: .destructive) { controller.clearClipboard() }
                }

                HStack(spacing: 12) {
                    Text("Last operation: \(controller.lastOperation)")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text("Ops: \(controller.operationCount)")
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                }

                if let error = controller.lastError {
                    Text("Host Error: \(error)")
                        .font(.callout.weight(.medium))
                        .foregroundStyle(.red)
                }

                if !controller.validationErrors.isEmpty {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(controller.validationErrors, id: \.self) { message in
                            Text("Validation: \(message)")
                                .font(.caption)
                                .foregroundStyle(.orange)
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private var formatInspectorCard: some View {
        GroupBox("Format Presence (hasText & hasFormat)") {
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
            .padding(8)
        }
    }

    private var plainTextCard: some View {
        GroupBox("Plain Text") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(TextPreset.all) { preset in
                        Button(preset.label) {
                            controller.draftPlainText = preset.text
                            controller.writePlainText(preset.text)
                        }
                    }
                }

                TextField("UTF-8 plain text", text: $controller.draftPlainText)
                    .textFieldStyle(.roundedBorder)

                HStack(spacing: 8) {
                    Button("Write Plain Text") {
                        controller.writePlainText(controller.draftPlainText)
                    }
                    .buttonStyle(.borderedProminent)
                    Button("Read Plain Text") { controller.readPlainText() }
                    Button("Check hasText") { controller.checkHasText() }
                }
            }
            .padding(8)
        }
    }

    private var richTextCard: some View {
        GroupBox("Rich Text (Plain + HTML + RTF)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(RichPreset.all) { preset in
                        Button(preset.label) {
                            controller.draftRichPlain = preset.payload.plainText ?? ""
                            controller.draftRichHtml = preset.payload.html ?? ""
                            controller.draftRichRtf = preset.payload.rtf ?? ""
                            controller.writeRich(preset.payload)
                        }
                    }
                }

                TextField("Plain text fallback", text: $controller.draftRichPlain)
                    .textFieldStyle(.roundedBorder)
                TextField("HTML markup", text: $controller.draftRichHtml)
                    .textFieldStyle(.roundedBorder)
                TextField("RTF payload", text: $controller.draftRichRtf)
                    .textFieldStyle(.roundedBorder)

                HStack(spacing: 8) {
                    Button("Write Rich") { controller.writeDraftRich() }
                        .buttonStyle(.borderedProminent)
                    Button("Read Rich") { controller.readRich() }
                }
            }
            .padding(8)
        }
    }

    private var pngImageCard: some View {
        GroupBox("PNG Image (NvClipboardPolicy cap: \(ClipboardPolicyLimits.maxImagePngBytes / (1024 * 1024)) MiB)") {
            HStack(spacing: 12) {
                Button("Write Sample 1x1 PNG") { controller.writeSamplePng() }
                    .buttonStyle(.borderedProminent)
                Button("Read PNG") { controller.readPng() }

                if let bytes = controller.lastPngBytes, let image = controller.lastPngImage {
                    Image(nsImage: image)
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
                Spacer()
            }
            .padding(8)
        }
    }

    private var fileListCard: some View {
        GroupBox("File List (NvClipboardPolicy max: \(ClipboardPolicyLimits.maxFileListCount) entries)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(FileListPreset.all) { preset in
                        Button(preset.label) {
                            controller.draftFilesText = preset.paths.joined(separator: "\n")
                            controller.writeFiles(preset.paths)
                        }
                    }
                }

                TextEditor(text: $controller.draftFilesText)
                    .font(.body.monospaced())
                    .frame(height: 68)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary, lineWidth: 1))

                HStack(spacing: 8) {
                    Button("Write Files") { controller.writeDraftFiles() }
                        .buttonStyle(.borderedProminent)
                    Button("Read Files") { controller.readFiles() }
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
            Spacer()
        }
    }

    private func statusPill(title: String, active: Bool) -> some View {
        Text(title)
            .font(.caption.weight(.medium))
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(active ? Color.accentColor.opacity(0.2) : Color.secondary.opacity(0.12))
            .foregroundStyle(active ? Color.accentColor : .secondary)
            .clipShape(Capsule())
    }
}

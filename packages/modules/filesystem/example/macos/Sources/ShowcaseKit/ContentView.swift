import NativeViewFilesystemApple
import SwiftUI

/// Interactive macOS SwiftUI showcase view for `NativeViewFilesystemApple`.
public struct FilesystemShowcaseView: View {
    @ObservedObject private var controller: FilesystemShowcaseController

    public init(controller: FilesystemShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerCard
                standardDirectoriesCard
                pickersCard
                sandboxWorkspaceCard
                validationProbesCard
                operationLogCard
            }
            .padding(20)
        }
        .frame(minWidth: 760, minHeight: 720)
    }

    private var headerCard: some View {
        GroupBox("Filesystem Showcase (macOS SwiftUI)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack {
                    Picker(
                        "Backend",
                        selection: Binding(
                            get: { controller.mode },
                            set: { controller.switchMode($0) }
                        )
                    ) {
                        ForEach(FilesystemBackendMode.allCases) { mode in
                            Text(mode.rawValue).tag(mode)
                        }
                    }
                    .pickerStyle(.segmented)
                    .frame(maxWidth: 320)

                    Spacer()

                    Button("Query All Paths") { controller.queryAllStandardPaths() }
                    Button("Reset Sandbox", role: .destructive) { controller.resetSandbox() }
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

    private var standardDirectoriesCard: some View {
        GroupBox("Standard Directories (StandardPathKind)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(allStandardPathKinds, id: \.rawValue) { kind in
                        Button(standardPathKindLabel(kind)) {
                            _ = controller.queryStandardPath(kind)
                        }
                    }
                }

                Divider()

                VStack(alignment: .leading, spacing: 6) {
                    ForEach(allStandardPathKinds, id: \.rawValue) { kind in
                        HStack(alignment: .top, spacing: 8) {
                            Text("\(standardPathKindLabel(kind)):")
                                .font(.caption.weight(.semibold))
                                .frame(width: 78, alignment: .trailing)
                            Text(controller.standardPaths[kind] ?? "<not queried>")
                                .font(.caption.monospaced())
                                .textSelection(.enabled)
                                .foregroundStyle(controller.standardPaths[kind] == nil ? .secondary : .primary)
                            Spacer()
                        }
                    }
                }
            }
            .padding(8)
        }
    }

    private var pickersCard: some View {
        GroupBox("Native Panels (NSOpenPanel / NSSavePanel)") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    ForEach(PickerPreset.all) { preset in
                        Button(preset.label) {
                            controller.pickFiles(preset: preset)
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(controller.pendingRequestId != nil)
                    }

                    Button("Cancel Active") {
                        controller.cancelPendingDialog()
                    }
                    .disabled(controller.pendingRequestId == nil)
                }

                HStack(spacing: 8) {
                    TextField("Default save filename", text: $controller.draftSaveName)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 260)
                    Button("Save File...") {
                        controller.saveFile()
                    }
                    .disabled(controller.pendingRequestId != nil)
                }

                VStack(alignment: .leading, spacing: 4) {
                    readoutRow(
                        "Picked",
                        controller.pickedPaths.isEmpty
                            ? "<none>"
                            : controller.pickedPaths.joined(separator: ", ")
                    )
                    readoutRow("Saved", controller.savedPath ?? "<none>")
                }
            }
            .padding(8)
        }
    }

    private var sandboxWorkspaceCard: some View {
        GroupBox("Isolated Sandbox Workspace") {
            VStack(alignment: .leading, spacing: 10) {
                readoutRow("Root", controller.sandbox.rootPath)

                HStack(spacing: 8) {
                    TextField("Relative file path (e.g. notes/demo.txt)", text: $controller.draftFileName)
                        .textFieldStyle(.roundedBorder)
                    Button("Write File") { controller.writeDraftFile() }
                        .buttonStyle(.borderedProminent)
                    Button("Read") { controller.readWorkspaceFile(controller.draftFileName) }
                    Button("Stat") { controller.statWorkspaceEntry(controller.draftFileName) }
                }

                TextEditor(text: $controller.draftFileContent)
                    .font(.body.monospaced())
                    .frame(height: 76)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary, lineWidth: 1))

                HStack(spacing: 8) {
                    TextField("Subdirectory name", text: $controller.draftDirectoryName)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 240)
                    Button("Create Dir") { controller.createDirectory() }
                    Spacer()
                    Button("Refresh List") { controller.refreshWorkspace() }
                }

                if controller.workspaceEntries.isEmpty {
                    Text("Sandbox is empty.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    VStack(alignment: .leading, spacing: 4) {
                        ForEach(controller.workspaceEntries) { entry in
                            HStack(spacing: 8) {
                                Text(entry.isDirectory ? "[DIR]" : "[FILE]")
                                    .font(.caption2.monospaced())
                                    .foregroundStyle(entry.isDirectory ? .blue : .secondary)
                                    .frame(width: 44, alignment: .leading)
                                Text(entry.relativePath)
                                    .font(.caption.monospaced())
                                    .textSelection(.enabled)
                                Spacer()
                                Text("\(entry.sizeBytes) B")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.secondary)
                                if !entry.isDirectory {
                                    Button("Read") { controller.readWorkspaceFile(entry.relativePath) }
                                        .controlSize(.small)
                                }
                                Button("Stat") { controller.statWorkspaceEntry(entry.relativePath) }
                                    .controlSize(.small)
                                Button("Delete", role: .destructive) {
                                    controller.deleteWorkspaceEntry(entry.relativePath)
                                }
                                .controlSize(.small)
                            }
                        }
                    }
                }

                if let stat = controller.selectedEntryStat {
                    Divider()
                    readoutRow(
                        "Stat",
                        "\(stat.relativePath) (\(stat.isDirectory ? "dir" : "file"), \(stat.sizeBytes) bytes)"
                    )
                }
                if let content = controller.selectedFileContent, let path = controller.selectedFilePath {
                    readoutRow("Content", "[\(path)] \(content)")
                }
            }
            .padding(8)
        }
    }

    private var validationProbesCard: some View {
        GroupBox("Policy Validation Probes") {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 145))], alignment: .leading, spacing: 8) {
                ForEach(ValidationProbeCase.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runValidationProbe(probe)
                    }
                }
            }
            .padding(8)
        }
    }

    private var operationLogCard: some View {
        GroupBox("Operation Log") {
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    let total = controller.operationLog.count
                    Text(total > 10 ? "Latest 10 of \(total) events" : "\(total) event(s)")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Clear Log") { controller.clearLog() }
                        .controlSize(.small)
                }

                if controller.operationLog.isEmpty {
                    Text("No operations recorded yet.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.operationLog.prefix(10)) { entry in
                        Text("#\(entry.id) \(entry.summary)")
                            .font(.caption.monospaced())
                            .foregroundStyle(entry.isError ? .red : .primary)
                            .textSelection(.enabled)
                    }
                }
            }
            .padding(8)
        }
    }

    private func readoutRow(_ label: String, _ value: String) -> some View {
        HStack(alignment: .top, spacing: 8) {
            Text("\(label):")
                .font(.caption.weight(.semibold))
                .frame(width: 60, alignment: .trailing)
            Text(value)
                .font(.caption.monospaced())
                .textSelection(.enabled)
            Spacer()
        }
    }
}

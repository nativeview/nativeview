import NativeViewFilesystemApple
import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

/// Interactive Apple SwiftUI showcase view (macOS & iOS) for `NativeViewFilesystemApple`.
public struct FilesystemShowcaseView: View {
    @ObservedObject private var controller: FilesystemShowcaseController

    public init(controller: FilesystemShowcaseController) {
        self.controller = controller
    }

    private var twoColumnGrid: [GridItem] {
        [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]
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
            #if os(iOS)
            .padding(14)
            #else
            .padding(20)
            #endif
            .frame(maxWidth: 920, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .clipped()
        #if os(iOS)
        .scrollDismissesKeyboard(.interactively)
        .background(Color(uiColor: .systemGroupedBackground))
        #else
        .frame(minWidth: 760, minHeight: 720)
        #endif
    }

    private var platformLabel: String {
        #if os(iOS)
        "iOS SwiftUI"
        #else
        "macOS SwiftUI"
        #endif
    }

    private var pickersTitle: String {
        #if os(iOS)
        "Native Pickers (UIDocumentPickerViewController)"
        #else
        "Native Panels (NSOpenPanel / NSSavePanel)"
        #endif
    }

    private var headerCard: some View {
        GroupBox("Filesystem Showcase (\(platformLabel))") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                VStack(alignment: .leading, spacing: 8) {
                    backendPicker
                        .frame(maxWidth: .infinity)
                    HStack(spacing: 8) {
                        Button {
                            controller.queryAllStandardPaths()
                        } label: {
                            Text("Query All Paths")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)

                        Button(role: .destructive) {
                            controller.resetSandbox()
                        } label: {
                            Text("Reset Sandbox")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                #else
                HStack {
                    backendPicker
                        .frame(maxWidth: 320)
                    Spacer()
                    Button("Query All Paths") { controller.queryAllStandardPaths() }
                    Button("Reset Sandbox", role: .destructive) { controller.resetSandbox() }
                }
                #endif

                ViewThatFits(in: .horizontal) {
                    HStack(spacing: 12) {
                        Text("Last operation: \(controller.lastOperation)")
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text("Ops: \(controller.operationCount)")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Last operation: \(controller.lastOperation)")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                        Text("Ops: \(controller.operationCount)")
                            .font(.caption.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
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
            ForEach(FilesystemBackendMode.allCases) { mode in
                Text(mode.rawValue).tag(mode)
            }
        }
        .pickerStyle(.segmented)
    }

    private var standardDirectoriesCard: some View {
        GroupBox("Standard Directories (StandardPathKind)") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                    ForEach(allStandardPathKinds, id: \.rawValue) { kind in
                        Button {
                            _ = controller.queryStandardPath(kind)
                        } label: {
                            Text(standardPathKindLabel(kind))
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                #else
                HStack(spacing: 8) {
                    ForEach(allStandardPathKinds, id: \.rawValue) { kind in
                        Button(standardPathKindLabel(kind)) {
                            _ = controller.queryStandardPath(kind)
                        }
                    }
                }
                #endif

                Divider()

                VStack(alignment: .leading, spacing: 8) {
                    ForEach(allStandardPathKinds, id: \.rawValue) { kind in
                        let path = controller.standardPaths[kind]
                        let note = controller.standardPathNotes[kind]
                        let valueText = path ?? note ?? "<not queried>"
                        let tint: Color = path != nil ? .primary : (note != nil ? .orange : .secondary)

                        #if os(iOS)
                        VStack(alignment: .leading, spacing: 2) {
                            Text(standardPathKindLabel(kind))
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.secondary)
                            Text(valueText)
                                .font(.caption2.monospaced())
                                .foregroundStyle(tint)
                                .textSelection(.enabled)
                                .fixedSize(horizontal: false, vertical: true)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        #else
                        HStack(alignment: .top, spacing: 8) {
                            Text("\(standardPathKindLabel(kind)):")
                                .font(.caption.weight(.semibold))
                                .frame(width: 78, alignment: .trailing)
                            Text(valueText)
                                .font(.caption.monospaced())
                                .textSelection(.enabled)
                                .foregroundStyle(tint)
                            Spacer()
                        }
                        #endif
                    }
                }
            }
            .padding(8)
        }
    }

    private var pickersCard: some View {
        GroupBox(pickersTitle) {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                    ForEach(PickerPreset.all) { preset in
                        Button {
                            controller.pickFiles(preset: preset)
                        } label: {
                            Text(preset.label)
                                .font(.callout)
                                .lineLimit(1)
                                .minimumScaleFactor(0.85)
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(controller.pendingRequestId != nil)
                    }

                    Button {
                        controller.cancelPendingDialog()
                    } label: {
                        Text("Cancel Active")
                            .font(.callout)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                    .disabled(controller.pendingRequestId == nil)
                }

                HStack(spacing: 8) {
                    TextField("Default save filename", text: $controller.draftSaveName)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    Button("Save File...") {
                        controller.saveFile()
                    }
                    .buttonStyle(.bordered)
                    .disabled(controller.pendingRequestId != nil)
                }
                #else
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
                #endif

                VStack(alignment: .leading, spacing: 6) {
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

                #if os(iOS)
                VStack(alignment: .leading, spacing: 8) {
                    TextField("Relative file path (e.g. notes/demo.txt)", text: $controller.draftFileName)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    HStack(spacing: 8) {
                        Button {
                            controller.writeDraftFile()
                        } label: {
                            Text("Write File")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.borderedProminent)

                        Button("Read") {
                            controller.readWorkspaceFile(controller.draftFileName)
                        }
                        .buttonStyle(.bordered)

                        Button("Stat") {
                            controller.statWorkspaceEntry(controller.draftFileName)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                #else
                HStack(spacing: 8) {
                    TextField("Relative file path (e.g. notes/demo.txt)", text: $controller.draftFileName)
                        .textFieldStyle(.roundedBorder)
                    Button("Write File") { controller.writeDraftFile() }
                        .buttonStyle(.borderedProminent)
                    Button("Read") { controller.readWorkspaceFile(controller.draftFileName) }
                    Button("Stat") { controller.statWorkspaceEntry(controller.draftFileName) }
                }
                #endif

                #if os(iOS)
                TextEditor(text: $controller.draftFileContent)
                    .font(.callout.monospaced())
                    .scrollContentBackground(.hidden)
                    .padding(6)
                    .frame(height: 84)
                    .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 6))
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary, lineWidth: 1))
                #else
                TextEditor(text: $controller.draftFileContent)
                    .font(.body.monospaced())
                    .frame(height: 76)
                    .overlay(RoundedRectangle(cornerRadius: 6).stroke(.quaternary, lineWidth: 1))
                #endif

                #if os(iOS)
                VStack(alignment: .leading, spacing: 8) {
                    TextField("Subdirectory name", text: $controller.draftDirectoryName)
                        .textFieldStyle(.roundedBorder)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    HStack(spacing: 8) {
                        Button {
                            controller.createDirectory()
                        } label: {
                            Text("Create Dir")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)

                        Button {
                            controller.refreshWorkspace()
                        } label: {
                            Text("Refresh List")
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                    }
                }
                #else
                HStack(spacing: 8) {
                    TextField("Subdirectory name", text: $controller.draftDirectoryName)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 240)
                    Button("Create Dir") { controller.createDirectory() }
                    Spacer()
                    Button("Refresh List") { controller.refreshWorkspace() }
                }
                #endif

                if controller.workspaceEntries.isEmpty {
                    Text("Sandbox is empty.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                } else {
                    VStack(alignment: .leading, spacing: 8) {
                        ForEach(controller.workspaceEntries) { entry in
                            workspaceEntryRow(entry)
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

    @ViewBuilder
    private func workspaceEntryRow(_ entry: WorkspaceEntry) -> some View {
        #if os(iOS)
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(entry.isDirectory ? "[DIR]" : "[FILE]")
                    .font(.caption2.monospaced())
                    .foregroundStyle(entry.isDirectory ? .blue : .secondary)
                Text(entry.relativePath)
                    .font(.caption.monospaced())
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer()
                Text("\(entry.sizeBytes) B")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            HStack(spacing: 8) {
                if !entry.isDirectory {
                    Button("Read") { controller.readWorkspaceFile(entry.relativePath) }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                }
                Button("Stat") { controller.statWorkspaceEntry(entry.relativePath) }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                Button("Delete", role: .destructive) {
                    controller.deleteWorkspaceEntry(entry.relativePath)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
        .padding(8)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Color(uiColor: .secondarySystemBackground), in: RoundedRectangle(cornerRadius: 8))
        #else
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
        #endif
    }

    private var validationProbesCard: some View {
        GroupBox("Policy Validation Probes") {
            #if os(iOS)
            LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                ForEach(ValidationProbeCase.allCases) { probe in
                    Button {
                        controller.runValidationProbe(probe)
                    } label: {
                        Text(probe.rawValue)
                            .font(.callout)
                            .lineLimit(1)
                            .minimumScaleFactor(0.85)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                }
            }
            .padding(8)
            #else
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 145))], alignment: .leading, spacing: 8) {
                ForEach(ValidationProbeCase.allCases) { probe in
                    Button(probe.rawValue) {
                        controller.runValidationProbe(probe)
                    }
                }
            }
            .padding(8)
            #endif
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
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
            .padding(8)
        }
    }

    @ViewBuilder
    private func readoutRow(_ label: String, _ value: String) -> some View {
        #if os(iOS)
        VStack(alignment: .leading, spacing: 2) {
            Text(label)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            Text(value)
                .font(.caption2.monospaced())
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        #else
        HStack(alignment: .top, spacing: 8) {
            Text("\(label):")
                .font(.caption.weight(.semibold))
                .frame(width: 60, alignment: .trailing)
            Text(value)
                .font(.caption.monospaced())
                .textSelection(.enabled)
            Spacer()
        }
        #endif
    }
}

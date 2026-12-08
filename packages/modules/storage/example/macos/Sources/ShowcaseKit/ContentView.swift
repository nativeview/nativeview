import SwiftUI

public struct StorageShowcaseView: View {
    @ObservedObject private var controller: StorageShowcaseController

    public init(controller: StorageShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                presetsSection
                editorSection
                inspectorSection
                validationSection
                logSection
            }
            .padding(20)
            .frame(maxWidth: 940, alignment: .leading)
            .frame(maxWidth: .infinity)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("NativeView Storage — macOS Showcase")
                    .font(.title2.bold())
                Spacer()
                Picker("Driver", selection: $controller.mode) {
                    ForEach(DriverMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 320)
            }

            HStack(spacing: 12) {
                Text("Namespace: \(controller.namespace)")
                    .font(.callout.monospaced())
                Text("Keys: \(controller.keyCount)")
                    .font(.callout.monospaced())
                Text("Counter: \(controller.counterValue)")
                    .font(.callout.monospaced())
                Text("Last Op: \(controller.lastOp)")
                    .font(.callout.monospaced())
                Spacer()
                Text(controller.activeLocationSummary)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Text(controller.statusMessage)
                .font(.callout)
                .foregroundStyle(.secondary)

            if let error = controller.lastError {
                Text(error)
                    .font(.callout.monospaced())
                    .foregroundStyle(.red)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    private var presetsSection: some View {
        GroupBox("Preset Keys & Namespace Scope") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("Namespace:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    TextField("Namespace", text: $controller.namespaceInput)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 200)
                        .onSubmit {
                            controller.applyNamespaceInput()
                        }
                    Button("Apply") {
                        controller.applyNamespaceInput()
                    }
                    Button(ShowcasePresets.defaultNamespace) {
                        controller.switchNamespace(ShowcasePresets.defaultNamespace)
                    }
                    Button(ShowcasePresets.secondaryNamespace) {
                        controller.switchNamespace(ShowcasePresets.secondaryNamespace)
                    }
                    Button("Reload") {
                        controller.reload()
                    }
                    Button("Reopen Host") {
                        controller.reopenStore()
                    }
                }

                HStack(spacing: 8) {
                    Button("Save theme_pref") { controller.saveThemePref() }
                        .buttonStyle(.borderedProminent)
                    Button("Save draft_note") { controller.saveDraftNote() }
                    Button("Increment counter_bytes") { controller.incrementCounter() }
                    Button("Atomic Batch Seed") { controller.batchSeed() }
                    Spacer()
                    Button("Clear Namespace", role: .destructive) {
                        _ = controller.clearNamespace()
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var editorSection: some View {
        GroupBox("Key / Value Operations") {
            VStack(alignment: .leading, spacing: 10) {
                LabeledContent("Key") {
                    TextField("Key identifier", text: $controller.keyText)
                        .textFieldStyle(.roundedBorder)
                }
                LabeledContent("UTF-8 Value") {
                    TextField("Value payload", text: $controller.valueText)
                        .textFieldStyle(.roundedBorder)
                }
                HStack(spacing: 10) {
                    Button("Put UTF-8") { controller.putUtf8() }
                        .buttonStyle(.borderedProminent)
                    Button("Put Binary (0x00)") { controller.putBinarySample() }
                    Button("Get") { _ = controller.getValue() }
                    Button("Delete", role: .destructive) { _ = controller.deleteKey() }
                    Spacer()
                    Text("Last Read: \(controller.formattedLastRead)")
                        .font(.callout.monospaced())
                        .textSelection(.enabled)
                }
            }
            .padding(.top, 4)
        }
    }

    private var inspectorSection: some View {
        GroupBox("Prefix Enumeration & Stored Entries") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Text("Prefix Filter:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    TextField("Optional key prefix", text: $controller.prefixFilter)
                        .textFieldStyle(.roundedBorder)
                        .frame(maxWidth: 260)
                    Button("Apply Filter") { controller.reload(label: "Filtered") }
                    Button("Reset Filter") {
                        controller.prefixFilter = ""
                        controller.reload(label: "Cleared Filter")
                    }
                }

                if controller.entries.isEmpty {
                    Text("(no matching entries in '\(controller.namespace)')")
                        .font(.callout.monospaced())
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.entries) { entry in
                        HStack {
                            Text(entry.keyText)
                                .font(.callout.monospaced().bold())
                            Spacer()
                            Text(entry.displayValue)
                                .font(.callout.monospaced())
                                .foregroundStyle(.secondary)
                                .textSelection(.enabled)
                        }
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var validationSection: some View {
        GroupBox("Validation Probes (InvalidArg)") {
            HStack(spacing: 10) {
                Button("Empty Namespace") {
                    controller.probeInvalidNamespace("", label: "empty namespace")
                }
                Button("Path Traversal (..)") {
                    controller.probeInvalidNamespace("bad..ns", label: "traversal namespace")
                }
                Button("Reserved Name (CON)") {
                    controller.probeInvalidNamespace("CON", label: "reserved namespace")
                }
                Button("Empty Key") {
                    controller.probeEmptyKey()
                }
                Button("Oversize Key (>64 KiB)") {
                    controller.probeOversizedKey()
                }
            }
            .padding(.top, 4)
        }
    }

    private var logSection: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Event Log (\(controller.logs.count))")
                        .font(.headline)
                    Spacer()
                    Button("Clear") { controller.clearLogs() }
                        .disabled(controller.logs.isEmpty)
                }
                if controller.logs.isEmpty {
                    Text("No operations recorded yet.")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                } else {
                    ForEach(controller.logs) { entry in
                        Text("#\(entry.id)  \(entry.message)")
                            .font(.caption.monospaced())
                            .foregroundStyle(entry.isError ? .red : .primary)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }
}

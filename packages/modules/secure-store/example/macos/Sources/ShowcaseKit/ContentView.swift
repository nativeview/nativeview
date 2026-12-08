import SwiftUI

public struct SecureStoreShowcaseView: View {
    @ObservedObject private var controller: SecureStoreShowcaseController

    public init(controller: SecureStoreShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                headerSection
                editorSection
                readoutSection
                validationSection
                logSection
            }
            .padding(20)
        }
        .background(Color(nsColor: .windowBackgroundColor))
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("NativeView Secure Store — macOS Showcase")
                    .font(.title2.bold())
                Spacer()
                Picker("Driver", selection: $controller.mode) {
                    ForEach(DriverMode.allCases) { mode in
                        Text(mode.rawValue).tag(mode)
                    }
                }
                .pickerStyle(.segmented)
                .frame(width: 280)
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

    private var editorSection: some View {
        GroupBox("Secret Entry") {
            VStack(alignment: .leading, spacing: 10) {
                HStack(spacing: 8) {
                    Text("Presets:")
                        .font(.callout)
                        .foregroundStyle(.secondary)
                    Button("API Token") {
                        controller.applyPreset(account: "api-token", secret: "nv_demo_token_2026")
                    }
                    Button("Refresh Key") {
                        controller.applyPreset(account: "refresh-key", secret: "rk_live_rotated_9f8a")
                    }
                    Button("Session Nonce") {
                        controller.applyPreset(account: "binary-nonce", secret: "opaque-session-secret")
                    }
                }
                LabeledContent("Service") {
                    TextField("Service identifier", text: $controller.service)
                        .textFieldStyle(.roundedBorder)
                }
                LabeledContent("Account") {
                    TextField("Account identifier", text: $controller.account)
                        .textFieldStyle(.roundedBorder)
                }
                LabeledContent("UTF-8 Value") {
                    TextField("Secret payload", text: $controller.secretText)
                        .textFieldStyle(.roundedBorder)
                }
                HStack(spacing: 10) {
                    Button("Set UTF-8 Secret") {
                        controller.storeUtf8Secret()
                    }
                    .buttonStyle(.borderedProminent)

                    Button("Set Binary Sample (with 0x00)") {
                        controller.storeBinarySample()
                    }

                    Button("Get Secret") {
                        controller.readSecret()
                    }

                    Button("Delete Secret", role: .destructive) {
                        controller.deleteSecret()
                    }
                }
            }
            .padding(.top, 4)
        }
    }

    private var readoutSection: some View {
        GroupBox("Last Read Value") {
            HStack {
                Text(controller.formattedReadValue)
                    .font(.body.monospaced())
                    .textSelection(.enabled)
                Spacer()
                Toggle("Reveal", isOn: $controller.revealSecret)
                    .toggleStyle(.switch)
            }
            .padding(.top, 4)
        }
    }

    private var validationSection: some View {
        GroupBox("Key Validation Probes (InvalidArg)") {
            HStack(spacing: 10) {
                Button("Empty Service") { controller.probeEmptyService() }
                Button("Empty Account") { controller.probeEmptyAccount() }
                Button("NUL in Service") { controller.probeEmbeddedNulService() }
                Button("NUL in Account") { controller.probeEmbeddedNulAccount() }
            }
            .padding(.top, 4)
        }
    }

    private var logSection: some View {
        GroupBox {
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Operation Log (\(controller.logs.count))")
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

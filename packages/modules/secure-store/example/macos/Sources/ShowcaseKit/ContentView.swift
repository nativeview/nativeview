import SwiftUI
#if canImport(UIKit)
import UIKit
#endif

public struct SecureStoreShowcaseView: View {
    @ObservedObject private var controller: SecureStoreShowcaseController

    public init(controller: SecureStoreShowcaseController) {
        self.controller = controller
    }

    private var twoColumnGrid: [GridItem] {
        [GridItem(.flexible(), spacing: 8), GridItem(.flexible(), spacing: 8)]
    }

    private var backgroundColor: Color {
        #if canImport(UIKit)
        Color(uiColor: .systemBackground)
        #else
        Color(nsColor: .windowBackgroundColor)
        #endif
    }

    private var showcaseTitle: String {
        #if os(iOS)
        "NativeView Secure Store — iOS Showcase"
        #else
        "NativeView Secure Store — macOS Showcase"
        #endif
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
        #endif
        .background(backgroundColor)
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            #if os(iOS)
            VStack(alignment: .leading, spacing: 8) {
                Text(showcaseTitle)
                    .font(.title3.bold())
                    .fixedSize(horizontal: false, vertical: true)
                driverPicker
                    .frame(maxWidth: .infinity)
            }
            #else
            HStack {
                Text(showcaseTitle)
                    .font(.title2.bold())
                Spacer()
                driverPicker
                    .frame(width: 280)
            }
            #endif

            Text(controller.statusMessage)
                .font(.callout)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)

            if let error = controller.lastError {
                Text(error)
                    .font(.callout.monospaced())
                    .foregroundStyle(.red)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 8))
            }
        }
    }

    private var driverPicker: some View {
        Picker("Driver", selection: $controller.mode) {
            ForEach(DriverMode.allCases) { mode in
                Text(mode.rawValue).tag(mode)
            }
        }
        .pickerStyle(.segmented)
    }

    private var editorSection: some View {
        GroupBox("Secret Entry") {
            VStack(alignment: .leading, spacing: 10) {
                #if os(iOS)
                VStack(alignment: .leading, spacing: 6) {
                    Text("Presets")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.secondary)
                    LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                        presetButton("API Token", account: "api-token", secret: "nv_demo_token_2026")
                        presetButton("Refresh Key", account: "refresh-key", secret: "rk_live_rotated_9f8a")
                        presetButton("Session Nonce", account: "binary-nonce", secret: "opaque-session-secret")
                    }
                }
                #else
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
                #endif

                #if os(iOS)
                stackedField("Service", placeholder: "Service identifier", text: $controller.service)
                stackedField("Account", placeholder: "Account identifier", text: $controller.account)
                stackedField("UTF-8 Value", placeholder: "Secret payload", text: $controller.secretText)

                LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                    Button {
                        controller.storeUtf8Secret()
                    } label: {
                        Text("Set UTF-8 Secret")
                            .font(.callout)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.borderedProminent)

                    Button {
                        controller.storeBinarySample()
                    } label: {
                        Text("Set Binary (0x00)")
                            .font(.callout)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)

                    Button {
                        controller.readSecret()
                    } label: {
                        Text("Get Secret")
                            .font(.callout)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)

                    Button(role: .destructive) {
                        controller.deleteSecret()
                    } label: {
                        Text("Delete Secret")
                            .font(.callout)
                            .frame(maxWidth: .infinity)
                    }
                    .buttonStyle(.bordered)
                }
                #else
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
                #endif
            }
            .padding(.top, 4)
        }
    }

    #if os(iOS)
    private func presetButton(_ title: String, account: String, secret: String) -> some View {
        Button {
            controller.applyPreset(account: account, secret: secret)
        } label: {
            Text(title)
                .font(.callout)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
    }

    private func stackedField(_ label: String, placeholder: String, text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(label)
                .font(.caption.weight(.semibold))
                .foregroundStyle(.secondary)
            TextField(placeholder, text: text)
                .textFieldStyle(.roundedBorder)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
        }
    }
    #endif

    private var readoutSection: some View {
        GroupBox("Last Read Value") {
            HStack(alignment: .center, spacing: 12) {
                Text(controller.formattedReadValue)
                    .font(.body.monospaced())
                    .textSelection(.enabled)
                    .fixedSize(horizontal: false, vertical: true)
                Spacer(minLength: 8)
                Toggle("Reveal", isOn: $controller.revealSecret)
                    .toggleStyle(.switch)
                    .fixedSize()
            }
            .padding(.top, 4)
        }
    }

    private var validationSection: some View {
        GroupBox("Key Validation Probes (InvalidArg)") {
            #if os(iOS)
            LazyVGrid(columns: twoColumnGrid, spacing: 8) {
                probeButton("Empty Service") { controller.probeEmptyService() }
                probeButton("Empty Account") { controller.probeEmptyAccount() }
                probeButton("NUL in Service") { controller.probeEmbeddedNulService() }
                probeButton("NUL in Account") { controller.probeEmbeddedNulAccount() }
            }
            .padding(.top, 4)
            #else
            HStack(spacing: 10) {
                Button("Empty Service") { controller.probeEmptyService() }
                Button("Empty Account") { controller.probeEmptyAccount() }
                Button("NUL in Service") { controller.probeEmbeddedNulService() }
                Button("NUL in Account") { controller.probeEmbeddedNulAccount() }
            }
            .padding(.top, 4)
            #endif
        }
    }

    #if os(iOS)
    private func probeButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.callout)
                .lineLimit(1)
                .minimumScaleFactor(0.85)
                .frame(maxWidth: .infinity)
        }
        .buttonStyle(.bordered)
    }
    #endif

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
                            .fixedSize(horizontal: false, vertical: true)
                            .frame(maxWidth: .infinity, alignment: .leading)
                    }
                }
            }
        }
    }
}

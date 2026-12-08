import NativeViewWebViewApple
import SwiftUI

/// Interactive macOS SwiftUI showcase driving a live `WKWebView` session through
/// `AppleWebViewHost` and `NativeViewWebViewSwiftUI`'s `NvWebViewHostView`.
public struct WebViewShowcaseView: View {
    @ObservedObject private var controller: WebViewShowcaseController

    public init(controller: WebViewShowcaseController) {
        self.controller = controller
    }

    public var body: some View {
        HSplitView {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    headerSection
                    capabilitiesSection
                    sessionSection
                    navigationSection
                    bridgeSection
                    securityProbesSection
                }
                .padding(16)
            }
            .frame(minWidth: 360, idealWidth: 400, maxWidth: 460)

            VStack(spacing: 0) {
                liveStageSection
                Divider()
                eventLogSection
            }
            .frame(minWidth: 520)
        }
        .frame(minWidth: 920, minHeight: 680)
    }

    private var headerSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            Text("NativeView WebView Showcase")
                .font(.title2.bold())
            Text("macOS SwiftUI over AppleWebViewHost (WKWebView) and NvWebViewHostView")
                .font(.caption)
                .foregroundStyle(.secondary)
            HStack(spacing: 8) {
                statusBadge(
                    title: controller.sessionId == 0 ? "No Session" : "Session #\(controller.sessionId)",
                    tint: controller.sessionId == 0 ? .secondary : .green
                )
                statusBadge(title: controller.lastOperation, tint: .blue)
            }
            if let error = controller.lastError {
                Text(error)
                    .font(.caption.monospaced())
                    .foregroundStyle(.red)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.red.opacity(0.1), in: RoundedRectangle(cornerRadius: 6))
            }
        }
    }

    private var capabilitiesSection: some View {
        GroupBox("Capabilities") {
            VStack(alignment: .leading, spacing: 8) {
                if let caps = controller.capabilities {
                    LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                        capPill("supported", caps.supported)
                        capPill("loadHtml", caps.supportsLoadHtml)
                        capPill("evaluateScript", caps.supportsEvaluateScript)
                        capPill("postMessage", caps.supportsPostMessage)
                        capPill("historyQuery", caps.supportsHistoryQuery)
                    }
                } else {
                    Text("Not queried").foregroundStyle(.secondary).font(.caption)
                }
                Button("Query Capabilities") { controller.queryCapabilities() }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
            .padding(4)
        }
    }

    private var sessionSection: some View {
        GroupBox("Session & Local HTML") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 8) {
                    Button("Create Session") { controller.createSession(initialUrl: "") }
                        .buttonStyle(.borderedProminent)
                    Button("Close Session") { controller.closeSession() }
                        .buttonStyle(.bordered)
                        .disabled(controller.sessionId == 0)
                    Button("Refresh State") { controller.refreshNavigationState() }
                        .buttonStyle(.bordered)
                        .disabled(controller.sessionId == 0)
                }
                HStack(spacing: 8) {
                    Button("Load Interactive HTML") { controller.loadDemoHtml(secondary: false) }
                        .buttonStyle(.bordered)
                    Button("Load Page 2 (Local)") { controller.loadDemoHtml(secondary: true) }
                        .buttonStyle(.bordered)
                }
                Toggle("Allow Back/Forward", isOn: Binding(
                    get: { controller.allowsBackForward },
                    set: { controller.setAllowsBackForward($0) }
                ))
                .font(.caption)
                if let nav = controller.navigationState {
                    Text(verbatim: "progress=\(nav.progressBps)bps | back=\(nav.canGoBack) | fwd=\(nav.canGoForward) | loading=\(nav.isLoading) | attached=\(nav.attached)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.secondary)
                }
                if !controller.currentUrl.isEmpty {
                    Text("URL: \(controller.currentUrl)")
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                }
            }
            .padding(4)
        }
    }

    private var navigationSection: some View {
        GroupBox("Navigation & History") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    TextField("https:// or about:blank", text: $controller.urlInput)
                        .textFieldStyle(.roundedBorder)
                    Button("Navigate") { controller.navigate() }
                        .buttonStyle(.borderedProminent)
                }
                HStack(spacing: 6) {
                    ForEach(NavigationPreset.all) { preset in
                        Button(preset.label) {
                            controller.urlInput = preset.url
                            controller.navigate(preset.url)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }
                }
                HStack(spacing: 6) {
                    Button("Back") { controller.goBack() }
                    Button("Forward") { controller.goForward() }
                    Button("Reload") { controller.reload() }
                    Button("Stop") { controller.stopLoading() }
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
            .padding(4)
        }
    }

    private var bridgeSection: some View {
        GroupBox("JS Bridge & Script Evaluation") {
            VStack(alignment: .leading, spacing: 8) {
                HStack(spacing: 6) {
                    TextField("Message payload", text: $controller.messageInput)
                        .textFieldStyle(.roundedBorder)
                    Button("Post Message") { controller.postMessage() }
                        .buttonStyle(.bordered)
                }
                HStack(spacing: 6) {
                    TextField("JavaScript expression", text: $controller.scriptInput)
                        .textFieldStyle(.roundedBorder)
                    Button(controller.isEvaluating ? "Running..." : "Evaluate") {
                        controller.evaluateScript()
                    }
                    .buttonStyle(.bordered)
                    .disabled(controller.isEvaluating)
                }
                HStack(spacing: 12) {
                    Text("Posted: \(controller.postedMessageCount)")
                    Text("From JS: \(controller.receivedMessageCount)")
                }
                .font(.caption.monospaced())
                .foregroundStyle(.secondary)
                if let result = controller.lastEvalResult {
                    Text("Eval result: \(result)")
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                }
                if let msg = controller.lastPageMessage {
                    Text("Last JS message: \(msg)")
                        .font(.caption.monospaced())
                        .foregroundStyle(.teal)
                        .textSelection(.enabled)
                }
            }
            .padding(4)
        }
    }

    private var securityProbesSection: some View {
        GroupBox("URL Policy Rejection Probes") {
            VStack(alignment: .leading, spacing: 6) {
                Text("Blocked schemes and malformed URLs fail with InvalidArg without disturbing the active page.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                ForEach(SecurityProbe.allCases) { probe in
                    Button(probe.label) {
                        controller.runSecurityProbe(probe)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }
            .padding(4)
        }
    }

    private var liveStageSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("Embedded WKWebView Surface")
                    .font(.headline)
                Spacer()
                Text(controller.sessionId == 0 ? "Detached" : "Mounted session #\(controller.sessionId)")
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
            }
            ZStack {
                RoundedRectangle(cornerRadius: 10)
                    .fill(Color(nsColor: .windowBackgroundColor))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10)
                            .strokeBorder(Color.secondary.opacity(0.25), lineWidth: 1)
                    )
                if controller.sessionId != 0 {
                    WebViewSurfaceRepresentable(
                        registry: controller.registryRef,
                        sessionId: controller.sessionId,
                        scrollable: controller.scrollable,
                        cornerRadius: 10
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 10))
                } else {
                    VStack(spacing: 8) {
                        Text("No Active WebView Session")
                            .font(.headline)
                        Text("Create a session and load local HTML to mount WKWebView.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .frame(minHeight: 340, maxHeight: .infinity)
        }
        .padding(14)
    }

    private var eventLogSection: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Text("Live Wire-Decoded Event Log (\(controller.events.count))")
                    .font(.headline)
                Spacer()
                Button("Clear") { controller.clearEvents() }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
            }
            List(controller.events) { entry in
                HStack(alignment: .top, spacing: 8) {
                    Text(entry.kind.rawValue)
                        .font(.caption2.monospaced().bold())
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(badgeColor(for: entry.kind).opacity(0.18), in: Capsule())
                        .foregroundStyle(badgeColor(for: entry.kind))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(entry.summary).font(.caption.bold())
                        Text(entry.detail)
                            .font(.caption.monospaced())
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
            }
            .listStyle(.inset)
        }
        .padding(14)
        .frame(minHeight: 190, maxHeight: 240)
    }

    private func statusBadge(title: String, tint: Color) -> some View {
        Text(title)
            .font(.caption.monospaced())
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(tint.opacity(0.15), in: Capsule())
            .foregroundStyle(tint)
    }

    private func capPill(_ name: String, _ enabled: Bool) -> some View {
        HStack {
            Circle()
                .fill(enabled ? Color.green : Color.secondary)
                .frame(width: 7, height: 7)
            Text(name).font(.caption.monospaced())
            Spacer()
        }
    }

    private func badgeColor(for kind: LogEventKind) -> Color {
        switch kind {
        case .loadStart: return .blue
        case .loadEnd: return .green
        case .error, .rejected: return .red
        case .message: return .teal
        case .control: return .secondary
        }
    }
}

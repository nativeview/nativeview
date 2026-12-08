import Foundation

/// Safe navigation URL preset available in the showcase toolbar.
public struct NavigationPreset: Identifiable, Equatable, Sendable {
    public let id: String
    public let label: String
    public let url: String
    public let summary: String

    public init(id: String, label: String, url: String, summary: String) {
        self.id = id
        self.label = label
        self.url = url
        self.summary = summary
    }

    public static let all: [NavigationPreset] = [
        NavigationPreset(
            id: "about-blank",
            label: "about:blank",
            url: "about:blank",
            summary: "Offline built-in blank document accepted by every host."
        ),
        NavigationPreset(
            id: "nativeview-docs",
            label: "nativeview.org",
            url: "https://nativeview.org/docs",
            summary: "Safe HTTPS URL allowed by single-source URL policy."
        ),
        NavigationPreset(
            id: "example-com",
            label: "example.com",
            url: "https://example.com",
            summary: "Minimal external HTTPS page for live navigation checks."
        ),
    ]
}

/// Security and URL-policy rejection probes that must fail with `InvalidArg` without
/// disturbing the active WebView session or currently loaded page.
public enum SecurityProbe: String, CaseIterable, Identifiable, Sendable {
    case javascriptScheme
    case fileScheme
    case embeddedNul
    case controlChars
    case missingAuthority

    public var id: String { rawValue }

    public var label: String {
        switch self {
        case .javascriptScheme: return "javascript:alert(1)"
        case .fileScheme: return "file:///etc/passwd"
        case .embeddedNul: return "Embedded NUL byte"
        case .controlChars: return "CRLF injection"
        case .missingAuthority: return "Empty authority (https:///)"
        }
    }

    public var candidateUrl: String {
        switch self {
        case .javascriptScheme: return "javascript:alert(1)"
        case .fileScheme: return "file:///etc/passwd"
        case .embeddedNul: return "https://example.com/\0bad"
        case .controlChars: return "https://example.com/\r\nX-Injected: 1"
        case .missingAuthority: return "https:///missing-host"
        }
    }
}

/// Offline inline HTML documents and default bridge payloads requiring zero network access.
public enum DemoDocuments {
    public static let defaultBaseUrl = "https://nativeview.org/sandbox"
    #if os(iOS)
    public static let defaultMessage = "ping:ios-swiftui"
    #else
    public static let defaultMessage = "ping:macos-swiftui"
    #endif
    public static let defaultScript = "document.title"

    /// Interactive local HTML page with a JS -> native `postMessage` bridge button and
    /// a `window` `message` listener displaying messages posted from native Swift.
    public static let interactiveHtml: String = """
    <!doctype html>
    <html lang="en">
    <head>
      <meta charset="utf-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <title>NativeView WebView Showcase</title>
      <style>
        :root { color-scheme: dark; }
        body {
          margin: 0; padding: 16px; font-family: -apple-system, BlinkMacSystemFont, sans-serif;
          background: #0f172a; color: #e2e8f0; line-height: 1.5;
        }
        .card {
          background: #1e293b; border: 1px solid #334155; border-radius: 10px;
          padding: 14px; margin-bottom: 12px;
        }
        .actions { display: flex; flex-wrap: wrap; gap: 8px; }
        h1 { font-size: 17px; margin: 0 0 6px; color: #f8fafc; }
        p { margin: 0 0 10px; color: #94a3b8; font-size: 13px; }
        button {
          background: #2563eb; color: #ffffff; border: 0; border-radius: 7px;
          padding: 8px 12px; font-size: 13px; font-weight: 600; cursor: pointer;
        }
        button:hover { background: #1d4ed8; }
        button.secondary { background: #334155; }
        pre {
          background: #020617; color: #38bdf8; padding: 10px; border-radius: 6px;
          font-size: 12px; overflow-x: auto; margin: 8px 0 0;
        }
      </style>
    </head>
    <body>
      <div class="card">
        <h1>NativeView Local WKWebView Demo</h1>
        <p>Loaded offline via <code>loadHtml</code>. Zero external network requests required.</p>
        <div class="actions">
          <button id="send-btn" onclick="sendNativePing()">Send JS &rarr; Native Message</button>
          <button class="secondary" onclick="pushLocalState()">Push History Step</button>
        </div>
      </div>
      <div class="card">
        <strong>Last Native &rarr; JS Message</strong>
        <pre id="inbox">(waiting for postMessage from Swift)</pre>
      </div>
      <script>
        window.__nvSeq = 0;
        window.__nvLastMessage = '';
        function sendNativePing() {
          window.__nvSeq += 1;
          const payload = 'js-ping #' + window.__nvSeq + ' from ' + document.title;
          if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nv) {
            window.webkit.messageHandlers.nv.postMessage(payload);
          }
        }
        function pushLocalState() {
          window.__nvSeq += 1;
          try {
            history.pushState({ step: window.__nvSeq }, '', '/sandbox/step-' + window.__nvSeq);
          } catch (_) {}
        }
        window.addEventListener('message', function(ev) {
          window.__nvLastMessage = String(ev.data);
          const el = document.getElementById('inbox');
          if (el) el.textContent = window.__nvLastMessage;
        });
      </script>
    </body>
    </html>
    """

    /// Secondary offline HTML page for testing back/forward navigation history locally.
    public static let secondaryHtml: String = """
    <!doctype html>
    <html lang="en">
    <head>
      <meta charset="utf-8" />
      <meta name="viewport" content="width=device-width, initial-scale=1" />
      <title>NativeView Secondary Page</title>
      <style>
        body {
          margin: 0; padding: 20px; font-family: -apple-system, BlinkMacSystemFont, sans-serif;
          background: #111827; color: #f1f5f9;
        }
        h1 { font-size: 18px; margin: 0 0 8px; }
        p { color: #94a3b8; font-size: 13px; }
      </style>
    </head>
    <body>
      <h1>Secondary Local Document</h1>
      <p>Use Go Back and Go Forward in the toolbar to test WKWebView history navigation.</p>
    </body>
    </html>
    """
}

/// Safe URL presets, security rejection probes, and offline HTML fixtures for the WebView showcase.
library;

/// Selectable safe navigation URL preset.
final class NavigationPreset {
  const NavigationPreset({
    required this.keyName,
    required this.label,
    required this.url,
    required this.summary,
  });

  final String keyName;
  final String label;
  final String url;
  final String summary;

  static const List<NavigationPreset> all = <NavigationPreset>[
    NavigationPreset(
      keyName: 'preset-about',
      label: 'about:blank',
      url: 'about:blank',
      summary: 'Offline blank document accepted by every host.',
    ),
    NavigationPreset(
      keyName: 'preset-docs',
      label: 'nativeview.org',
      url: 'https://nativeview.org/docs',
      summary: 'Safe HTTPS URL allowed by single-source URL policy.',
    ),
    NavigationPreset(
      keyName: 'preset-example',
      label: 'example.com',
      url: 'https://example.com',
      summary: 'Minimal HTTPS target for navigation checks.',
    ),
  ];
}

/// Security/policy rejection probe expected to fail with `ModStatus.invalidArg` (`-4`).
enum SecurityProbe {
  javascriptScheme(
    keyName: 'probe-javascript',
    label: 'javascript:alert(1)',
    url: 'javascript:alert(1)',
  ),
  fileScheme(
    keyName: 'probe-file',
    label: 'file:///etc/passwd',
    url: 'file:///etc/passwd',
  ),
  embeddedNul(
    keyName: 'probe-nul',
    label: 'Embedded NUL byte',
    url: 'https://example.com/\x00bad',
  ),
  controlChars(
    keyName: 'probe-crlf',
    label: 'CRLF injection',
    url: 'https://example.com/\r\nX-Injected: 1',
  ),
  missingAuthority(
    keyName: 'probe-empty-authority',
    label: 'Empty authority (https:///)',
    url: 'https:///missing-host',
  );

  const SecurityProbe({
    required this.keyName,
    required this.label,
    required this.url,
  });

  final String keyName;
  final String label;
  final String url;
}

/// Offline HTML documents and default bridge payloads requiring zero network access.
abstract final class DemoHtml {
  static const String defaultBaseUrl = 'https://nativeview.org/sandbox';
  static const String secondaryBaseUrl = 'https://nativeview.org/sandbox/secondary';
  static const String defaultMessage = 'ping:flutter-showcase';
  static const String defaultScript = 'document.title';
  static const String interactiveTitle = 'NativeView Flutter WebView Demo';
  static const String secondaryTitle = 'NativeView Secondary Page';

  static const String interactiveDocument = '''
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>$interactiveTitle</title>
  <style>
    body { margin: 0; padding: 20px; font-family: -apple-system, BlinkMacSystemFont, sans-serif; background: #0f172a; color: #e2e8f0; }
    .card { background: #1e293b; border: 1px solid #334155; border-radius: 10px; padding: 14px; margin-bottom: 12px; }
    button { background: #2563eb; color: #fff; border: 0; border-radius: 7px; padding: 8px 14px; font-weight: 600; cursor: pointer; }
    pre { background: #020617; color: #38bdf8; padding: 10px; border-radius: 6px; }
  </style>
</head>
<body>
  <div class="card">
    <h2>$interactiveTitle</h2>
    <p>Loaded offline via loadHtml. Tap below to emit a JS &rarr; Native message.</p>
    <button onclick="sendPing()">Send JS &rarr; Native Message</button>
  </div>
  <div class="card">
    <strong>Last Native &rarr; JS Message</strong>
    <pre id="inbox">(waiting for postMessage)</pre>
  </div>
  <script>
    window.__nvSeq = 0;
    window.__nvLastMessage = '';
    function sendPing() {
      window.__nvSeq += 1;
      const msg = 'js-ping #' + window.__nvSeq;
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.nv) {
        window.webkit.messageHandlers.nv.postMessage(msg);
      } else if (window.nv && typeof window.nv.postMessage === 'function') {
        window.nv.postMessage(msg);
      }
    }
    window.addEventListener('message', function(ev) {
      window.__nvLastMessage = String(ev.data);
      const el = document.getElementById('inbox');
      if (el) el.textContent = window.__nvLastMessage;
    });
  </script>
</body>
</html>
''';

  static const String secondaryDocument = '''
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <title>$secondaryTitle</title>
</head>
<body style="font-family:sans-serif;background:#111827;color:#f1f5f9;padding:20px;">
  <h2>$secondaryTitle</h2>
  <p>Secondary offline document for verifying back/forward navigation.</p>
</body>
</html>
''';
}

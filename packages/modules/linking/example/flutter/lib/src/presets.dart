/// URL presets and [NvDeepLinkPolicy] rejection probes for the Flutter linking showcase.
library;

import 'package:nativeview_linking_dart/web.dart';

/// Selectable URL scenario exercising `canOpenUrl` and `openUrl`.
final class UrlPreset {
  const UrlPreset({
    required this.keyName,
    required this.label,
    required this.url,
    required this.summary,
  });

  final String keyName;
  final String label;
  final String url;
  final String summary;

  static const List<UrlPreset> all = <UrlPreset>[
    UrlPreset(
      keyName: 'preset-https',
      label: 'Docs (https)',
      url: 'https://nativeview.org/docs',
      summary: 'External HTTPS URL allowed on every platform.',
    ),
    UrlPreset(
      keyName: 'preset-mailto',
      label: 'Support (mailto)',
      url: 'mailto:hello@nativeview.org',
      summary: 'External mailto: link handled by the system mail client.',
    ),
    UrlPreset(
      keyName: 'preset-custom',
      label: 'Custom (nvdemo://)',
      url: 'nvdemo://workspace/item/42?tab=details',
      summary: 'Custom application scheme for native host routing.',
    ),
    UrlPreset(
      keyName: 'preset-app-link',
      label: 'Deep Link (nv://)',
      url: 'nv://inbox/welcome-42',
      summary: 'App-internal deep link scheme for inbound queue delivery.',
    ),
  ];
}

/// Policy validation rejection probes exercising [NvDeepLinkPolicy] and `validateLinkingUrl`.
enum LinkingValidationProbe {
  blockedJavascript('probe-javascript', 'Blocked: javascript:'),
  blockedFile('probe-file', 'Blocked: file://'),
  blockedData('probe-data', 'Blocked: data:'),
  oversizeUrl('probe-oversize', 'Oversize (> maxUrlBytes)'),
  embeddedNul('probe-nul', 'Embedded NUL Byte'),
  controlByte('probe-control', 'ASCII Control Byte'),
  interiorSpace('probe-space', 'Interior Whitespace'),
  missingScheme('probe-missing-scheme', 'Missing Scheme'),
  backslashPath('probe-backslash', 'Backslash Path');

  const LinkingValidationProbe(this.keyName, this.label);

  final String keyName;
  final String label;

  /// Builds the exact invalid or disallowed URL string for this probe.
  String buildUrl() {
    switch (this) {
      case LinkingValidationProbe.blockedJavascript:
        return 'javascript:alert(1)';
      case LinkingValidationProbe.blockedFile:
        return 'file:///etc/passwd';
      case LinkingValidationProbe.blockedData:
        return 'data:text/html,<script>alert(1)</script>';
      case LinkingValidationProbe.oversizeUrl:
        const prefix = 'https://example.com/';
        final fill = NvDeepLinkPolicy.maxUrlBytes - prefix.length + 1;
        return '$prefix${'a' * (fill > 0 ? fill : 1)}';
      case LinkingValidationProbe.embeddedNul:
        return 'https://example.com/a\u0000b';
      case LinkingValidationProbe.controlByte:
        return 'https://example.com/tab\there';
      case LinkingValidationProbe.interiorSpace:
        return 'https://example.com/has space';
      case LinkingValidationProbe.missingScheme:
        return 'relative/path/without-scheme';
      case LinkingValidationProbe.backslashPath:
        return r'nvdemo://host\unc';
    }
  }
}

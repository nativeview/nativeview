/// Shared status enums, log entry model, and error formatter for the Flutter WebView showcase.
library;

import 'package:nativeview_host/nativeview_host.dart';

/// Active WebView backend mode selectable in the showcase UI.
enum WebViewBackendMode {
  inMemory('In-Memory'),
  nativeChannel('Native Plugin');

  const WebViewBackendMode(this.label);
  final String label;
}

/// Category for entries recorded in the live event log.
enum LogEventKind {
  loadStart('loadStart'),
  loadEnd('loadEnd'),
  error('error'),
  message('message'),
  control('control'),
  rejected('rejected');

  const LogEventKind(this.label);
  final String label;
}

/// One push event or control-plane action shown in the showcase event log.
final class LogEventEntry {
  const LogEventEntry({
    required this.id,
    required this.kind,
    required this.summary,
    required this.detail,
  });

  final int id;
  final LogEventKind kind;
  final String summary;
  final String detail;
}

/// Formats `DirectException` and generic errors with exact status codes.
String formatWebViewError(Object error) {
  if (error is DirectException) {
    final name = switch (error.statusCode) {
      final c when c == ModStatus.invalidArg.code => 'InvalidArg',
      final c when c == ModStatus.unsupported.code => 'Unsupported',
      final c when c == ModStatus.permissionDenied.code => 'PermissionDenied',
      final c when c == ModStatus.notFound.code => 'NotFound',
      final c when c == ModStatus.cancelled.code => 'Cancelled',
      final c when c == ModStatus.internalError.code => 'InternalError',
      final c when c == ModStatus.codec.code => 'Codec',
      _ => 'DirectException',
    };
    return 'Error (${error.statusCode}, $name): ${error.message}';
  }
  return 'Error: $error';
}

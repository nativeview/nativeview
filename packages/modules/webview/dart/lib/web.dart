/// Pure-Dart web-safe WebView types, URL/message policy, table metadata, platform backend
/// contracts, and deterministic in-memory backend (zero `dart:ffi`, zero `dart:io`).
library;

export 'src/in_memory_backend.dart';
export 'src/nv_webview_policy.generated.dart';
export 'src/nv_webview_tables.generated.dart';
export 'src/platform_backend.dart';
export 'src/url_policy.dart';
export 'src/webview_hybrid_types.generated.dart';

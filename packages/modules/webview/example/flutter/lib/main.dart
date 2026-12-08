import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/cards.dart';
export 'src/controller.dart';
export 'src/presets.dart';
export 'src/screen.dart';
export 'src/stage.dart';
export 'src/types.dart';

void main() {
  runApp(const WebViewShowcaseApp());
}

/// Standalone Flutter showcase exercising `nativeview_webview_flutter` and
/// `nativeview_webview_dart`.
class WebViewShowcaseApp extends StatefulWidget {
  const WebViewShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller (used by widget tests to inject a deterministic backend).
  final WebViewShowcaseController? controller;

  @override
  State<WebViewShowcaseApp> createState() => _WebViewShowcaseAppState();
}

class _WebViewShowcaseAppState extends State<WebViewShowcaseApp> {
  WebViewShowcaseController? _ownedController;

  WebViewShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= WebViewShowcaseController());

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView WebView Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF2563EB),
        useMaterial3: true,
      ),
      home: WebViewShowcaseScreen(controller: _effectiveController),
    );
  }
}

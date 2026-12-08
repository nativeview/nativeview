import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/controller.dart';
export 'src/presets.dart';
export 'src/screen.dart';

void main() {
  runApp(const ClipboardShowcaseApp());
}

/// Standalone Flutter showcase application exercising `nativeview_clipboard_flutter` and
/// `nativeview_clipboard_dart`.
class ClipboardShowcaseApp extends StatefulWidget {
  const ClipboardShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller (used by widget tests to inject [InMemoryClipboardAdapter]).
  final ClipboardShowcaseController? controller;

  @override
  State<ClipboardShowcaseApp> createState() => _ClipboardShowcaseAppState();
}

class _ClipboardShowcaseAppState extends State<ClipboardShowcaseApp> {
  ClipboardShowcaseController? _ownedController;

  ClipboardShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= ClipboardShowcaseController());

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Clipboard Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF2563EB),
        useMaterial3: true,
      ),
      home: ClipboardShowcaseScreen(controller: _effectiveController),
    );
  }
}

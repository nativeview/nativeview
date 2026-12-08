import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/controller.dart';
export 'src/screen.dart';

void main() {
  runApp(const CameraShowcaseApp());
}

/// Standalone web-safe Flutter showcase exercising `nativeview_camera_flutter` (`web.dart`).
class CameraShowcaseApp extends StatefulWidget {
  const CameraShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller (used by widget tests).
  final CameraShowcaseController? controller;

  @override
  State<CameraShowcaseApp> createState() => _CameraShowcaseAppState();
}

class _CameraShowcaseAppState extends State<CameraShowcaseApp> {
  CameraShowcaseController? _ownedController;

  CameraShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= CameraShowcaseController());

  @override
  void didUpdateWidget(covariant CameraShowcaseApp oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller == null && widget.controller != null) {
      _ownedController?.dispose();
      _ownedController = null;
    }
  }

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Camera Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF0284C7),
        useMaterial3: true,
      ),
      home: CameraShowcaseScreen(controller: _effectiveController),
    );
  }
}

import 'package:flutter/material.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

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

class _CameraShowcaseAppState extends State<CameraShowcaseApp>
    with OwnedControllerState<CameraShowcaseApp, CameraShowcaseController> {
  @override
  CameraShowcaseController? get widgetController => widget.controller;

  @override
  CameraShowcaseController createController() => CameraShowcaseController();

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Camera Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF0284C7),
        useMaterial3: true,
      ),
      home: CameraShowcaseScreen(controller: controller),
    );
  }
}

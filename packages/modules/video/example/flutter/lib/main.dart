import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/controller.dart';
export 'src/presets.dart';
export 'src/screen.dart';

void main() {
  runApp(const VideoShowcaseApp());
}

/// Standalone Flutter showcase exercising `nativeview_video_flutter` (`web.dart`).
class VideoShowcaseApp extends StatefulWidget {
  const VideoShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller (used by widget tests).
  final VideoShowcaseController? controller;

  @override
  State<VideoShowcaseApp> createState() => _VideoShowcaseAppState();
}

class _VideoShowcaseAppState extends State<VideoShowcaseApp> {
  VideoShowcaseController? _ownedController;

  VideoShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= VideoShowcaseController());

  @override
  void didUpdateWidget(covariant VideoShowcaseApp oldWidget) {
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
      title: 'NativeView Video Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF0F766E),
        useMaterial3: true,
      ),
      home: VideoShowcaseScreen(controller: _effectiveController),
    );
  }
}

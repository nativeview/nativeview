import 'package:flutter/material.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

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

class _VideoShowcaseAppState extends State<VideoShowcaseApp>
    with OwnedControllerState<VideoShowcaseApp, VideoShowcaseController> {
  @override
  VideoShowcaseController? get widgetController => widget.controller;

  @override
  VideoShowcaseController createController() => VideoShowcaseController();

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Video Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF0F766E),
        useMaterial3: true,
      ),
      home: VideoShowcaseScreen(controller: controller),
    );
  }
}

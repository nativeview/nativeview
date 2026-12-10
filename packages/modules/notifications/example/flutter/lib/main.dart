import 'package:flutter/material.dart';

import 'controller.dart';
import 'screen.dart';

export 'controller.dart';
export 'presets.dart';
export 'screen.dart';

void main() {
  runApp(const NotificationsShowcaseApp());
}

/// Flutter showcase for `nativeview_notifications_flutter`.
class NotificationsShowcaseApp extends StatefulWidget {
  const NotificationsShowcaseApp({super.key, this.controller});

  /// Optional caller-owned controller (widget tests inject mocked channels through it).
  final NotificationsShowcaseController? controller;

  @override
  State<NotificationsShowcaseApp> createState() => _NotificationsShowcaseAppState();
}

class _NotificationsShowcaseAppState extends State<NotificationsShowcaseApp> {
  NotificationsShowcaseController? _owned;

  NotificationsShowcaseController get _controller =>
      widget.controller ?? (_owned ??= NotificationsShowcaseController());

  @override
  void dispose() {
    _owned?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => MaterialApp(
        title: 'NativeView Notifications',
        theme: ThemeData(colorSchemeSeed: const Color(0xFF2563EB), useMaterial3: true),
        home: NotificationsShowcaseScreen(controller: _controller),
      );
}

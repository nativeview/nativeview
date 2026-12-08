import 'package:flutter/material.dart';

import 'controller.dart';
import 'screen.dart';

export 'controller.dart';
export 'screen.dart';

void main() {
  runApp(const NotificationsShowcaseApp());
}

/// Standalone Flutter showcase application exercising `nativeview_notifications_flutter` and
/// `nativeview_notifications_dart`.
class NotificationsShowcaseApp extends StatefulWidget {
  const NotificationsShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller (used by widget tests to inject a mock channel or adapter).
  final NotificationsShowcaseController? controller;

  @override
  State<NotificationsShowcaseApp> createState() => _NotificationsShowcaseAppState();
}

class _NotificationsShowcaseAppState extends State<NotificationsShowcaseApp> {
  NotificationsShowcaseController? _ownedController;

  NotificationsShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= NotificationsShowcaseController());

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Notifications Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF2563EB),
        useMaterial3: true,
      ),
      home: NotificationsShowcaseScreen(controller: _effectiveController),
    );
  }
}

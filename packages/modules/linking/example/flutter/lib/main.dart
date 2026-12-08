import 'package:flutter/material.dart';
import 'package:nativeview_linking_dart/web.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/adapter.dart';
export 'src/controller.dart';
export 'src/presets.dart';
export 'src/screen.dart';

void main() {
  runApp(const LinkingShowcaseApp());
}

/// Standalone Flutter showcase application exercising `nativeview_linking_dart`.
class LinkingShowcaseApp extends StatefulWidget {
  const LinkingShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller injected by widget tests.
  final LinkingShowcaseController? controller;

  @override
  State<LinkingShowcaseApp> createState() => _LinkingShowcaseAppState();
}

class _LinkingShowcaseAppState extends State<LinkingShowcaseApp> {
  LinkingShowcaseController? _ownedController;

  LinkingShowcaseController get _effectiveController {
    if (widget.controller != null) {
      return widget.controller!;
    }
    return _ownedController ??= LinkingShowcaseController(
      initialUrl: _resolveLaunchDeepLink(),
    );
  }

  String? _resolveLaunchDeepLink() {
    final route = WidgetsBinding.instance.platformDispatcher.defaultRouteName;
    if (route.isEmpty || route == '/') return null;
    return contractValidateLinkingUrl(route);
  }

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Linking Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF2563EB),
        useMaterial3: true,
      ),
      home: LinkingShowcaseScreen(controller: _effectiveController),
    );
  }
}

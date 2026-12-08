import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

export 'src/controller.dart';
export 'src/driver.dart';
export 'src/presets.dart';
export 'src/screen.dart';
export 'src/validation.dart';

void main() {
  runApp(const FilesystemShowcaseApp());
}

/// Standalone Flutter showcase application exercising `nativeview_filesystem_dart`.
class FilesystemShowcaseApp extends StatefulWidget {
  const FilesystemShowcaseApp({
    super.key,
    this.controller,
  });

  /// Optional caller-owned controller used by widget tests.
  final FilesystemShowcaseController? controller;

  @override
  State<FilesystemShowcaseApp> createState() => _FilesystemShowcaseAppState();
}

class _FilesystemShowcaseAppState extends State<FilesystemShowcaseApp> {
  FilesystemShowcaseController? _ownedController;

  FilesystemShowcaseController get _effectiveController =>
      widget.controller ?? (_ownedController ??= FilesystemShowcaseController());

  @override
  void dispose() {
    _ownedController?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Filesystem Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF0F766E),
        useMaterial3: true,
      ),
      home: FilesystemShowcaseScreen(controller: _effectiveController),
    );
  }
}

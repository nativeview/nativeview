import 'dart:io';

import 'package:flutter/material.dart';

import 'src/controller.dart';
import 'src/screen.dart';

void main() {
  final dylibPath = Platform.environment['NV_STORAGE_DYLIB'];
  runApp(StorageShowcaseApp(dylibPath: dylibPath));
}

/// Root Material application hosting the standalone `nativeview-storage` Flutter showcase.
class StorageShowcaseApp extends StatefulWidget {
  const StorageShowcaseApp({super.key, this.dylibPath, this.controller});

  final String? dylibPath;
  final StorageShowcaseController? controller;

  @override
  State<StorageShowcaseApp> createState() => _StorageShowcaseAppState();
}

class _StorageShowcaseAppState extends State<StorageShowcaseApp> {
  late final StorageShowcaseController _controller;
  late final bool _ownsController;

  @override
  void initState() {
    super.initState();
    if (widget.controller != null) {
      _controller = widget.controller!;
      _ownsController = false;
    } else {
      _controller = StorageShowcaseController.open(dylibPath: widget.dylibPath);
      _ownsController = true;
    }
  }

  @override
  void dispose() {
    if (_ownsController) {
      _controller.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Storage Showcase',
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        scaffoldBackgroundColor: const Color(0xFF020617),
      ),
      home: StorageShowcaseScreen(controller: _controller),
    );
  }
}

import 'dart:ffi' as ffi;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/libraries.dart';

export 'src/libraries.dart';

/// Runs the Gesture Lab (`nv_get_interface` in the app library) on `libnv_runtime`, painted by
/// [NvCanvasView]. Flutter forwards raw pointer, touch and trackpad samples; the app's Rust
/// recognizers do the rest.
void main() {
  runApp(const GestureLabApp());
}

class GestureLabApp extends StatelessWidget {
  const GestureLabApp({super.key});

  @override
  Widget build(BuildContext context) => const MaterialApp(
        title: 'NV Gesture Lab',
        debugShowCheckedModeBanner: false,
        home: GestureLabScreen(),
      );
}

class GestureLabScreen extends StatefulWidget {
  const GestureLabScreen({super.key});

  @override
  State<GestureLabScreen> createState() => _GestureLabScreenState();
}

class _GestureLabScreenState extends State<GestureLabScreen> {
  NvCanvasController? _controller;
  Object? _error;

  @override
  void initState() {
    super.initState();
    try {
      _controller = NvCanvasController.open(
        runtimeLibrary: runtimeLibraryPath(),
        app: ffi.DynamicLibrary.open(appLibraryPath()),
      );
    } on Object catch (e) {
      _error = e;
    }
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final c = _controller;
    return Scaffold(
      body: SafeArea(
        child: c == null
            ? Padding(
                padding: const EdgeInsets.all(24),
                child: Text('Could not load the Gesture Lab: $_error'),
              )
            : NvCanvasView(controller: c, autofocus: true),
      ),
    );
  }
}

import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/src/connection_bar.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Runs a compiled NV app (`nv_get_interface` cdylib) on `libnv_runtime`, rendered directly on
/// Flutter's Canvas by [NvCanvasView] (zero PlatformViews).
///
/// Build both libraries first from the repo root:
/// ```bash
/// cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink
/// ```
void main() {
  runApp(WidgetsApp(title: 'NV Canvas Host', color: const Color(0xFF0F172A),
      builder: (_, __) => const NvCanvasHostScreen()));
}

String _targetLibrary(String crate) {
  if (Platform.isMacOS) return '../../../target/debug/lib$crate.dylib';
  if (Platform.isWindows) return '..\\..\\..\\target\\debug\\$crate.dll';
  return '../../../target/debug/lib$crate.so';
}

class NvCanvasHostScreen extends StatefulWidget {
  const NvCanvasHostScreen({super.key});

  @override
  State<NvCanvasHostScreen> createState() => _NvCanvasHostScreenState();
}

class _NvCanvasHostScreenState extends State<NvCanvasHostScreen> {
  final _paths = (_targetLibrary('nv_runtime'), _targetLibrary('nativeview_example_kitchen_sink'));
  NvCanvasController? _controller;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load(_paths.$1, _paths.$2);
  }

  @override
  void dispose() {
    _controller?.dispose();
    super.dispose();
  }

  void _load(String runtime, String app) {
    try {
      final ctrl = _controller ??= NvCanvasController.open(runtimeLibrary: runtime);
      ctrl.attachApp(ffi.DynamicLibrary.open(app));
      _error = null;
    } on Object catch (e) {
      _error = e.toString();
    }
  }

  @override
  Widget build(BuildContext context) {
    final ctrl = _controller;
    return connectionPane(
      bar: ListenableBuilder(listenable: Listenable.merge([ctrl]), builder: (_, __) {
        final metrics = ctrl?.session.metrics();
        return ConnectionBar(
          initial: _paths, labels: const ('libnv_runtime', 'NV app (.dylib / .so / .dll)'),
          readOnly: (ctrl != null, false), connected: ctrl != null && _error == null,
          action: ctrl == null ? 'Load' : 'Re-attach', error: _error,
          onSubmit: (runtime, app) => setState(() => _load(runtime, app)),
          status: metrics == null ? 'Build libnv_runtime and an NV app, then press Load.'
              : 'Frame ${metrics.frameId} · ${metrics.liveNodes} nodes',
        );
      }),
      canvas: ctrl == null ? const SizedBox() : NvCanvasView(controller: ctrl, backgroundColor: const Color(0xFF0F172A)),
    );
  }
}

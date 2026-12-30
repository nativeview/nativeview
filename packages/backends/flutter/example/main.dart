import 'dart:ffi' as ffi;
import 'dart:io' show Platform;

import 'package:material_ui/material_ui.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Runs a compiled NV app (`nv_get_interface` cdylib) on `libnv_runtime`, rendered directly on
/// Flutter's Canvas by [NvCanvasView] (zero PlatformViews).
///
/// Build both libraries first from the repo root:
/// ```bash
/// cargo build -p nativeview-runtime-cdylib -p nativeview-example-kitchen-sink
/// ```
void main() {
  runApp(const NvCanvasExampleApp());
}

String _targetLibrary(String crate) {
  if (Platform.isMacOS) return '../../../target/debug/lib$crate.dylib';
  if (Platform.isWindows) return '..\\..\\..\\target\\debug\\$crate.dll';
  return '../../../target/debug/lib$crate.so';
}

class NvCanvasExampleApp extends StatelessWidget {
  const NvCanvasExampleApp({super.key});

  @override
  Widget build(BuildContext context) => MaterialApp(
        title: 'NV Canvas Host',
        theme: ThemeData.dark(useMaterial3: true),
        home: const NvCanvasHostScreen(),
      );
}

class NvCanvasHostScreen extends StatefulWidget {
  const NvCanvasHostScreen({super.key});

  @override
  State<NvCanvasHostScreen> createState() => _NvCanvasHostScreenState();
}

class _NvCanvasHostScreenState extends State<NvCanvasHostScreen> {
  final TextEditingController _runtimePath = TextEditingController(text: _targetLibrary('nv_runtime'));
  final TextEditingController _appPath = TextEditingController(text: _targetLibrary('nativeview_example_kitchen_sink'));
  NvCanvasController? _controller;
  String? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void dispose() {
    _controller?.dispose();
    _runtimePath.dispose();
    _appPath.dispose();
    super.dispose();
  }

  void _refresh() {
    if (mounted) {
      setState(() {});
    }
  }

  /// Opens the runtime once, then (re)attaches the app library.
  void _load() {
    try {
      final ctrl = _controller ??= NvCanvasController.open(runtimeLibrary: _runtimePath.text.trim())
        ..addListener(_refresh);
      ctrl.attachApp(ffi.DynamicLibrary.open(_appPath.text.trim()));
      setState(() => _error = null);
    } on Object catch (e) {
      setState(() => _error = e.toString());
    }
  }

  @override
  Widget build(BuildContext context) {
    final ctrl = _controller;
    final metrics = ctrl == null || ctrl.isDisposed ? null : ctrl.session.metrics();
    return Scaffold(
      backgroundColor: const Color(0xFF020617),
      appBar: AppBar(title: const Text('NV Canvas Host'), backgroundColor: const Color(0xFF0F172A)),
      body: Column(
        children: [
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 12),
            color: const Color(0xFF1E293B),
            child: Row(
              children: [
                Expanded(child: _pathField(_runtimePath, 'libnv_runtime', enabled: ctrl == null)),
                const SizedBox(width: 12),
                Expanded(child: _pathField(_appPath, 'NV app (.dylib / .so / .dll)')),
                const SizedBox(width: 12),
                FilledButton.icon(
                  onPressed: _load,
                  icon: const Icon(Icons.play_arrow, size: 18),
                  label: Text(ctrl == null ? 'Load' : 'Re-attach'),
                ),
                const SizedBox(width: 16),
                if (metrics != null)
                  Text('Frame ${metrics.frameId} • ${metrics.liveNodes} nodes',
                      style: const TextStyle(color: Color(0xFF38BDF8), fontSize: 13)),
              ],
            ),
          ),
          if (_error != null)
            Container(
              width: double.infinity,
              padding: const EdgeInsets.all(12),
              color: const Color(0xFF7F1D1D),
              child: Text(_error!, style: const TextStyle(color: Colors.white, fontSize: 12)),
            ),
          Expanded(
            child: ctrl != null
                ? NvCanvasView(controller: ctrl, backgroundColor: const Color(0xFF0F172A))
                : const Center(child: Text('Build libnv_runtime and an NV app, then press Load.')),
          ),
        ],
      ),
    );
  }

  Widget _pathField(TextEditingController controller, String label, {bool enabled = true}) => TextField(
        controller: controller,
        enabled: enabled,
        decoration: InputDecoration(labelText: label, border: const OutlineInputBorder(), isDense: true),
        onSubmitted: (_) => _load(),
      );
}

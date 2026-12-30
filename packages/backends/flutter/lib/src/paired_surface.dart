/// Live-pairing surface: pairs a [NvCanvasController] with an `nv dev` server (`nv://pair?…`)
/// through `libnv_runtime`'s built-in pair client and renders the mirrored app with
/// [NvCanvasView]; input flows back through the same runtime.
library;

import 'package:flutter/widgets.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart' show NvDisplayCornerRadiiData;

import 'canvas_controller.dart';
import 'canvas_view.dart';
import 'connection_bar.dart';
import 'scene_painter.dart';
import 'table_overlay.dart';

class NvPairedSurface extends StatefulWidget {
  const NvPairedSurface({super.key, required this.controller, this.initialUri = 'nv://pair?host=127.0.0.1&ws=8092', this.initialToken = '', this.backgroundColor, this.painter, this.tablePainters, this.layerPainters, this.overlays, this.displayCornerRadii})
      : assert(painter == null || (tablePainters == null && layerPainters == null), 'Pass either painter or tablePainters/layerPainters, not both.');

  final NvCanvasController controller;
  final String initialUri;
  final String initialToken;
  final Color? backgroundColor;
  final NvScenePainter? painter;
  final List<NvTablePainter>? tablePainters;
  final List<NvTableLayerPainter>? layerPainters;
  final List<NvTableOverlay<NvOverlayNodeSnapshot>>? overlays;
  final NvDisplayCornerRadiiData? displayCornerRadii;

  @override
  State<NvPairedSurface> createState() => _NvPairedSurfaceState();
}

class _NvPairedSurfaceState extends State<NvPairedSurface> {
  String? _error;

  void _toggle(String uri, String token) {
    final c = widget.controller;
    if (c.isDisposed) return;
    try {
      c.isPairConnected ? c.unpair() : c.pair(uri, token: token);
      setState(() => _error = null);
    } on RuntimeException catch (e) {
      setState(() => _error = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    return connectionPane(
      bar: ListenableBuilder(listenable: c, builder: (context, _) {
        final connected = !c.isDisposed && c.isPairConnected;
        final metrics = connected ? c.session.metrics() : null;
        return ConnectionBar(
          initial: (widget.initialUri, widget.initialToken), labels: const ('Pair URI', 'Token'),
          readOnly: (connected, connected), obscureSecond: true, connected: connected,
          action: connected ? 'Disconnect' : 'Pair', onSubmit: _toggle, error: _error,
          status: metrics == null ? 'Not paired' : 'Paired · frame ${metrics.frameId} · ${metrics.liveNodes} nodes · '
              '${(metrics.wireBytesRx / 1024).toStringAsFixed(1)} KiB received',
        );
      }),
      canvas: NvCanvasView(controller: c, backgroundColor: widget.backgroundColor, painter: widget.painter,
          tablePainters: widget.tablePainters, layerPainters: widget.layerPainters, overlays: widget.overlays,
          displayCornerRadii: widget.displayCornerRadii),
    );
  }
}

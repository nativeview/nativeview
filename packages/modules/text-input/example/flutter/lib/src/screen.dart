/// Interactive showcase screen mounting live [NvCanvasView] + [NvTextInputFlutterOverlay] and a
/// live [NvScenePainter] + [NvTextInputTablePainter] preview card.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';

import 'controller.dart';
import 'state.dart';

/// Main showcase screen for `nativeview_text_input_flutter`.
final class TextInputShowcaseScreen extends StatefulWidget {
  const TextInputShowcaseScreen({super.key});

  @override
  State<TextInputShowcaseScreen> createState() => _TextInputShowcaseScreenState();
}

final class _TextInputShowcaseScreenState extends State<TextInputShowcaseScreen> {
  final TextInputShowcaseState _showcase = TextInputShowcaseState();
  late final ShowcaseCanvasController _controller;
  final NvTextInputTablePainter _overlayFallbackPainter = NvTextInputTablePainter();
  final NvTextInputTablePainter _previewPainter = NvTextInputTablePainter();
  late final NvScenePainter _previewScenePainter = NvScenePainter(
    tablePainters: <NvTablePainter>[_previewPainter],
    ownsTablePainters: false,
  );

  @override
  void initState() {
    super.initState();
    _controller = ShowcaseCanvasController(
      _showcase,
      onTelemetryChanged: () {
        if (mounted) setState(() {});
      },
    );
  }

  @override
  void dispose() {
    _previewScenePainter.dispose();
    _previewPainter.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _mutate(VoidCallback fn) {
    setState(() {
      fn();
      _controller.syncFromState();
    });
  }

  @override
  Widget build(BuildContext context) {
    final stageHeight = _showcase.effectiveMultiline ? 124.0 : 52.0;

    return Scaffold(
      appBar: AppBar(
        title: const Text('NativeView TextInput — Flutter Showcase'),
      ),
      body: SingleChildScrollView(
        padding: const EdgeInsets.all(16.0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Wrap(
              spacing: 8.0,
              runSpacing: 8.0,
              children: <Widget>[
                for (final preset in FieldPreset.values)
                  ChoiceChip(
                    label: Text(preset.label),
                    selected: _showcase.preset == preset,
                    onSelected: (_) => _mutate(() => _showcase.applyPreset(preset)),
                  ),
              ],
            ),
            const SizedBox(height: 12.0),
            Wrap(
              spacing: 8.0,
              runSpacing: 8.0,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                FilterChip(
                  label: const Text('Secure'),
                  selected: _showcase.secure,
                  onSelected: (v) => _mutate(() {
                    _showcase.secure = v;
                    _showcase.inputKind = v ? NvInputKind.password : NvInputKind.text;
                  }),
                ),
                FilterChip(
                  label: const Text('Multiline'),
                  selected: _showcase.multiline,
                  onSelected: (v) => _mutate(() => _showcase.multiline = v),
                ),
                FilterChip(
                  label: const Text('Read Only'),
                  selected: _showcase.readOnly,
                  onSelected: (v) => _mutate(() => _showcase.readOnly = v),
                ),
                FilterChip(
                  label: const Text('Styled Spans'),
                  selected: _showcase.enableSpans,
                  onSelected: (v) => _mutate(() => _showcase.enableSpans = v),
                ),
                OutlinedButton(
                  onPressed: () => _mutate(_showcase.resetValue),
                  child: const Text('Reset (value_gen++)'),
                ),
                OutlinedButton(
                  onPressed: () => _mutate(_showcase.clearValue),
                  child: const Text('Clear'),
                ),
              ],
            ),
            const SizedBox(height: 16.0),
            const Text(
              'Interactive NvCanvasView + NvTextInputFlutterOverlay',
              style: TextStyle(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 8.0),
            SizedBox(
              height: stageHeight,
              child: NvCanvasView(
                controller: _controller,
                tablePainters: <NvTablePainter>[_overlayFallbackPainter],
                overlays: const <NvTableOverlay<NvOverlayNodeSnapshot>>[
                  NvTextInputFlutterOverlay(),
                ],
              ),
            ),
            const SizedBox(height: 16.0),
            const Text(
              'Canvas Fallback Preview (NvScenePainter + NvTextInputTablePainter)',
              style: TextStyle(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 8.0),
            SizedBox(
              height: stageHeight,
              child: CustomPaint(
                painter: _PreviewScenePainter(
                  controller: _controller,
                  scenePainter: _previewScenePainter,
                ),
              ),
            ),
            const SizedBox(height: 16.0),
            Card(
              child: Padding(
                padding: const EdgeInsets.all(12.0),
                child: Text(
                  'Mode: ${_showcase.effectiveModeLabel} | '
                  'Changes: ${_showcase.changeCount} | '
                  'Submits: ${_showcase.submitCount} | '
                  'value_gen: ${_showcase.valueGen} | '
                  'Last submit: "${_showcase.lastSubmitted}"',
                  key: const Key('telemetry-summary'),
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

final class _PreviewScenePainter extends CustomPainter {
  _PreviewScenePainter({
    required this.controller,
    required this.scenePainter,
  }) : super(repaint: controller);

  final ShowcaseCanvasController controller;
  final NvScenePainter scenePainter;

  @override
  void paint(Canvas canvas, Size size) {
    controller.withTree(
      (tree) => scenePainter.paint(canvas, tree, Offset.zero, resources: controller.resources),
    );
  }

  @override
  bool shouldRepaint(covariant _PreviewScenePainter oldDelegate) =>
      !identical(oldDelegate.controller, controller) ||
      !identical(oldDelegate.scenePainter, scenePainter);
}

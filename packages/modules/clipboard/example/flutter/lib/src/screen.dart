import 'dart:async' show unawaited;

import 'package:flutter/material.dart';
import 'package:nativeview_clipboard_flutter/nativeview_clipboard_flutter.dart';

import 'controller.dart';
import 'presets.dart';

/// Interactive Flutter showcase screen exercising plain text, rich text, PNG, file lists,
/// format inspection, clear, and [NvClipboardPolicy] contract validation.
class ClipboardShowcaseScreen extends StatefulWidget {
  const ClipboardShowcaseScreen({
    super.key,
    required this.controller,
  });

  final ClipboardShowcaseController controller;

  @override
  State<ClipboardShowcaseScreen> createState() => _ClipboardShowcaseScreenState();
}

class _ClipboardShowcaseScreenState extends State<ClipboardShowcaseScreen> {
  final TextEditingController _plainController = TextEditingController(
    text: 'Hello, Native View! 🚀',
  );
  final TextEditingController _richPlainController = TextEditingController(
    text: 'NativeView Rich Summary',
  );
  final TextEditingController _richHtmlController = TextEditingController(
    text: '<strong>NativeView</strong> <em>Rich Summary</em>',
  );
  final TextEditingController _richRtfController = TextEditingController(
    text: r'{\rtf1\ansi NativeView Rich Summary}',
  );
  final TextEditingController _filesController = TextEditingController(
    text: '/tmp/hello world.txt\n/tmp/caf\u00e9/notes.md',
  );

  @override
  void initState() {
    super.initState();
    unawaited(widget.controller.probeFormats());
  }

  @override
  void dispose() {
    _plainController.dispose();
    _richPlainController.dispose();
    _richHtmlController.dispose();
    _richRtfController.dispose();
    _filesController.dispose();
    super.dispose();
  }

  Future<void> _writeDraftRich() {
    final plain = _richPlainController.text;
    final html = _richHtmlController.text;
    final rtf = _richRtfController.text;
    return widget.controller.writeRich(
      RichClipboardPayload(
        plainText: plain.isEmpty ? null : plain,
        html: html.isEmpty ? null : html,
        rtf: rtf.isEmpty ? null : rtf,
      ),
    );
  }

  Future<void> _writeDraftFiles() {
    final parsed = _filesController.text
        .split('\n')
        .map((line) => line.trim())
        .where((line) => line.isNotEmpty)
        .toList();
    return widget.controller.writeFiles(parsed);
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: widget.controller,
      builder: (context, _) {
        final ctrl = widget.controller;
        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView Clipboard Showcase'),
            actions: <Widget>[
              TextButton.icon(
                key: const Key('btn-probe-formats'),
                onPressed: () => unawaited(ctrl.probeFormats()),
                icon: const Icon(Icons.refresh),
                label: const Text('Probe'),
              ),
              TextButton.icon(
                key: const Key('btn-clear'),
                onPressed: ctrl.clear,
                icon: const Icon(Icons.delete_outline),
                label: const Text('Clear'),
              ),
            ],
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                _buildStatusCard(context, ctrl),
                const SizedBox(height: 12),
                _buildFormatsCard(context, ctrl),
                const SizedBox(height: 12),
                _buildPlainTextCard(context, ctrl),
                const SizedBox(height: 12),
                _buildRichTextCard(context, ctrl),
                const SizedBox(height: 12),
                _buildPngCard(context, ctrl),
                const SizedBox(height: 12),
                _buildFilesCard(context, ctrl),
                const SizedBox(height: 12),
                _buildValidationCard(context, ctrl),
                const SizedBox(height: 12),
                _buildReadoutCard(context, ctrl),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildStatusCard(BuildContext context, ClipboardShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text(
                  'Last Operation: ${ctrl.lastOperation}',
                  key: const Key('status-last-op'),
                  style: Theme.of(context).textTheme.titleSmall,
                ),
                Text(
                  'Ops: ${ctrl.operationCount}',
                  key: const Key('status-op-count'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
            if (ctrl.lastError case final error?) ...<Widget>[
              const SizedBox(height: 8),
              Container(
                key: const Key('status-error-banner'),
                width: double.infinity,
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.errorContainer,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  error,
                  style: TextStyle(color: scheme.onErrorContainer),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildFormatsCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Format Presence', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                Chip(
                  key: const Key('chip-has-text'),
                  label: Text('hasText: ${ctrl.hasText ? 'Yes' : 'No'}'),
                ),
                for (final fmt in ClipboardFormat.values)
                  Chip(
                    key: Key('chip-fmt-${fmt.name}'),
                    label: Text(
                      '${clipboardFormatLabel(fmt)}: ${(ctrl.formats[fmt] ?? false) ? 'Yes' : 'No'}',
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildPlainTextCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Plain Text', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in kTextClipboardPresets)
                  OutlinedButton(
                    key: Key(preset.keyName),
                    onPressed: () {
                      _plainController.text = preset.text;
                      ctrl.writeText(preset.text);
                    },
                    child: Text(preset.label),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-plain-text'),
              controller: _plainController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'UTF-8 Plain Text',
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-write-text'),
                  onPressed: () => ctrl.writeText(_plainController.text),
                  child: const Text('Write Text'),
                ),
                OutlinedButton(
                  key: const Key('btn-read-text'),
                  onPressed: ctrl.readText,
                  child: const Text('Read Text'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildRichTextCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Rich Text (Plain + HTML + RTF)', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in kRichClipboardPresets)
                  OutlinedButton(
                    key: Key(preset.keyName),
                    onPressed: () {
                      _richPlainController.text = preset.payload.plainText ?? '';
                      _richHtmlController.text = preset.payload.html ?? '';
                      _richRtfController.text = preset.payload.rtf ?? '';
                      ctrl.writeRich(preset.payload);
                    },
                    child: Text(preset.label),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-rich-plain'),
              controller: _richPlainController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'Plain Text Fallback',
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              key: const Key('field-rich-html'),
              controller: _richHtmlController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'HTML Representation',
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              key: const Key('field-rich-rtf'),
              controller: _richRtfController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'RTF Representation',
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-write-rich'),
                  onPressed: _writeDraftRich,
                  child: const Text('Write Rich'),
                ),
                OutlinedButton(
                  key: const Key('btn-read-rich'),
                  onPressed: ctrl.readRich,
                  child: const Text('Read Rich'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildPngCard(BuildContext context, ClipboardShowcaseController ctrl) {
    const maxMiB = NvClipboardPolicy.clipboardMaxImagePngBytes ~/ (1024 * 1024);
    final png = ctrl.lastPng;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('PNG Image (Cap: $maxMiB MiB)', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-write-png'),
                  onPressed: ctrl.writeSamplePng,
                  child: const Text('Write Sample 1x1 PNG'),
                ),
                OutlinedButton(
                  key: const Key('btn-read-png'),
                  onPressed: ctrl.readPng,
                  child: const Text('Read PNG'),
                ),
                if (png != null) ...<Widget>[
                  SizedBox(
                    width: 24,
                    height: 24,
                    child: Image.memory(png, filterQuality: FilterQuality.none),
                  ),
                  Text(
                    '${png.length} bytes (PNG header ok)',
                    key: const Key('readout-png-summary'),
                  ),
                ],
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildFilesCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'File List (Max: ${NvClipboardPolicy.clipboardMaxFileListCount} entries)',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in kFilesClipboardPresets)
                  OutlinedButton(
                    key: Key(preset.keyName),
                    onPressed: () {
                      _filesController.text = preset.paths.join('\n');
                      ctrl.writeFiles(preset.paths);
                    },
                    child: Text(preset.label),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-files'),
              controller: _filesController,
              maxLines: 3,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'File Paths (one per line)',
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-write-files'),
                  onPressed: _writeDraftFiles,
                  child: const Text('Write Files'),
                ),
                OutlinedButton(
                  key: const Key('btn-read-files'),
                  onPressed: ctrl.readFiles,
                  child: const Text('Read Files'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildValidationCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Contract Validation Probes', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final probe in ClipboardValidationProbe.values)
                  OutlinedButton(
                    key: Key(probe.keyName),
                    onPressed: () => ctrl.runValidationProbe(probe),
                    child: Text(probe.label),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildReadoutCard(BuildContext context, ClipboardShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Live Readout', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Text('Plain: ${ctrl.lastPlainText ?? '<empty>'}', key: const Key('readout-plain')),
            Text('HTML: ${ctrl.lastRich?.html ?? '<empty>'}', key: const Key('readout-html')),
            Text('RTF: ${ctrl.lastRich?.rtf ?? '<empty>'}', key: const Key('readout-rtf')),
            Text(
              'PNG: ${ctrl.lastPng == null ? '<empty>' : '${ctrl.lastPng!.length} bytes'}',
              key: const Key('readout-png'),
            ),
            Text(
              'Files: ${ctrl.lastFiles == null ? '<empty>' : ctrl.lastFiles!.join(', ')}',
              key: const Key('readout-files'),
            ),
          ],
        ),
      ),
    );
  }
}

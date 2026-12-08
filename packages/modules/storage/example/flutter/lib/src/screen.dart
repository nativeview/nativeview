import 'package:flutter/material.dart';

import 'controller.dart';

/// Interactive screen exercising `nativeview_storage_dart` key-value operations and atomic batches.
class StorageShowcaseScreen extends StatefulWidget {
  const StorageShowcaseScreen({super.key, required this.controller});

  final StorageShowcaseController controller;

  @override
  State<StorageShowcaseScreen> createState() => _StorageShowcaseScreenState();
}

class _StorageShowcaseScreenState extends State<StorageShowcaseScreen> {
  final TextEditingController _keyController = TextEditingController(text: 'theme');
  final TextEditingController _valController = TextEditingController(text: 'midnight');

  @override
  void dispose() {
    _keyController.dispose();
    _valController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final ctrl = widget.controller;
        final modeLabel = ctrl.mode == StorageBackendMode.directFfiWal
            ? 'Direct-FFI Rust WAL'
            : 'In-Memory Fallback';

        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView Storage Showcase (Flutter)'),
            backgroundColor: const Color(0xFF0F172A),
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                Card(
                  color: const Color(0xFF1E293B),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          'Backend: $modeLabel | Namespace: ${ctrl.namespace}',
                          key: const ValueKey<String>('storage-mode-label'),
                          style: const TextStyle(fontWeight: FontWeight.w600),
                        ),
                        const SizedBox(height: 8),
                        Wrap(
                          spacing: 8,
                          children: <Widget>[
                            for (final ns in const <String>['prefs', 'cache', 'session'])
                              ChoiceChip(
                                key: ValueKey<String>('ns-$ns'),
                                label: Text(ns),
                                selected: ctrl.namespace == ns,
                                onSelected: (_) => ctrl.selectNamespace(ns),
                              ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Card(
                  color: const Color(0xFF1E293B),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Column(
                      children: <Widget>[
                        TextField(
                          key: const ValueKey<String>('input-key'),
                          controller: _keyController,
                          decoration: const InputDecoration(labelText: 'Key'),
                        ),
                        const SizedBox(height: 8),
                        TextField(
                          key: const ValueKey<String>('input-value'),
                          controller: _valController,
                          decoration: const InputDecoration(labelText: 'Value'),
                        ),
                        const SizedBox(height: 12),
                        Wrap(
                          spacing: 8,
                          runSpacing: 8,
                          children: <Widget>[
                            FilledButton(
                              key: const ValueKey<String>('btn-put'),
                              onPressed: () => ctrl.putEntry(
                                _keyController.text,
                                _valController.text,
                              ),
                              child: const Text('Put'),
                            ),
                            OutlinedButton(
                              key: const ValueKey<String>('btn-get'),
                              onPressed: () => ctrl.readEntry(_keyController.text),
                              child: const Text('Get'),
                            ),
                            OutlinedButton(
                              key: const ValueKey<String>('btn-delete'),
                              onPressed: () => ctrl.deleteEntry(_keyController.text),
                              child: const Text('Delete'),
                            ),
                            FilledButton.tonal(
                              key: const ValueKey<String>('btn-batch'),
                              onPressed: ctrl.runAtomicBatch,
                              child: const Text('Run Atomic Batch (5 ops)'),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
                const SizedBox(height: 12),
                Card(
                  color: const Color(0xFF0F172A),
                  child: Padding(
                    padding: const EdgeInsets.all(12),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Text(
                          'Last Value: ${ctrl.lastValue}',
                          key: const ValueKey<String>('telemetry-value'),
                          style: const TextStyle(color: Color(0xFF38BDF8)),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          'Ops: ${ctrl.totalOps} | Batches: ${ctrl.batchRuns}',
                          key: const ValueKey<String>('telemetry-counts'),
                        ),
                        const SizedBox(height: 4),
                        Text(
                          ctrl.lastStatus,
                          key: const ValueKey<String>('telemetry-status'),
                          style: const TextStyle(color: Color(0xFF94A3B8)),
                        ),
                      ],
                    ),
                  ),
                ),
              ],
            ),
          ),
        );
      },
    );
  }
}

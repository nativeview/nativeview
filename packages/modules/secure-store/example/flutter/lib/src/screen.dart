import 'package:flutter/material.dart';

import 'controller.dart';

class SecureStoreShowcaseApp extends StatelessWidget {
  const SecureStoreShowcaseApp({super.key, this.controller});

  final VaultShowcaseController? controller;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Secure Store Showcase',
      theme: ThemeData(
        colorSchemeSeed: const Color(0xFF1E5AA8),
        useMaterial3: true,
      ),
      home: SecureStoreShowcaseScreen(controller: controller),
    );
  }
}

class SecureStoreShowcaseScreen extends StatefulWidget {
  const SecureStoreShowcaseScreen({super.key, this.controller});

  final VaultShowcaseController? controller;

  @override
  State<SecureStoreShowcaseScreen> createState() =>
      _SecureStoreShowcaseScreenState();
}

class _SecureStoreShowcaseScreenState extends State<SecureStoreShowcaseScreen> {
  late VaultShowcaseController _controller;
  late bool _ownsController;
  late final TextEditingController _serviceInput;
  late final TextEditingController _accountInput;
  late final TextEditingController _secretInput;

  @override
  void initState() {
    super.initState();
    _ownsController = widget.controller == null;
    _controller = widget.controller ?? VaultShowcaseController();
    _serviceInput = TextEditingController(text: _controller.service);
    _accountInput = TextEditingController(text: _controller.account);
    _secretInput = TextEditingController(text: _controller.secretText);
  }

  @override
  void didUpdateWidget(covariant SecureStoreShowcaseScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.controller, widget.controller)) {
      if (_ownsController) {
        _controller.dispose();
      }
      _ownsController = widget.controller == null;
      _controller = widget.controller ?? VaultShowcaseController();
      _syncInputsFromController();
    }
  }

  @override
  void dispose() {
    _serviceInput.dispose();
    _accountInput.dispose();
    _secretInput.dispose();
    if (_ownsController) {
      _controller.dispose();
    }
    super.dispose();
  }

  void _syncInputsFromController() {
    _serviceInput.text = _controller.service;
    _accountInput.text = _controller.account;
    _secretInput.text = _controller.secretText;
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: _controller,
      builder: (context, _) {
        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView Secure Store — Flutter Showcase'),
            actions: <Widget>[
              if (_controller.mode == ShowcaseBackendMode.inMemory)
                Padding(
                  padding: const EdgeInsets.only(right: 12),
                  child: Chip(
                    key: const Key('entries-count-chip'),
                    label: Text('Entries: ${_controller.memoryEntryCount}'),
                  ),
                ),
            ],
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                _buildBackendCard(context),
                const SizedBox(height: 12),
                _buildEditorCard(context),
                const SizedBox(height: 12),
                _buildReadoutCard(context),
                const SizedBox(height: 12),
                _buildValidationCard(context),
                const SizedBox(height: 12),
                _buildLogCard(context),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildBackendCard(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Backend Mode',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            SegmentedButton<ShowcaseBackendMode>(
              segments: ShowcaseBackendMode.values
                  .map(
                    (m) => ButtonSegment<ShowcaseBackendMode>(
                      value: m,
                      label: Text(m.label),
                    ),
                  )
                  .toList(),
              selected: <ShowcaseBackendMode>{_controller.mode},
              onSelectionChanged: (selection) {
                if (selection.isNotEmpty) {
                  _controller.setMode(selection.first);
                }
              },
            ),
            const SizedBox(height: 8),
            Text(_controller.statusMessage),
            if (_controller.lastError case final err?) ...<Widget>[
              const SizedBox(height: 8),
              Container(
                width: double.infinity,
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: Theme.of(context).colorScheme.errorContainer,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  err,
                  style: TextStyle(
                    color: Theme.of(context).colorScheme.onErrorContainer,
                    fontFamily: 'monospace',
                  ),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildEditorCard(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Secret Entry',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                ActionChip(
                  label: const Text('API Token'),
                  onPressed: () {
                    _controller.applyPreset(
                      account: 'api-token',
                      secret: 'nv_demo_token_2026',
                    );
                    _syncInputsFromController();
                  },
                ),
                ActionChip(
                  label: const Text('Refresh Key'),
                  onPressed: () {
                    _controller.applyPreset(
                      account: 'refresh-key',
                      secret: 'rk_live_rotated_9f8a',
                    );
                    _syncInputsFromController();
                  },
                ),
              ],
            ),
            const SizedBox(height: 12),
            TextField(
              key: const Key('service-field'),
              controller: _serviceInput,
              decoration: const InputDecoration(
                labelText: 'Service',
                border: OutlineInputBorder(),
              ),
              onChanged: _controller.setService,
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('account-field'),
              controller: _accountInput,
              decoration: const InputDecoration(
                labelText: 'Account',
                border: OutlineInputBorder(),
              ),
              onChanged: _controller.setAccount,
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('secret-field'),
              controller: _secretInput,
              decoration: const InputDecoration(
                labelText: 'UTF-8 Secret Value',
                border: OutlineInputBorder(),
              ),
              onChanged: _controller.setSecretText,
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton(
                  onPressed: _controller.storeUtf8Secret,
                  child: const Text('Set UTF-8 Secret'),
                ),
                OutlinedButton(
                  onPressed: _controller.storeBinarySample,
                  child: const Text('Set Binary Sample (with 0x00)'),
                ),
                OutlinedButton(
                  onPressed: _controller.readSecret,
                  child: const Text('Get Secret'),
                ),
                OutlinedButton(
                  onPressed: _controller.deleteSecret,
                  child: const Text('Delete Secret'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildReadoutCard(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Row(
          children: <Widget>[
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  Text(
                    'Last Read Value',
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                  const SizedBox(height: 6),
                  SelectableText(
                    _controller.formattedReadValue,
                    key: const Key('readout-value'),
                    style: const TextStyle(fontFamily: 'monospace'),
                  ),
                ],
              ),
            ),
            Switch(
              key: const Key('reveal-switch'),
              value: _controller.revealSecret,
              onChanged: _controller.setRevealSecret,
            ),
            const Text('Reveal'),
          ],
        ),
      ),
    );
  }

  Widget _buildValidationCard(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Key Validation Probes (InvalidArg)',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                OutlinedButton(
                  onPressed: _controller.probeEmptyService,
                  child: const Text('Empty Service'),
                ),
                OutlinedButton(
                  onPressed: _controller.probeEmptyAccount,
                  child: const Text('Empty Account'),
                ),
                OutlinedButton(
                  onPressed: _controller.probeEmbeddedNulService,
                  child: const Text('NUL in Service'),
                ),
                OutlinedButton(
                  onPressed: _controller.probeEmbeddedNulAccount,
                  child: const Text('NUL in Account'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildLogCard(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Text(
                  'Operation Log (${_controller.logs.length})',
                  style: Theme.of(context).textTheme.titleMedium,
                ),
                const Spacer(),
                TextButton(
                  onPressed:
                      _controller.logs.isEmpty ? null : _controller.clearLogs,
                  child: const Text('Clear'),
                ),
              ],
            ),
            const SizedBox(height: 6),
            if (_controller.logs.isEmpty)
              const Text('No operations recorded yet.')
            else
              for (final entry in _controller.logs)
                Padding(
                  padding: const EdgeInsets.symmetric(vertical: 2),
                  child: Text(
                    '#${entry.id}  ${entry.message}',
                    style: TextStyle(
                      fontFamily: 'monospace',
                      fontSize: 12,
                      color: entry.isError
                          ? Theme.of(context).colorScheme.error
                          : null,
                    ),
                  ),
                ),
          ],
        ),
      ),
    );
  }
}

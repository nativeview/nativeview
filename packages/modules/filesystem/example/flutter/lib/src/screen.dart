import 'package:flutter/material.dart';
import 'package:nativeview_filesystem_dart/web.dart';

import 'controller.dart';
import 'presets.dart';
import 'validation.dart';

/// Interactive Material 3 showcase screen for `nativeview_filesystem_dart`.
class FilesystemShowcaseScreen extends StatefulWidget {
  const FilesystemShowcaseScreen({
    super.key,
    required this.controller,
  });

  final FilesystemShowcaseController controller;

  @override
  State<FilesystemShowcaseScreen> createState() => _FilesystemShowcaseScreenState();
}

class _FilesystemShowcaseScreenState extends State<FilesystemShowcaseScreen> {
  final TextEditingController _filePathController = TextEditingController(
    text: 'notes/demo.txt',
  );
  final TextEditingController _fileContentController = TextEditingController(
    text: 'Hello from nativeview_filesystem_dart!\n',
  );
  final TextEditingController _dirNameController = TextEditingController(
    text: 'archive',
  );
  final TextEditingController _saveNameController = TextEditingController(
    text: 'export.txt',
  );

  @override
  void dispose() {
    _filePathController.dispose();
    _fileContentController.dispose();
    _dirNameController.dispose();
    _saveNameController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: widget.controller,
      builder: (context, _) {
        final ctrl = widget.controller;
        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView Filesystem Showcase'),
            actions: <Widget>[
              TextButton.icon(
                key: const Key('btn-query-all'),
                onPressed: ctrl.queryAllStandardPaths,
                icon: const Icon(Icons.folder_open),
                label: const Text('Query All'),
              ),
              TextButton.icon(
                key: const Key('btn-reset-sandbox'),
                onPressed: ctrl.resetSandbox,
                icon: const Icon(Icons.restart_alt),
                label: const Text('Reset Sandbox'),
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
                _buildStandardPathsCard(context, ctrl),
                const SizedBox(height: 12),
                _buildPickersCard(context, ctrl),
                const SizedBox(height: 12),
                _buildWorkspaceCard(context, ctrl),
                const SizedBox(height: 12),
                _buildValidationCard(context, ctrl),
                const SizedBox(height: 12),
                _buildLogCard(context, ctrl),
              ],
            ),
          ),
        );
      },
    );
  }

  Widget _buildStatusCard(BuildContext context, FilesystemShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Wrap(
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                SegmentedButton<FilesystemDriverMode>(
                  key: const Key('driver-mode-selector'),
                  segments: <ButtonSegment<FilesystemDriverMode>>[
                    for (final mode in FilesystemDriverMode.values)
                      ButtonSegment<FilesystemDriverMode>(
                        value: mode,
                        label: Text(mode.label),
                      ),
                  ],
                  selected: <FilesystemDriverMode>{ctrl.mode},
                  onSelectionChanged: (selection) {
                    if (selection.isNotEmpty) {
                      ctrl.switchMode(selection.first);
                    }
                  },
                ),
                Text(
                  'Ops: ${ctrl.operationCount}',
                  key: const Key('status-op-count'),
                  style: Theme.of(context).textTheme.bodySmall,
                ),
              ],
            ),
            const SizedBox(height: 10),
            Text(
              'Last Operation: ${ctrl.lastOperation}',
              key: const Key('status-last-op'),
              style: Theme.of(context).textTheme.titleSmall,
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
            if (ctrl.validationErrors.isNotEmpty) ...<Widget>[
              const SizedBox(height: 6),
              for (final message in ctrl.validationErrors)
                Text(
                  'Validation: $message',
                  style: TextStyle(color: scheme.error, fontSize: 12),
                ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildStandardPathsCard(BuildContext context, FilesystemShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Standard Directories (StandardPathKind)', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final kind in StandardPathKind.values)
                  OutlinedButton(
                    key: Key('btn-path-${kind.name}'),
                    onPressed: () => ctrl.queryStandardPath(kind),
                    child: Text(standardPathKindLabel(kind)),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            for (final kind in StandardPathKind.values)
              Padding(
                padding: const EdgeInsets.symmetric(vertical: 2),
                child: Text(
                  '${standardPathKindLabel(kind)}: ${ctrl.standardPaths[kind] ?? '<not queried>'}',
                  key: Key('readout-path-${kind.name}'),
                  style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                ),
              ),
          ],
        ),
      ),
    );
  }

  Widget _buildPickersCard(BuildContext context, FilesystemShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('File & Directory Pickers', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in kFilesystemPickerPresets)
                  FilledButton(
                    key: Key(preset.keyName),
                    onPressed: ctrl.pendingRequestId != null ? null : () => ctrl.pickFiles(preset),
                    child: Text(preset.label),
                  ),
                OutlinedButton(
                  key: const Key('btn-cancel-picker'),
                  onPressed: ctrl.pendingRequestId == null ? null : ctrl.cancelPendingPicker,
                  child: const Text('Cancel Active'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('field-save-name'),
                    controller: _saveNameController,
                    decoration: const InputDecoration(
                      border: OutlineInputBorder(),
                      labelText: 'Default Save Filename',
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                FilledButton.tonal(
                  key: const Key('btn-save-file'),
                  onPressed: ctrl.pendingRequestId != null
                      ? null
                      : () => ctrl.saveFile(defaultName: _saveNameController.text),
                  child: const Text('Save File'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              'Picked: ${ctrl.pickedPaths.isEmpty ? '<none>' : ctrl.pickedPaths.join(', ')}',
              key: const Key('readout-picked'),
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
            Text(
              'Saved: ${ctrl.savedPath ?? '<none>'}',
              key: const Key('readout-saved'),
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildWorkspaceCard(BuildContext context, FilesystemShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Isolated Sandbox Workspace', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 4),
            Text(
              'Root: ${ctrl.workspaceRoot}',
              key: const Key('readout-sandbox-root'),
              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-file-path'),
              controller: _filePathController,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'Relative File Path',
                isDense: true,
              ),
            ),
            const SizedBox(height: 8),
            TextField(
              key: const Key('field-file-content'),
              controller: _fileContentController,
              maxLines: 3,
              decoration: const InputDecoration(
                border: OutlineInputBorder(),
                labelText: 'UTF-8 File Content',
              ),
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-write-file'),
                  onPressed: () => ctrl.writeFile(
                    _filePathController.text,
                    _fileContentController.text,
                  ),
                  child: const Text('Write File'),
                ),
                OutlinedButton(
                  key: const Key('btn-read-file'),
                  onPressed: () => ctrl.readFile(_filePathController.text),
                  child: const Text('Read'),
                ),
                OutlinedButton(
                  key: const Key('btn-stat-file'),
                  onPressed: () => ctrl.statEntry(_filePathController.text),
                  child: const Text('Stat'),
                ),
                OutlinedButton(
                  key: const Key('btn-delete-file'),
                  onPressed: () => ctrl.deleteEntry(_filePathController.text),
                  child: const Text('Delete'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('field-dir-name'),
                    controller: _dirNameController,
                    decoration: const InputDecoration(
                      border: OutlineInputBorder(),
                      labelText: 'Subdirectory Path',
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  key: const Key('btn-create-dir'),
                  onPressed: () => ctrl.createDirectory(_dirNameController.text),
                  child: const Text('Create Dir'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            if (ctrl.workspaceEntries.isEmpty)
              const Text('Sandbox is empty.', key: Key('workspace-empty'))
            else
              Column(
                children: <Widget>[
                  for (final entry in ctrl.workspaceEntries)
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 2),
                      child: Row(
                        children: <Widget>[
                          Expanded(
                            child: Text(
                              '${entry.isDirectory ? '[DIR]' : '[FILE]'} ${entry.relativePath} (${entry.sizeBytes} B)',
                              style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                            ),
                          ),
                          if (!entry.isDirectory)
                            TextButton(
                              onPressed: () => ctrl.readFile(entry.relativePath),
                              child: const Text('Read'),
                            ),
                          TextButton(
                            onPressed: () => ctrl.deleteEntry(entry.relativePath),
                            child: const Text('Delete'),
                          ),
                        ],
                      ),
                    ),
                ],
              ),
            if (ctrl.selectedEntryStat case final stat?) ...<Widget>[
              const Divider(),
              Text(
                'Stat: ${stat.relativePath} (${stat.isDirectory ? 'dir' : 'file'}, ${stat.sizeBytes} B)',
                key: const Key('readout-stat'),
                style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
              ),
            ],
            if (ctrl.selectedFileContent case final content?) ...<Widget>[
              Text(
                'Content [${ctrl.selectedFilePath}]: $content',
                key: const Key('readout-content'),
                style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildValidationCard(BuildContext context, FilesystemShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Policy Validation Probes', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final probe in FilesystemValidationProbe.values)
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

  Widget _buildLogCard(BuildContext context, FilesystemShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    final total = ctrl.operationLog.length;
    final logHeader = total > 10 ? 'Operation Log (Latest 10 of $total)' : 'Operation Log ($total)';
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
                  logHeader,
                  key: const Key('log-header'),
                  style: Theme.of(context).textTheme.titleMedium,
                ),
                TextButton(
                  key: const Key('btn-clear-log'),
                  onPressed: ctrl.clearLog,
                  child: const Text('Clear'),
                ),
              ],
            ),
            const SizedBox(height: 6),
            if (ctrl.operationLog.isEmpty)
              const Text('No operations recorded.', key: Key('log-empty'))
            else
              Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  for (final item in ctrl.operationLog.take(10))
                    Text(
                      '#${item.sequence} ${item.summary}',
                      style: TextStyle(
                        fontFamily: 'monospace',
                        fontSize: 12,
                        color: item.isError ? scheme.error : null,
                      ),
                    ),
                ],
              ),
          ],
        ),
      ),
    );
  }
}

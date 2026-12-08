/// Material 3 interactive showcase screen for `nativeview_linking_dart`.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_linking_dart/web.dart';

import 'adapter.dart';
import 'controller.dart';
import 'presets.dart';

/// Main interactive screen exercising URL launching, validation probes, and deep-link queues.
class LinkingShowcaseScreen extends StatefulWidget {
  const LinkingShowcaseScreen({
    super.key,
    required this.controller,
  });

  final LinkingShowcaseController controller;

  @override
  State<LinkingShowcaseScreen> createState() => _LinkingShowcaseScreenState();
}

class _LinkingShowcaseScreenState extends State<LinkingShowcaseScreen> {
  late final TextEditingController _urlController;
  late final TextEditingController _deepLinkController;

  @override
  void initState() {
    super.initState();
    _urlController = TextEditingController(text: UrlPreset.all.first.url);
    _deepLinkController = TextEditingController(text: 'nvdemo://workspace/item/42?source=inbound');
  }

  @override
  void dispose() {
    _urlController.dispose();
    _deepLinkController.dispose();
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
            title: const Text('NativeView Linking Showcase'),
            actions: <Widget>[
              Padding(
                padding: const EdgeInsets.only(right: 12),
                child: SegmentedButton<LinkingDriverMode>(
                  key: const Key('driver-mode-selector'),
                  segments: const <ButtonSegment<LinkingDriverMode>>[
                    ButtonSegment<LinkingDriverMode>(
                      value: LinkingDriverMode.inMemory,
                      label: Text('In-Memory'),
                    ),
                    ButtonSegment<LinkingDriverMode>(
                      value: LinkingDriverMode.unsupported,
                      label: Text('Unbound'),
                    ),
                  ],
                  selected: <LinkingDriverMode>{ctrl.driverMode},
                  onSelectionChanged: (selection) => ctrl.switchDriver(selection.first),
                ),
              ),
            ],
          ),
          body: SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Center(
              child: ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 820),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    _buildStatusCard(context, ctrl),
                    const SizedBox(height: 12),
                    _buildOutgoingUrlCard(context, ctrl),
                    const SizedBox(height: 12),
                    _buildValidationProbesCard(context, ctrl),
                    const SizedBox(height: 12),
                    _buildInboundQueueCard(context, ctrl),
                    const SizedBox(height: 12),
                    _buildEventLogCard(context, ctrl),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildStatusCard(BuildContext context, LinkingShowcaseController ctrl) {
    final scheme = Theme.of(context).colorScheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                Chip(
                  key: const Key('badge-opened'),
                  label: Text('Opened: ${ctrl.openedCount}'),
                ),
                Chip(
                  key: const Key('badge-wakes'),
                  label: Text('Wake-ups: ${ctrl.wakeCount}'),
                ),
                Chip(
                  label: Text(
                    'Policy: ${NvDeepLinkPolicy.maxUrlBytes} B / ${NvDeepLinkPolicy.maxPendingUrls} queue',
                  ),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              'Status: ${ctrl.lastOperation}',
              key: const Key('status-last-operation'),
              style: Theme.of(context).textTheme.bodyMedium,
            ),
            if (ctrl.lastError != null) ...<Widget>[
              const SizedBox(height: 8),
              Container(
                key: const Key('status-error-banner'),
                padding: const EdgeInsets.all(10),
                decoration: BoxDecoration(
                  color: scheme.errorContainer,
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Text(
                  ctrl.lastError!,
                  style: TextStyle(color: scheme.onErrorContainer),
                ),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildOutgoingUrlCard(BuildContext context, LinkingShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Outgoing URLs (canOpenUrl & openUrl)',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in UrlPreset.all)
                  ActionChip(
                    key: Key(preset.keyName),
                    label: Text(preset.label),
                    onPressed: () {
                      _urlController.text = preset.url;
                      ctrl.checkCanOpenUrl(preset.url);
                    },
                  ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('input-outgoing-url'),
              controller: _urlController,
              decoration: const InputDecoration(
                labelText: 'URL to probe or open',
                border: OutlineInputBorder(),
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                OutlinedButton(
                  key: const Key('btn-can-open'),
                  onPressed: () => ctrl.checkCanOpenUrl(_urlController.text),
                  child: const Text('Check canOpenUrl'),
                ),
                FilledButton(
                  key: const Key('btn-open-url'),
                  onPressed: () => ctrl.openUrl(_urlController.text),
                  child: const Text('Open URL'),
                ),
                if (ctrl.lastCanOpenResult != null)
                  Chip(
                    key: const Key('can-open-readout'),
                    label: Text(
                      ctrl.lastCanOpenResult! ? 'canOpenUrl: Allowed' : 'canOpenUrl: Denied',
                    ),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildValidationProbesCard(BuildContext context, LinkingShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Policy Validation Rejection Probes',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final probe in LinkingValidationProbe.values)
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

  Widget _buildInboundQueueCard(BuildContext context, LinkingShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Inbound Deep-Link Queue & initialUrl',
              style: Theme.of(context).textTheme.titleMedium,
            ),
            const SizedBox(height: 8),
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    'initialUrl: ${ctrl.initialUrl ?? '<none>'}',
                    key: const Key('initial-url-readout'),
                  ),
                ),
                OutlinedButton(
                  key: const Key('btn-simulate-initial'),
                  onPressed: () => ctrl.simulateInitialUrl('nvdemo://launch/welcome-1'),
                  child: const Text('Simulate Launch URL'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('input-deep-link'),
              controller: _deepLinkController,
              decoration: const InputDecoration(
                labelText: 'Inbound deep link URL',
                border: OutlineInputBorder(),
              ),
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                ChoiceChip(
                  key: const Key('target-broadcast'),
                  label: const Text('Broadcast (0)'),
                  selected: ctrl.targetSurfaceId == 0,
                  onSelected: (_) => ctrl.setTargetSurfaceId(0),
                ),
                ChoiceChip(
                  key: const Key('target-surface-1'),
                  label: const Text('Surface #1'),
                  selected: ctrl.targetSurfaceId == LinkingShowcaseController.activeSurfaceId,
                  onSelected: (_) => ctrl.setTargetSurfaceId(LinkingShowcaseController.activeSurfaceId),
                ),
                ChoiceChip(
                  key: const Key('target-surface-2'),
                  label: const Text('Surface #2'),
                  selected: ctrl.targetSurfaceId == LinkingShowcaseController.backgroundSurfaceId,
                  onSelected: (_) => ctrl.setTargetSurfaceId(LinkingShowcaseController.backgroundSurfaceId),
                ),
                FilledButton(
                  key: const Key('btn-enqueue-inbound'),
                  onPressed: () => ctrl.simulateIncomingDeepLink(_deepLinkController.text),
                  child: const Text('Enqueue Incoming'),
                ),
              ],
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                OutlinedButton(
                  key: const Key('btn-take-next'),
                  onPressed: ctrl.takeNextDeepLink,
                  child: const Text('Drain Next'),
                ),
                OutlinedButton(
                  key: const Key('btn-poll-all'),
                  onPressed: ctrl.pollDeepLinks,
                  child: const Text('Poll All'),
                ),
                TextButton(
                  key: const Key('btn-discard-surface-2'),
                  onPressed: () => ctrl.discardSurface(LinkingShowcaseController.backgroundSurfaceId),
                  child: const Text('Discard Surface #2'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              'Last drained: ${ctrl.lastDrainedUrl ?? '<none>'}',
              key: const Key('last-drained-readout'),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildEventLogCard(BuildContext context, LinkingShowcaseController ctrl) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    'Live Action Log (${ctrl.events.length})',
                    style: Theme.of(context).textTheme.titleMedium,
                  ),
                ),
                TextButton(
                  key: const Key('btn-clear-log'),
                  onPressed: ctrl.events.isEmpty ? null : ctrl.clearLog,
                  child: const Text('Clear Log'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            if (ctrl.events.isEmpty)
              const Text(
                'No linking events recorded yet.',
                key: Key('event-log-empty'),
              )
            else
              Column(
                key: const Key('linking-event-log'),
                crossAxisAlignment: CrossAxisAlignment.start,
                children: <Widget>[
                  for (final entry in ctrl.events.take(16))
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 3),
                      child: Text(
                        '[${entry.status.label}] ${entry.action}: ${entry.detail}'
                        '${entry.errorMessage != null ? ' — ${entry.errorMessage}' : ''}',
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

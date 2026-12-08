/// Reusable Material 3 control cards for the Flutter WebView showcase.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_webview_flutter/web.dart';

import 'controller.dart';
import 'presets.dart';

/// Displays capability flags returned by the WebView backend and single-source policy bounds.
class CapabilitiesCard extends StatelessWidget {
  const CapabilitiesCard({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final caps = controller.capabilities;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Text('Capabilities & Policy', style: Theme.of(context).textTheme.titleSmall),
                const Spacer(),
                OutlinedButton(
                  key: const Key('btn-query-caps'),
                  onPressed: controller.queryCapabilities,
                  child: const Text('Query'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            if (caps != null)
              Wrap(
                spacing: 6,
                runSpacing: 6,
                children: <Widget>[
                  _capChip('supported', caps.supported),
                  _capChip('loadHtml', caps.supportsLoadHtml),
                  _capChip('evaluateScript', caps.supportsEvaluateScript),
                  _capChip('postMessage', caps.supportsPostMessage),
                  _capChip('historyQuery', caps.supportsHistoryQuery),
                ],
              ),
            const SizedBox(height: 8),
            Text(
              'Policy bounds: maxUrl=${NvWebviewUrlPolicy.maxUrlBytes} B, '
              'maxMessage=${NvWebviewUrlPolicy.maxMessageBytes} B',
              style: Theme.of(context).textTheme.bodySmall,
            ),
          ],
        ),
      ),
    );
  }

  Widget _capChip(String label, bool enabled) => Chip(
        avatar: Icon(
          enabled ? Icons.check_circle : Icons.cancel,
          size: 16,
          color: enabled ? Colors.green : Colors.grey,
        ),
        label: Text('$label: ${enabled ? "Yes" : "No"}'),
        visualDensity: VisualDensity.compact,
      );
}

/// Session lifecycle, offline HTML loaders, and navigation state telemetry.
class SessionControlsCard extends StatelessWidget {
  const SessionControlsCard({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final nav = controller.navigationState;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Session & Offline HTML', style: Theme.of(context).textTheme.titleSmall),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-create-session'),
                  onPressed: () => controller.createSession(initialUrl: ''),
                  child: const Text('Create Session'),
                ),
                OutlinedButton(
                  key: const Key('btn-load-html'),
                  onPressed: () => controller.loadDemoHtml(secondary: false),
                  child: const Text('Load Interactive HTML'),
                ),
                OutlinedButton(
                  key: const Key('btn-load-html-secondary'),
                  onPressed: () => controller.loadDemoHtml(secondary: true),
                  child: const Text('Load Page 2'),
                ),
                OutlinedButton(
                  key: const Key('btn-refresh-state'),
                  onPressed: controller.sessionId == 0 ? null : controller.refreshNavigationState,
                  child: const Text('Refresh State'),
                ),
                OutlinedButton(
                  key: const Key('btn-close-session'),
                  onPressed: controller.sessionId == 0 ? null : controller.closeSession,
                  child: const Text('Close Session'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            SwitchListTile(
              key: const Key('switch-allows-back-forward'),
              dense: true,
              contentPadding: EdgeInsets.zero,
              title: const Text('Allow Back / Forward Navigation'),
              value: controller.allowsBackForward,
              onChanged: controller.setAllowsBackForward,
            ),
            if (nav != null)
              Text(
                'Nav: progress=${nav.progressBps}bps | back=${nav.canGoBack} | '
                'fwd=${nav.canGoForward} | loading=${nav.isLoading} | attached=${nav.attached}',
                key: const Key('nav-state-readout'),
                style: Theme.of(context).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
              ),
            if (controller.currentUrl.isNotEmpty)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  'URL: ${controller.currentUrl}',
                  key: const Key('current-url-readout'),
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// URL bar, safe URL presets, and back/forward/reload/stop buttons.
class NavigationCard extends StatelessWidget {
  const NavigationCard({
    super.key,
    required this.controller,
    required this.urlTextController,
  });

  final WebViewShowcaseController controller;
  final TextEditingController urlTextController;

  @override
  Widget build(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('Navigation & History', style: Theme.of(context).textTheme.titleSmall),
            const SizedBox(height: 8),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('input-url'),
                    controller: urlTextController,
                    decoration: const InputDecoration(
                      labelText: 'URL (https:// or about:blank)',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                FilledButton(
                  key: const Key('btn-navigate'),
                  onPressed: () => controller.navigate(urlTextController.text),
                  child: const Text('Navigate'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: <Widget>[
                for (final preset in NavigationPreset.all)
                  ActionChip(
                    key: Key(preset.keyName),
                    label: Text(preset.label),
                    onPressed: () {
                      urlTextController.text = preset.url;
                      controller.navigate(preset.url);
                    },
                  ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                OutlinedButton(
                  key: const Key('btn-go-back'),
                  onPressed: controller.goBack,
                  child: const Text('Back'),
                ),
                OutlinedButton(
                  key: const Key('btn-go-forward'),
                  onPressed: controller.goForward,
                  child: const Text('Forward'),
                ),
                OutlinedButton(
                  key: const Key('btn-reload'),
                  onPressed: controller.reload,
                  child: const Text('Reload'),
                ),
                OutlinedButton(
                  key: const Key('btn-stop'),
                  onPressed: controller.stopLoading,
                  child: const Text('Stop'),
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Native -> JS `postMessage` and async `evaluateScript` controls.
class BridgeCard extends StatelessWidget {
  const BridgeCard({
    super.key,
    required this.controller,
    required this.messageTextController,
    required this.scriptTextController,
  });

  final WebViewShowcaseController controller;
  final TextEditingController messageTextController;
  final TextEditingController scriptTextController;

  @override
  Widget build(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('JS Bridge & Script Evaluation', style: Theme.of(context).textTheme.titleSmall),
            const SizedBox(height: 8),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('input-message'),
                    controller: messageTextController,
                    decoration: const InputDecoration(
                      labelText: 'postMessage payload',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  key: const Key('btn-post-message'),
                  onPressed: () => controller.postMessage(messageTextController.text),
                  child: const Text('Post'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('input-script'),
                    controller: scriptTextController,
                    decoration: const InputDecoration(
                      labelText: 'evaluateScript expression',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  key: const Key('btn-eval-script'),
                  onPressed: controller.isEvaluating
                      ? null
                      : () => controller.evaluateScript(scriptTextController.text),
                  child: Text(controller.isEvaluating ? 'Running...' : 'Evaluate'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text(
              'Posted: ${controller.postedMessageCount} | From page: ${controller.receivedMessageCount}',
              key: const Key('bridge-counts-readout'),
              style: Theme.of(context).textTheme.bodySmall,
            ),
            if (controller.lastEvalResult != null)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  'Eval result: ${controller.lastEvalResult}',
                  key: const Key('eval-result-readout'),
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
                ),
              ),
            if (controller.lastPageMessage != null)
              Padding(
                padding: const EdgeInsets.only(top: 4),
                child: Text(
                  'Last JS message: ${controller.lastPageMessage}',
                  key: const Key('page-message-readout'),
                  style: Theme.of(context).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
                ),
              ),
          ],
        ),
      ),
    );
  }
}

/// Security and URL-policy rejection probes.
class SecurityProbesCard extends StatelessWidget {
  const SecurityProbesCard({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text('URL Policy Rejection Probes', style: Theme.of(context).textTheme.titleSmall),
            const SizedBox(height: 4),
            Text(
              'Blocked schemes and malformed URLs return InvalidArg without disturbing the active page.',
              style: Theme.of(context).textTheme.bodySmall,
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: <Widget>[
                for (final probe in SecurityProbe.values)
                  OutlinedButton(
                    key: Key(probe.keyName),
                    onPressed: () => controller.runSecurityProbe(probe),
                    child: Text(probe.label),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

/// Main interactive Material 3 screen for the Flutter WebView showcase.
library;

import 'package:flutter/material.dart';

import 'cards.dart';
import 'controller.dart';
import 'presets.dart';
import 'stage.dart';
import 'types.dart';

/// Responsive showcase screen exercising `nativeview_webview_flutter` and `nativeview_webview_dart`.
class WebViewShowcaseScreen extends StatefulWidget {
  const WebViewShowcaseScreen({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  State<WebViewShowcaseScreen> createState() => _WebViewShowcaseScreenState();
}

class _WebViewShowcaseScreenState extends State<WebViewShowcaseScreen> {
  late final TextEditingController _urlController;
  late final TextEditingController _messageController;
  late final TextEditingController _scriptController;

  @override
  void initState() {
    super.initState();
    _urlController = TextEditingController(text: NavigationPreset.all[0].url);
    _messageController = TextEditingController(text: DemoHtml.defaultMessage);
    _scriptController = TextEditingController(text: DemoHtml.defaultScript);
  }

  @override
  void dispose() {
    _urlController.dispose();
    _messageController.dispose();
    _scriptController.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return ListenableBuilder(
      listenable: widget.controller,
      builder: (context, _) {
        final c = widget.controller;
        return Scaffold(
          appBar: AppBar(
            title: const Text('NativeView WebView Showcase'),
            actions: <Widget>[
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 12),
                child: SegmentedButton<WebViewBackendMode>(
                  key: const Key('backend-mode-selector'),
                  segments: const <ButtonSegment<WebViewBackendMode>>[
                    ButtonSegment<WebViewBackendMode>(
                      value: WebViewBackendMode.nativeChannel,
                      label: Text('Native Plugin'),
                    ),
                    ButtonSegment<WebViewBackendMode>(
                      value: WebViewBackendMode.inMemory,
                      label: Text('In-Memory'),
                    ),
                  ],
                  selected: <WebViewBackendMode>{c.mode},
                  onSelectionChanged: (selection) => c.switchBackendMode(selection.first),
                ),
              ),
            ],
          ),
          body: LayoutBuilder(
            builder: (context, constraints) {
              final wide = constraints.maxWidth >= 880;
              final controls = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  _statusBanner(context, c),
                  const SizedBox(height: 8),
                  CapabilitiesCard(controller: c),
                  SessionControlsCard(controller: c),
                  NavigationCard(controller: c, urlTextController: _urlController),
                  BridgeCard(
                    controller: c,
                    messageTextController: _messageController,
                    scriptTextController: _scriptController,
                  ),
                  SecurityProbesCard(controller: c),
                ],
              );
              final stageAndLog = Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  WebViewStageCard(controller: c),
                  const SizedBox(height: 8),
                  EventLogCard(controller: c),
                ],
              );

              if (wide) {
                return Padding(
                  padding: const EdgeInsets.all(14),
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: <Widget>[
                      SizedBox(
                        width: 440,
                        child: SingleChildScrollView(child: controls),
                      ),
                      const SizedBox(width: 14),
                      Expanded(child: SingleChildScrollView(child: stageAndLog)),
                    ],
                  ),
                );
              }
              return SingleChildScrollView(
                padding: const EdgeInsets.all(14),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: <Widget>[
                    controls,
                    const SizedBox(height: 8),
                    stageAndLog,
                  ],
                ),
              );
            },
          ),
        );
      },
    );
  }

  Widget _statusBanner(BuildContext context, WebViewShowcaseController c) {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: <Widget>[
        Wrap(
          spacing: 8,
          runSpacing: 6,
          children: <Widget>[
            Chip(
              key: const Key('session-status-chip'),
              label: Text(c.sessionId == 0 ? 'No Session' : 'Session #${c.sessionId}'),
              visualDensity: VisualDensity.compact,
            ),
            Chip(
              key: const Key('last-op-chip'),
              label: Text(c.lastOperation),
              visualDensity: VisualDensity.compact,
            ),
          ],
        ),
        if (c.lastError != null)
          Container(
            key: const Key('status-error-banner'),
            margin: const EdgeInsets.only(top: 8),
            padding: const EdgeInsets.all(10),
            decoration: BoxDecoration(
              color: Theme.of(context).colorScheme.errorContainer,
              borderRadius: BorderRadius.circular(8),
            ),
            child: Text(
              c.lastError!,
              style: TextStyle(
                color: Theme.of(context).colorScheme.onErrorContainer,
                fontFamily: 'monospace',
                fontSize: 12,
              ),
            ),
          ),
      ],
    );
  }
}

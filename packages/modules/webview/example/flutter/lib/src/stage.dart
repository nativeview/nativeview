/// Live embedded platform WebView stage and event log card for the Flutter showcase.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:nativeview_webview_flutter/web.dart';

import 'controller.dart';
import 'types.dart';

/// Live embedded platform WebView or deterministic in-memory document preview.
class WebViewStageCard extends StatefulWidget {
  const WebViewStageCard({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  State<WebViewStageCard> createState() => _WebViewStageCardState();
}

class _WebViewStageCardState extends State<WebViewStageCard> {
  final Object _viewToken = Object();
  int _attachedSessionId = 0;

  @override
  void initState() {
    super.initState();
    _syncAttachment();
  }

  @override
  void didUpdateWidget(covariant WebViewStageCard oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.controller, widget.controller)) {
      _detachFrom(oldWidget.controller);
    }
    _syncAttachment();
  }

  @override
  void dispose() {
    _detachIfAttached();
    super.dispose();
  }

  void _syncAttachment() {
    final c = widget.controller;
    final sid = c.sessionId;
    if (sid <= 0 || c.isDisposed) {
      _detachIfAttached();
      return;
    }
    if (_attachedSessionId != sid) {
      _detachIfAttached();
      if (c.attachSessionView(sid, _viewToken, scrollable: c.scrollable)) {
        _attachedSessionId = sid;
      }
    } else {
      c.setSessionScrollable(sid, _viewToken, c.scrollable);
    }
  }

  void _detachFrom(WebViewShowcaseController controller) {
    if (_attachedSessionId > 0 && !controller.isDisposed) {
      controller.detachSessionView(_attachedSessionId, _viewToken);
    }
    _attachedSessionId = 0;
  }

  void _detachIfAttached() => _detachFrom(widget.controller);

  @override
  Widget build(BuildContext context) {
    final c = widget.controller;
    return Card(
      clipBehavior: Clip.antiAlias,
      child: SizedBox(
        height: 300,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Container(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
              color: Theme.of(context).colorScheme.surfaceContainerHighest,
              child: Row(
                children: <Widget>[
                  Text('WebView Surface', style: Theme.of(context).textTheme.titleSmall),
                  const Spacer(),
                  Text(
                    c.sessionId == 0 ? 'Detached' : 'Session #${c.sessionId}',
                    style: Theme.of(context).textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
                  ),
                ],
              ),
            ),
            Expanded(
              child: c.sessionId == 0
                  ? const Center(
                      child: Text('No active session — tap Create Session to start.'),
                    )
                  : c.usesNativePlatformView
                      ? _buildPlatformWebView(c)
                      : _buildInMemoryStage(context, c),
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildPlatformWebView(WebViewShowcaseController c) {
    final params = <String, Object?>{
      'nodeId': 1,
      'sessionId': c.sessionId,
      'scrollable': c.scrollable,
      'initialUrl': '',
    };
    final key = ValueKey<int>(c.sessionId);
    if (kIsWeb) {
      return HtmlElementView(
        key: key,
        viewType: nvWebViewPlatformViewType,
        creationParams: params,
      );
    }
    return switch (defaultTargetPlatform) {
      TargetPlatform.iOS => UiKitView(
          key: key,
          viewType: nvWebViewPlatformViewType,
          creationParams: params,
          creationParamsCodec: const StandardMessageCodec(),
        ),
      TargetPlatform.macOS => AppKitView(
          key: key,
          viewType: nvWebViewPlatformViewType,
          creationParams: params,
          creationParamsCodec: const StandardMessageCodec(),
        ),
      TargetPlatform.android => AndroidView(
          key: key,
          viewType: nvWebViewPlatformViewType,
          creationParams: params,
          creationParamsCodec: const StandardMessageCodec(),
        ),
      _ => Center(
          key: key,
          child: Text('Native WebView platform view is unsupported on $defaultTargetPlatform.'),
        ),
    };
  }

  Widget _buildInMemoryStage(BuildContext context, WebViewShowcaseController c) {
    return Container(
      color: const Color(0xFF0F172A),
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(
            c.loadedHtmlPreview != null ? 'Offline HTML Document Preview' : 'Simulated Document View',
            style: const TextStyle(color: Colors.white, fontWeight: FontWeight.w600, fontSize: 15),
          ),
          const SizedBox(height: 6),
          Text(
            'Active URL: ${c.currentUrl.isEmpty ? "(empty)" : c.currentUrl}',
            style: const TextStyle(color: Color(0xFF94A3B8), fontFamily: 'monospace', fontSize: 12),
          ),
          if (c.lastPostedMessage != null) ...<Widget>[
            const SizedBox(height: 8),
            Text(
              'Received from native: ${c.lastPostedMessage}',
              style: const TextStyle(color: Color(0xFF38BDF8), fontFamily: 'monospace', fontSize: 12),
            ),
          ],
          const Spacer(),
          FilledButton.tonal(
            key: const Key('btn-simulate-js-message'),
            onPressed: () => c.simulatePageMessage('js-ping #${c.receivedMessageCount + 1}'),
            child: const Text('Send JS -> Native Message'),
          ),
        ],
      ),
    );
  }
}

/// Live push and control-plane event log.
class EventLogCard extends StatelessWidget {
  const EventLogCard({super.key, required this.controller});

  final WebViewShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Text(
                  'Live Event Log (${controller.events.length})',
                  style: Theme.of(context).textTheme.titleSmall,
                ),
                const Spacer(),
                TextButton(
                  key: const Key('btn-clear-events'),
                  onPressed: controller.clearEvents,
                  child: const Text('Clear'),
                ),
              ],
            ),
            const SizedBox(height: 6),
            if (controller.events.isEmpty)
              Text('No events recorded yet.', style: Theme.of(context).textTheme.bodySmall)
            else
              SizedBox(
                height: 220,
                child: ListView.separated(
                  itemCount: controller.events.length,
                  separatorBuilder: (_, __) => const Divider(height: 8),
                  itemBuilder: (context, index) {
                    final entry = controller.events[index];
                    return Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: <Widget>[
                        Container(
                          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                          decoration: BoxDecoration(
                            color: _colorFor(entry.kind).withValues(alpha: 0.14),
                            borderRadius: BorderRadius.circular(6),
                          ),
                          child: Text(
                            entry.kind.label,
                            style: TextStyle(
                              color: _colorFor(entry.kind),
                              fontSize: 11,
                              fontFamily: 'monospace',
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                        ),
                        const SizedBox(width: 8),
                        Expanded(
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.start,
                            children: <Widget>[
                              Text(
                                entry.summary,
                                style: const TextStyle(fontSize: 12, fontWeight: FontWeight.w600),
                              ),
                              Text(
                                entry.detail,
                                style: const TextStyle(fontSize: 11, fontFamily: 'monospace'),
                                maxLines: 2,
                                overflow: TextOverflow.ellipsis,
                              ),
                            ],
                          ),
                        ),
                      ],
                    );
                  },
                ),
              ),
          ],
        ),
      ),
    );
  }

  Color _colorFor(LogEventKind kind) => switch (kind) {
        LogEventKind.loadStart => Colors.blue,
        LogEventKind.loadEnd => Colors.green,
        LogEventKind.error || LogEventKind.rejected => Colors.red,
        LogEventKind.message => Colors.teal,
        LogEventKind.control => Colors.blueGrey,
      };
}

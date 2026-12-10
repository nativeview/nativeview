import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/material.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

import 'controller.dart';
import 'presets.dart';

/// Delays (seconds) offered by the composer; `0` delivers immediately.
const List<int> kComposerDelays = <int>[0, 5, 10, 60];

/// Action sets selectable in the composer.
enum ComposerActions {
  none('No actions'),
  buttons('Buttons'),
  reply('Buttons + reply');

  const ComposerActions(this.label);

  final String label;

  List<NotificationAction> get actions => switch (this) {
        ComposerActions.none => const <NotificationAction>[],
        ComposerActions.buttons => kChatActions.take(2).toList(growable: false),
        ComposerActions.reply => kChatActions,
      };
}

/// Compose, schedule, preset, and validation-probe card.
class NotificationComposerCard extends StatefulWidget {
  const NotificationComposerCard({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  State<NotificationComposerCard> createState() => _NotificationComposerCardState();
}

class _NotificationComposerCardState extends State<NotificationComposerCard> {
  final _id = TextEditingController(text: 'notif-1');
  final _title = TextEditingController(text: 'Build finished');
  final _body = TextEditingController(text: 'All checks passed.');
  final _subtitle = TextEditingController(text: 'CI');
  final _url = TextEditingController(text: 'showcase://builds/1');
  final _data = TextEditingController(text: 'build=1, branch=main');
  NotificationUrgency _urgency = NotificationUrgency.normal;
  ComposerActions _actions = ComposerActions.reply;
  bool _silent = false;
  bool _useChannel = false;
  int _delaySeconds = 0;

  NotificationsShowcaseController get _controller => widget.controller;

  @override
  void dispose() {
    for (final c in <TextEditingController>[_id, _title, _body, _subtitle, _url, _data]) {
      c.dispose();
    }
    super.dispose();
  }

  static String? _optional(TextEditingController c) => c.text.trim().isEmpty ? null : c.text;

  List<NotificationDataEntry> _parseData() => <NotificationDataEntry>[
        for (final pair in _data.text.split(','))
          if (pair.contains('='))
            NotificationDataEntry(
              key: pair.substring(0, pair.indexOf('=')).trim(),
              value: pair.substring(pair.indexOf('=') + 1).trim(),
            ),
      ];

  NotificationRequest _draft() => notificationRequest(
        _id.text,
        _title.text,
        body: _body.text,
        subtitle: _optional(_subtitle),
        channelId: _useChannel ? kShowcaseChannelId : null,
        urgency: _urgency,
        silent: _silent,
        url: _optional(_url),
        trigger: _delaySeconds > 0 ? delayTrigger(_delaySeconds) : null,
        actions: _actions.actions,
        data: _parseData(),
      );

  void _applyPreset(NotificationRequest request) {
    setState(() {
      _id.text = request.id;
      _title.text = request.title;
      _body.text = request.body;
      _subtitle.text = request.subtitle ?? '';
      _url.text = request.url ?? '';
      _data.text = request.data.map((e) => '${e.key}=${e.value}').join(', ');
      _urgency = request.urgency;
      _silent = request.silent;
      final ids = request.actions.map((a) => a.id).toList(growable: false);
      _actions = ComposerActions.values.firstWhere(
        (set) => listEquals(set.actions.map((a) => a.id).toList(growable: false), ids),
        orElse: () => ids.isEmpty ? ComposerActions.none : ComposerActions.reply,
      );
      _useChannel = request.channelId == kShowcaseChannelId;
      // Only delays offered by the dropdown can be shown; any other trigger resets to "now".
      final delay = request.trigger?.kind == NotificationTriggerKind.delaySeconds ? request.trigger!.valueI64 : 0;
      _delaySeconds = kComposerDelays.contains(delay) ? delay : 0;
    });
  }

  Widget _field(String key, TextEditingController controller, String label) => TextField(
        key: Key(key),
        controller: controller,
        decoration: InputDecoration(labelText: label, border: const OutlineInputBorder(), isDense: true),
      );

  @override
  Widget build(BuildContext context) {
    final caps = _controller.capabilities;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Text('Compose', style: Theme.of(context).textTheme.titleMedium),
            const SizedBox(height: 12),
            Row(children: <Widget>[
              Expanded(child: _field('field-id', _id, 'ID')),
              const SizedBox(width: 8),
              Expanded(flex: 2, child: _field('field-title', _title, 'Title')),
            ]),
            const SizedBox(height: 8),
            _field('field-body', _body, 'Body'),
            const SizedBox(height: 8),
            Row(children: <Widget>[
              Expanded(child: _field('field-subtitle', _subtitle, 'Subtitle')),
              const SizedBox(width: 8),
              Expanded(child: _field('field-url', _url, 'Deep link URL')),
            ]),
            const SizedBox(height: 8),
            _field('field-data', _data, 'Metadata (key=value, …)'),
            const SizedBox(height: 8),
            Wrap(spacing: 16, runSpacing: 4, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
              DropdownButton<NotificationUrgency>(
                key: const Key('dropdown-urgency'),
                value: _urgency,
                items: <DropdownMenuItem<NotificationUrgency>>[
                  for (final u in NotificationUrgency.values)
                    DropdownMenuItem(value: u, child: Text('Urgency: ${urgencyLabel(u)}')),
                ],
                onChanged: (u) => setState(() => _urgency = u ?? _urgency),
              ),
              DropdownButton<ComposerActions>(
                key: const Key('dropdown-actions'),
                value: _actions,
                items: <DropdownMenuItem<ComposerActions>>[
                  for (final a in ComposerActions.values) DropdownMenuItem(value: a, child: Text(a.label)),
                ],
                onChanged: (a) => setState(() => _actions = a ?? _actions),
              ),
              DropdownButton<int>(
                key: const Key('dropdown-delay'),
                value: _delaySeconds,
                items: <DropdownMenuItem<int>>[
                  for (final s in kComposerDelays)
                    DropdownMenuItem(value: s, child: Text(s == 0 ? 'Deliver now' : 'Deliver in ${s}s')),
                ],
                onChanged: caps.supportsScheduling ? (s) => setState(() => _delaySeconds = s ?? 0) : null,
              ),
              Row(mainAxisSize: MainAxisSize.min, children: <Widget>[
                const Text('Silent'),
                Switch(key: const Key('switch-silent'), value: _silent, onChanged: (v) => setState(() => _silent = v)),
              ]),
              if (caps.supportsChannels)
                Row(mainAxisSize: MainAxisSize.min, children: <Widget>[
                  const Text('Showcase channel'),
                  Switch(
                    key: const Key('switch-channel'),
                    value: _useChannel,
                    onChanged: (v) => setState(() => _useChannel = v),
                  ),
                ]),
            ]),
            const SizedBox(height: 8),
            Wrap(spacing: 8, runSpacing: 8, children: <Widget>[
              FilledButton(
                key: const Key('btn-send'),
                onPressed: () => _controller.send(_draft()),
                child: Text(_delaySeconds > 0 ? 'Schedule' : 'Send now'),
              ),
              OutlinedButton(
                key: const Key('btn-validate'),
                onPressed: () => _controller.validateDraft(_draft()),
                child: const Text('Validate only'),
              ),
            ]),
            const Divider(height: 24),
            Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
              const Text('Presets:'),
              for (final preset in kNotificationShowcasePresets)
                ActionChip(
                  key: Key(preset.keyName),
                  label: Text(preset.label),
                  onPressed: () {
                    _applyPreset(preset.request);
                    _controller.send(preset.request);
                  },
                ),
            ]),
            const SizedBox(height: 8),
            Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
              const Text('Policy probes:'),
              ActionChip(
                key: const Key('probe-invalid-id'),
                label: const Text('ID with spaces'),
                onPressed: () => _controller.send(notificationRequest('bad id', 'Invalid')),
              ),
              ActionChip(
                key: const Key('probe-script-url'),
                label: const Text('javascript: URL'),
                onPressed: () => _controller.send(notificationRequest('probe', 'T', url: 'javascript:alert(1)')),
              ),
              ActionChip(
                key: const Key('probe-too-many-actions'),
                label: const Text('Too many actions'),
                onPressed: () => _controller.send(notificationRequest(
                  'probe',
                  'T',
                  actions: List<NotificationAction>.generate(
                    NvNotificationsPolicy.maxNotificationActions + 1,
                    (i) => notificationButton('a$i', 'Action $i'),
                  ),
                )),
              ),
            ]),
          ],
        ),
      ),
    );
  }
}

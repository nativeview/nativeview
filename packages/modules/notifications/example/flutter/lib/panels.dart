import 'package:flutter/material.dart';
import 'package:nativeview_notifications_flutter/nativeview_notifications_flutter.dart';

import 'controller.dart';
import 'presets.dart';

class _Section extends StatelessWidget {
  const _Section({required this.title, required this.children, this.trailing});

  final String title;
  final List<Widget> children;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) => Card(
        child: Padding(
          padding: const EdgeInsets.all(16),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: <Widget>[
            Row(children: <Widget>[
              Expanded(child: Text(title, style: Theme.of(context).textTheme.titleMedium)),
              if (trailing != null) trailing!,
            ]),
            const SizedBox(height: 12),
            ...children,
          ]),
        ),
      );
}

/// Host capabilities and permission.
class CapabilitiesCard extends StatelessWidget {
  const CapabilitiesCard({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final caps = controller.capabilities;
    return _Section(title: 'Host capabilities', children: <Widget>[
      Wrap(spacing: 6, runSpacing: 6, children: <Widget>[
        for (final (label, supported) in capabilityFlags(caps))
          Chip(
            key: Key('cap-$label'),
            avatar: Icon(supported ? Icons.check_circle : Icons.remove_circle_outline, size: 18),
            label: Text(label),
          ),
      ]),
      const SizedBox(height: 8),
      Text(
        'Up to ${caps.maxActions} actions, ${caps.maxAttachments} attachments · '
        'push transport: ${transportLabel(caps.pushTransport)}',
        key: const Key('caps-limits'),
      ),
      const SizedBox(height: 12),
      Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
        Text('Permission: ${permissionLabel(controller.permission)}', key: const Key('badge-permission')),
        FilledButton(
          key: const Key('btn-request-permission'),
          onPressed: controller.requestPermission,
          child: const Text('Request permission'),
        ),
        OutlinedButton(key: const Key('btn-refresh'), onPressed: controller.refresh, child: const Text('Refresh')),
      ]),
    ]);
  }
}

/// Local time of an epoch-ms fire date, or null when absent / outside `DateTime`'s range.
String? _fireTime(int? unixMs) {
  const maxMs = 8640000000000000;
  if (unixMs == null || unixMs.abs() > maxMs) return null;
  return '${DateTime.fromMillisecondsSinceEpoch(unixMs).toLocal()}';
}

List<NotificationAction> _actionsOf(InMemoryNotificationsAdapter memory, String id) =>
    memory.activeNotifications.where((n) => n.id == id).firstOrNull?.actions ?? const <NotificationAction>[];

/// Index of the notification's inline-reply action, if it has one.
int? _replyIndex(InMemoryNotificationsAdapter memory, String id) {
  final index = _actionsOf(memory, id).indexWhere((a) => a.kind == NotificationActionKind.textInput);
  return index < 0 ? null : index;
}

/// Pending schedules, delivered notifications, and simulator interactions.
class DeliveryCard extends StatelessWidget {
  const DeliveryCard({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final sim = controller.isSimulator;
    return _Section(
      title: 'Pending ${controller.pending.length} · Delivered ${controller.delivered.length}',
      trailing: Wrap(spacing: 8, children: <Widget>[
        TextButton(key: const Key('btn-reload'), onPressed: controller.reloadLists, child: const Text('Reload')),
        TextButton(key: const Key('btn-cancel-all'), onPressed: controller.cancelAll, child: const Text('Cancel all')),
      ]),
      children: <Widget>[
        for (final p in controller.pending)
          ListTile(
            key: Key('pending-${p.id}'),
            dense: true,
            contentPadding: EdgeInsets.zero,
            leading: const Icon(Icons.schedule),
            title: Text('${p.title} [${p.id}]'),
            subtitle: Text(<String>[
              if (_fireTime(p.nextFireUnixMs) case final at?) 'fires $at',
              if (p.repeats) 'repeats',
              if (p.channelId != null) 'channel ${p.channelId}',
            ].join(' · ')),
            trailing: Wrap(spacing: 4, children: <Widget>[
              if (sim)
                TextButton(
                  key: Key('sim-fire-${p.id}'),
                  onPressed: () => controller.simulate((m) => m.simulateFirePending(p.id)),
                  child: const Text('Fire now'),
                ),
              IconButton(
                key: Key('cancel-${p.id}'),
                icon: const Icon(Icons.close),
                onPressed: () => controller.cancel(p.id),
              ),
            ]),
          ),
        for (final id in controller.delivered)
          ListTile(
            key: Key('delivered-$id'),
            dense: true,
            contentPadding: EdgeInsets.zero,
            leading: const Icon(Icons.notifications_active_outlined),
            title: Text(id),
            trailing: Wrap(spacing: 4, children: <Widget>[
              if (sim) ...<Widget>[
                TextButton(
                  key: Key('sim-click-$id'),
                  onPressed: () => controller.simulate(
                    (m) => m.simulateClick(id, actionIndex: _actionsOf(m, id).isEmpty ? null : 0),
                  ),
                  child: const Text('Tap'),
                ),
                if (_replyIndex(controller.memory, id) case final reply?)
                  TextButton(
                    key: Key('sim-reply-$id'),
                    onPressed: () => controller.simulate((m) => m.simulateReply(id, reply, 'Sounds good')),
                    child: const Text('Reply'),
                  ),
                TextButton(
                  key: Key('sim-dismiss-$id'),
                  onPressed: () => controller.simulate((m) => m.simulateDismiss(id)),
                  child: const Text('Dismiss'),
                ),
              ],
              TextButton(key: Key('cancel-$id'), onPressed: () => controller.cancel(id), child: const Text('Cancel')),
            ]),
          ),
        if (controller.pending.isEmpty && controller.delivered.isEmpty) const Text('Nothing pending or delivered.'),
      ],
    );
  }
}

/// Channel, badge, foreground presentation, and remote push settings.
class SettingsCard extends StatelessWidget {
  const SettingsCard({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final caps = controller.capabilities;
    final policy = controller.presentation;
    final reg = controller.registration;
    ForegroundPresentation edit({bool? banner, bool? sound, bool? badge, bool? list}) => ForegroundPresentation(
          showBanner: banner ?? policy.showBanner,
          playSound: sound ?? policy.playSound,
          updateBadge: badge ?? policy.updateBadge,
          addToList: list ?? policy.addToList,
        );
    Widget toggle(String key, String label, bool value, ForegroundPresentation Function(bool) next) => FilterChip(
          key: Key(key),
          label: Text(label),
          selected: value,
          onSelected: caps.supportsForegroundPolicy ? (v) => controller.setPresentation(next(v)) : null,
        );
    return _Section(title: 'Settings', children: <Widget>[
      Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
        Text('Channel "$kShowcaseChannelId": ${controller.channelCreated ? 'created' : 'not created'}'),
        OutlinedButton(
          key: const Key('btn-create-channel'),
          onPressed: caps.supportsChannels ? controller.createChannel : null,
          child: const Text('Create / update'),
        ),
        TextButton(
          key: const Key('btn-delete-channel'),
          onPressed: caps.supportsChannels ? controller.deleteChannel : null,
          child: const Text('Delete'),
        ),
      ]),
      const SizedBox(height: 8),
      Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
        Text('Badge: ${controller.badge ?? 'none'}', key: const Key('label-badge')),
        for (final n in const <int>[1, 5, 99])
          OutlinedButton(
            key: Key('btn-badge-$n'),
            onPressed: caps.supportsAppBadge ? () => controller.setBadge(n) : null,
            child: Text('$n'),
          ),
        TextButton(
          key: const Key('btn-badge-clear'),
          onPressed: caps.supportsAppBadge ? () => controller.setBadge(null) : null,
          child: const Text('Clear'),
        ),
      ]),
      const SizedBox(height: 8),
      Wrap(spacing: 6, runSpacing: 6, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
        const Text('While in foreground:'),
        toggle('fg-banner', 'Banner', policy.showBanner, (v) => edit(banner: v)),
        toggle('fg-sound', 'Sound', policy.playSound, (v) => edit(sound: v)),
        toggle('fg-badge', 'Badge', policy.updateBadge, (v) => edit(badge: v)),
        toggle('fg-list', 'List', policy.addToList, (v) => edit(list: v)),
      ]),
      const SizedBox(height: 8),
      Wrap(spacing: 8, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
        Text(
          reg == null ? 'Push: not registered' : 'Push: ${transportLabel(reg.transport)} ${reg.token}',
          key: const Key('label-push'),
        ),
        OutlinedButton(
          key: const Key('btn-register-push'),
          onPressed: caps.supportsRemotePush ? controller.registerPush : null,
          child: const Text('Register'),
        ),
        TextButton(
          key: const Key('btn-unregister-push'),
          onPressed: reg != null ? controller.unregisterPush : null,
          child: const Text('Unregister'),
        ),
        if (controller.isSimulator)
          TextButton(
            key: const Key('sim-push'),
            onPressed: () => controller.simulate((m) => m.simulatePushReceived(const PushMessageRecord(
                  id: 'push-1',
                  title: 'Inbox',
                  body: '2 new messages',
                  url: 'showcase://inbox',
                  silent: false,
                  data: <NotificationDataEntry>[NotificationDataEntry(key: 'unread', value: '2')],
                  receivedUnixMs: 0,
                ))),
            child: const Text('Simulate push'),
          ),
      ]),
    ]);
  }
}

/// Live log of interaction, push, and token events.
class EventLogCard extends StatelessWidget {
  const EventLogCard({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  Widget build(BuildContext context) {
    final events = controller.eventLog;
    return _Section(
      title: 'Event log',
      trailing: Wrap(spacing: 8, children: <Widget>[
        TextButton(key: const Key('btn-poll-events'), onPressed: controller.pollEvents, child: const Text('Poll')),
        TextButton(
          key: const Key('btn-clear-events'),
          onPressed: events.isEmpty ? null : controller.clearEventLog,
          child: const Text('Clear'),
        ),
      ]),
      children: <Widget>[
        if (events.isEmpty) const Text('Tap a notification, an action, or reply inline to see events here.'),
        for (final e in events)
          Padding(
            key: Key('event-row-${e.sequence}'),
            padding: const EdgeInsets.symmetric(vertical: 3),
            child: SelectableText('#${e.sequence} ${e.summary}'),
          ),
      ],
    );
  }
}

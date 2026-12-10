import 'dart:async';

import 'package:flutter/material.dart';
import 'package:nativeview_notifications_dart/web.dart';

import 'composer.dart';
import 'controller.dart';

/// Interactive Flutter screen exercising `nativeview_notifications_flutter` and
/// `nativeview_notifications_dart` permission flows, scheduling, cancellation, policy validation,
/// and live event inspection.
class NotificationsShowcaseScreen extends StatefulWidget {
  const NotificationsShowcaseScreen({
    super.key,
    required this.controller,
  });

  final NotificationsShowcaseController controller;

  @override
  State<NotificationsShowcaseScreen> createState() => _NotificationsShowcaseScreenState();
}

class _NotificationsShowcaseScreenState extends State<NotificationsShowcaseScreen> {
  final TextEditingController _idController = TextEditingController(text: 'notif-1');
  final TextEditingController _titleController = TextEditingController(text: 'Build Finished');
  final TextEditingController _bodyController =
      TextEditingController(text: 'All Dart and Flutter checks passed.');
  final TextEditingController _subtitleController = TextEditingController(text: 'Workspace CI');
  final TextEditingController _tagController = TextEditingController(text: 'builds');
  final TextEditingController _cancelIdController = TextEditingController();
  final List<TextEditingController> _actionControllers = <TextEditingController>[
    TextEditingController(text: 'Open'),
    TextEditingController(text: 'Dismiss'),
  ];

  /// Action templates (id, kind, flags) paired index-for-index with [_actionControllers], whose
  /// text supplies the edited label.
  final List<NotificationAction> _actionTemplates = <NotificationAction>[
    notificationButton('open', 'Open'),
    notificationButton('dismiss', 'Dismiss', foreground: false),
  ];
  final Set<TextEditingController> _pendingDispose = <TextEditingController>{};

  NotificationUrgency _urgency = NotificationUrgency.normal;
  bool _silent = false;
  int _delaySeconds = 0;

  NotificationsShowcaseController get _controller => widget.controller;

  @override
  void initState() {
    super.initState();
    unawaited(_controller.checkPermission());
  }

  @override
  void dispose() {
    _idController.dispose();
    _titleController.dispose();
    _bodyController.dispose();
    _subtitleController.dispose();
    _tagController.dispose();
    _cancelIdController.dispose();
    for (final c in _actionControllers) {
      c.dispose();
    }
    for (final c in _pendingDispose) {
      c.dispose();
    }
    _pendingDispose.clear();
    super.dispose();
  }

  void _deferDispose(TextEditingController controller) {
    _pendingDispose.add(controller);
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_pendingDispose.remove(controller)) {
        controller.dispose();
      }
    });
  }

  NotificationRequest _buildDraft() {
    final subtitle = _subtitleController.text.isEmpty ? null : _subtitleController.text;
    final tag = _tagController.text.isEmpty ? null : _tagController.text;
    return notificationRequest(
      _idController.text,
      _titleController.text,
      body: _bodyController.text,
      subtitle: subtitle,
      tag: tag,
      urgency: _urgency,
      silent: _silent,
      actions: <NotificationAction>[
        for (var i = 0; i < _actionTemplates.length; i++)
          NotificationAction(
            id: _actionTemplates[i].id,
            label: _actionControllers[i].text,
            kind: _actionTemplates[i].kind,
            destructive: _actionTemplates[i].destructive,
            foreground: _actionTemplates[i].foreground,
            inputPlaceholder: _actionTemplates[i].inputPlaceholder,
            submitLabel: _actionTemplates[i].submitLabel,
          ),
      ],
    );
  }

  void _applyRequestToForm(NotificationRequest request, {int delaySeconds = 0}) {
    _idController.text = request.id;
    _titleController.text = request.title;
    _bodyController.text = request.body;
    _subtitleController.text = request.subtitle ?? '';
    _tagController.text = request.tag ?? '';

    final labels = request.actions.map((a) => a.label).toList(growable: false);
    _actionTemplates
      ..clear()
      ..addAll(request.actions);
    final shared = _actionControllers.length < labels.length
        ? _actionControllers.length
        : labels.length;
    for (var i = 0; i < shared; i++) {
      _actionControllers[i].text = labels[i];
    }
    for (var i = shared; i < labels.length; i++) {
      _actionControllers.add(TextEditingController(text: labels[i]));
    }
    final excess = _actionControllers.length > labels.length
        ? _actionControllers.sublist(labels.length)
        : const <TextEditingController>[];
    if (excess.isNotEmpty) {
      _actionControllers.removeRange(labels.length, _actionControllers.length);
    }

    setState(() {
      _urgency = request.urgency;
      _silent = request.silent;
      _delaySeconds = delaySeconds;
    });
    for (final c in excess) {
      _deferDispose(c);
    }
  }

  void _addActionField() {
    if (_actionControllers.length >= NvNotificationsPolicy.maxNotificationActions) {
      return;
    }
    var serial = _actionControllers.length + 1;
    while (_actionTemplates.any((a) => a.id == 'action-$serial')) {
      serial++;
    }
    setState(() {
      _actionTemplates.add(notificationButton('action-$serial', 'Action $serial'));
      _actionControllers.add(TextEditingController(text: 'Action $serial'));
    });
  }

  void _removeActionField(int index) {
    if (index < 0 || index >= _actionControllers.length) return;
    final removed = _actionControllers.removeAt(index);
    _actionTemplates.removeAt(index);
    setState(() {});
    _deferDispose(removed);
  }

  Future<void> _triggerOversizedTitleProbe() async {
    final oversized = notificationRequest(
      'probe-oversized-title',
      'T' * (NvNotificationsPolicy.maxNotificationTitleBytes + 1),
      body: 'Title exceeds NvNotificationsPolicy.maxNotificationTitleBytes.',
    );
    _applyRequestToForm(oversized);
    await _controller.scheduleOrShow(oversized);
  }

  Future<void> _triggerTooManyActionsProbe() async {
    final tooMany = notificationRequest(
      'probe-too-many-actions',
      'Too Many Actions',
      body: 'Exceeds NvNotificationsPolicy.maxNotificationActions.',
      actions: List<NotificationAction>.generate(
        NvNotificationsPolicy.maxNotificationActions + 1,
        (i) => notificationButton('action-${i + 1}', 'Action ${i + 1}'),
      ),
    );
    _applyRequestToForm(tooMany);
    await _controller.scheduleOrShow(tooMany);
  }

  Future<void> _triggerInvalidIdProbe() async {
    final invalid = notificationRequest(
      'bad id with spaces',
      'Invalid ID Probe',
      body: 'Identifiers cannot contain whitespace.',
    );
    _applyRequestToForm(invalid);
    await _controller.scheduleOrShow(invalid);
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('NativeView Notifications (Flutter)'),
      ),
      body: AnimatedBuilder(
        animation: _controller,
        builder: (context, _) {
          return SingleChildScrollView(
            padding: const EdgeInsets.all(16),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: <Widget>[
                _buildStatusHeader(context),
                if (_controller.lastError != null) ...<Widget>[
                  const SizedBox(height: 12),
                  _buildErrorBanner(context, _controller.lastError!),
                ],
                const SizedBox(height: 16),
                _buildPermissionCard(),
                const SizedBox(height: 16),
                NotificationComposerCard(
                  idController: _idController,
                  titleController: _titleController,
                  bodyController: _bodyController,
                  subtitleController: _subtitleController,
                  tagController: _tagController,
                  actionControllers: _actionControllers,
                  urgency: _urgency,
                  silent: _silent,
                  delaySeconds: _delaySeconds,
                  onUrgencyChanged: (next) => setState(() => _urgency = next),
                  onSilentChanged: (v) => setState(() => _silent = v),
                  onDelayChanged: (s) => setState(() => _delaySeconds = s),
                  onAddAction: _addActionField,
                  onRemoveAction: _removeActionField,
                  onSend: () => unawaited(
                    _controller.scheduleOrShow(_buildDraft(), delaySeconds: _delaySeconds),
                  ),
                  onValidate: () => _controller.validateDraft(_buildDraft()),
                  onPresetSelected: (preset) {
                    _applyRequestToForm(preset.request, delaySeconds: preset.delaySeconds);
                    unawaited(
                      _controller.scheduleOrShow(
                        preset.request,
                        delaySeconds: preset.delaySeconds,
                      ),
                    );
                  },
                  onInvalidIdProbe: () => unawaited(_triggerInvalidIdProbe()),
                  onOversizedTitleProbe: () => unawaited(_triggerOversizedTitleProbe()),
                  onTooManyActionsProbe: () => unawaited(_triggerTooManyActionsProbe()),
                ),
                const SizedBox(height: 16),
                _buildActiveCard(),
                const SizedBox(height: 16),
                _buildEventLogCard(),
              ],
            ),
          );
        },
      ),
    );
  }

  Widget _buildStatusHeader(BuildContext context) {
    final colorScheme = Theme.of(context).colorScheme;
    return Wrap(
      spacing: 8,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: <Widget>[
        SegmentedButton<NotificationsDriverMode>(
          key: const Key('driver-mode-toggle'),
          segments: const <ButtonSegment<NotificationsDriverMode>>[
            ButtonSegment<NotificationsDriverMode>(
              value: NotificationsDriverMode.nativePlugin,
              label: Text('Native Plugin'),
            ),
            ButtonSegment<NotificationsDriverMode>(
              value: NotificationsDriverMode.inMemorySimulator,
              label: Text('In-Memory Simulator'),
            ),
          ],
          selected: <NotificationsDriverMode>{_controller.driverMode},
          onSelectionChanged: (selection) =>
              unawaited(_controller.switchDriverMode(selection.first)),
        ),
        Chip(
          key: const Key('badge-permission'),
          label: Text('Permission: ${permissionLabel(_controller.permission)}'),
          backgroundColor: _controller.permission == NotificationPermission.granted
              ? colorScheme.primaryContainer
              : colorScheme.surfaceContainerHighest,
        ),
        Chip(
          key: const Key('badge-active'),
          label: Text('Active: ${_controller.activeNotifications.length}'),
        ),
        Chip(
          key: const Key('badge-scheduled'),
          label: Text('Scheduled: ${_controller.pendingDelayedIds.length}'),
        ),
        Chip(
          key: const Key('badge-events'),
          label: Text('Events: ${_controller.eventLog.length}'),
        ),
        Text(
          _controller.lastOperation,
          key: const Key('status-last-op'),
          style: Theme.of(context).textTheme.bodySmall,
        ),
      ],
    );
  }

  Widget _buildErrorBanner(BuildContext context, String message) {
    return Container(
      key: const Key('status-error-banner'),
      padding: const EdgeInsets.all(12),
      decoration: BoxDecoration(
        color: Theme.of(context).colorScheme.errorContainer,
        borderRadius: BorderRadius.circular(8),
      ),
      child: Text(
        message,
        style: TextStyle(color: Theme.of(context).colorScheme.onErrorContainer),
      ),
    );
  }

  Widget _buildPermissionCard() {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            const Text('Authorization', style: TextStyle(fontWeight: FontWeight.w600)),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                OutlinedButton(
                  key: const Key('btn-check-permission'),
                  onPressed: () => unawaited(_controller.checkPermission()),
                  child: const Text('Check Permission'),
                ),
                FilledButton(
                  key: const Key('btn-request-permission'),
                  onPressed: () => unawaited(_controller.requestPermission()),
                  child: const Text('Request Permission'),
                ),
                Text('Delivered total: ${_controller.deliveredCount}'),
              ],
            ),
          ],
        ),
      ),
    );
  }

  Widget _buildActiveCard() {
    final active = _controller.activeNotifications;
    final scheduled = _controller.pendingDelayedIds;
    final hasSimulator = _controller.simulator != null;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            const Text('Active & Scheduled', style: TextStyle(fontWeight: FontWeight.w600)),
            const SizedBox(height: 12),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('field-cancel-id'),
                    controller: _cancelIdController,
                    decoration: const InputDecoration(
                      labelText: 'Cancel by ID',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  key: const Key('btn-cancel-id'),
                  onPressed: () => unawaited(
                    _controller.cancelNotification(_cancelIdController.text),
                  ),
                  child: const Text('Cancel ID'),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  key: const Key('btn-cancel-all'),
                  onPressed: () => unawaited(_controller.cancelAll()),
                  child: const Text('Cancel All'),
                ),
              ],
            ),
            if (scheduled.isNotEmpty) ...<Widget>[
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                children: <Widget>[
                  for (final id in scheduled)
                    InputChip(
                      key: Key('scheduled-$id'),
                      label: Text('Pending: $id'),
                      onDeleted: () => unawaited(_controller.cancelNotification(id)),
                    ),
                ],
              ),
            ],
            const SizedBox(height: 10),
            if (active.isEmpty)
              const Text('No active notifications.')
            else
              for (final item in active)
                ListTile(
                  key: Key('active-${item.id}'),
                  contentPadding: EdgeInsets.zero,
                  title: Text('${item.title} [${item.id}]'),
                  subtitle: Text(
                    item.actions.isEmpty
                        ? item.body
                        : '${item.body} • Actions: ${item.actions.map((a) => a.label).join(', ')}',
                  ),
                  trailing: Wrap(
                    spacing: 4,
                    children: <Widget>[
                      if (hasSimulator) ...<Widget>[
                        TextButton(
                          key: Key('sim-click-${item.id}'),
                          onPressed: () => unawaited(
                            _controller.simulateAndPoll(
                              id: item.id,
                              kind: NotificationEventKind.clicked,
                              actionIndex: item.actions.isNotEmpty ? 0 : null,
                            ),
                          ),
                          child: const Text('Click'),
                        ),
                        TextButton(
                          key: Key('sim-dismiss-${item.id}'),
                          onPressed: () => unawaited(
                            _controller.simulateAndPoll(
                              id: item.id,
                              kind: NotificationEventKind.dismissed,
                            ),
                          ),
                          child: const Text('Dismiss'),
                        ),
                      ],
                      TextButton(
                        key: Key('cancel-${item.id}'),
                        onPressed: () => unawaited(_controller.cancelNotification(item.id)),
                        child: const Text('Cancel'),
                      ),
                    ],
                  ),
                ),
          ],
        ),
      ),
    );
  }

  Widget _buildEventLogCard() {
    final events = _controller.eventLog;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                const Text('Live Event Log', style: TextStyle(fontWeight: FontWeight.w600)),
                Wrap(
                  spacing: 8,
                  children: <Widget>[
                    OutlinedButton(
                      key: const Key('btn-poll-events'),
                      onPressed: () => unawaited(_controller.pollEvents()),
                      child: const Text('Poll Events'),
                    ),
                    TextButton(
                      key: const Key('btn-clear-events'),
                      onPressed: events.isEmpty ? null : _controller.clearEventLog,
                      child: const Text('Clear'),
                    ),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 8),
            if (events.isEmpty)
              const Text('No events polled yet.')
            else
              for (final entry in events)
                Padding(
                  key: Key('event-row-${entry.sequence}'),
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  child: Text('#${entry.sequence} ${entry.summary}'),
                ),
          ],
        ),
      ),
    );
  }
}

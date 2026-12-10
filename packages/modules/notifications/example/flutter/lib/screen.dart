import 'dart:async';

import 'package:flutter/material.dart';

import 'composer.dart';
import 'controller.dart';
import 'panels.dart';

/// Showcase screen for `nativeview_notifications_flutter`: capabilities, permission, composing and
/// scheduling, channels, badge, foreground presentation, push registration, and the event log.
class NotificationsShowcaseScreen extends StatefulWidget {
  const NotificationsShowcaseScreen({super.key, required this.controller});

  final NotificationsShowcaseController controller;

  @override
  State<NotificationsShowcaseScreen> createState() => _NotificationsShowcaseScreenState();
}

class _NotificationsShowcaseScreenState extends State<NotificationsShowcaseScreen> with WidgetsBindingObserver {
  NotificationsShowcaseController get _controller => widget.controller;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addObserver(this);
    unawaited(_controller.refresh());
  }

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }

  /// Taps that bring the app back to the foreground are queued natively; drain them on resume.
  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (state == AppLifecycleState.resumed) unawaited(_controller.pollEvents());
  }

  @override
  Widget build(BuildContext context) {
    final colors = Theme.of(context).colorScheme;
    return Scaffold(
      appBar: AppBar(title: const Text('Notifications')),
      body: ListenableBuilder(
        listenable: _controller,
        builder: (context, _) => SingleChildScrollView(
          padding: const EdgeInsets.all(16),
          child: Column(crossAxisAlignment: CrossAxisAlignment.stretch, children: <Widget>[
            Wrap(spacing: 12, runSpacing: 8, crossAxisAlignment: WrapCrossAlignment.center, children: <Widget>[
              SegmentedButton<NotificationsDriverMode>(
                key: const Key('driver-mode-toggle'),
                segments: <ButtonSegment<NotificationsDriverMode>>[
                  for (final mode in NotificationsDriverMode.values)
                    ButtonSegment<NotificationsDriverMode>(value: mode, label: Text(mode.label)),
                ],
                selected: <NotificationsDriverMode>{_controller.driverMode},
                onSelectionChanged: (selection) => _controller.switchDriverMode(selection.first),
              ),
              Text(_controller.lastOperation, key: const Key('status-last-op')),
            ]),
            if (_controller.lastError case final error?) ...<Widget>[
              const SizedBox(height: 12),
              Container(
                key: const Key('status-error-banner'),
                padding: const EdgeInsets.all(12),
                decoration: BoxDecoration(color: colors.errorContainer, borderRadius: BorderRadius.circular(8)),
                child: Text(error, style: TextStyle(color: colors.onErrorContainer)),
              ),
            ],
            const SizedBox(height: 12),
            CapabilitiesCard(controller: _controller),
            NotificationComposerCard(controller: _controller),
            DeliveryCard(controller: _controller),
            SettingsCard(controller: _controller),
            EventLogCard(controller: _controller),
          ]),
        ),
      ),
    );
  }
}

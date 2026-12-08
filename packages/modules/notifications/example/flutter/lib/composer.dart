import 'package:flutter/material.dart';
import 'package:nativeview_notifications_dart/web.dart';

import 'controller.dart';

/// Compose, preset, and policy validation probe card for the Flutter notifications showcase.
class NotificationComposerCard extends StatelessWidget {
  const NotificationComposerCard({
    super.key,
    required this.idController,
    required this.titleController,
    required this.bodyController,
    required this.subtitleController,
    required this.tagController,
    required this.actionControllers,
    required this.urgency,
    required this.silent,
    required this.delaySeconds,
    required this.onUrgencyChanged,
    required this.onSilentChanged,
    required this.onDelayChanged,
    required this.onAddAction,
    required this.onRemoveAction,
    required this.onSend,
    required this.onValidate,
    required this.onPresetSelected,
    required this.onInvalidIdProbe,
    required this.onOversizedTitleProbe,
    required this.onTooManyActionsProbe,
  });

  final TextEditingController idController;
  final TextEditingController titleController;
  final TextEditingController bodyController;
  final TextEditingController subtitleController;
  final TextEditingController tagController;
  final List<TextEditingController> actionControllers;
  final NotificationUrgency urgency;
  final bool silent;
  final int delaySeconds;
  final ValueChanged<NotificationUrgency> onUrgencyChanged;
  final ValueChanged<bool> onSilentChanged;
  final ValueChanged<int> onDelayChanged;
  final VoidCallback onAddAction;
  final ValueChanged<int> onRemoveAction;
  final VoidCallback onSend;
  final VoidCallback onValidate;
  final ValueChanged<NotificationShowcasePreset> onPresetSelected;
  final VoidCallback onInvalidIdProbe;
  final VoidCallback onOversizedTitleProbe;
  final VoidCallback onTooManyActionsProbe;

  @override
  Widget build(BuildContext context) {
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            const Text('Compose & Schedule', style: TextStyle(fontWeight: FontWeight.w600)),
            const SizedBox(height: 12),
            TextField(
              key: const Key('field-id'),
              controller: idController,
              decoration: const InputDecoration(
                labelText: 'Notification ID (<= ${NvNotificationsPolicy.maxNotificationIdBytes}B)',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-title'),
              controller: titleController,
              decoration: const InputDecoration(
                labelText: 'Title (<= ${NvNotificationsPolicy.maxNotificationTitleBytes}B)',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            TextField(
              key: const Key('field-body'),
              controller: bodyController,
              decoration: const InputDecoration(
                labelText: 'Body (<= ${NvNotificationsPolicy.maxNotificationBodyBytes}B)',
                border: OutlineInputBorder(),
                isDense: true,
              ),
            ),
            const SizedBox(height: 10),
            Row(
              children: <Widget>[
                Expanded(
                  child: TextField(
                    key: const Key('field-subtitle'),
                    controller: subtitleController,
                    decoration: const InputDecoration(
                      labelText: 'Subtitle (optional)',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
                const SizedBox(width: 10),
                Expanded(
                  child: TextField(
                    key: const Key('field-tag'),
                    controller: tagController,
                    decoration: const InputDecoration(
                      labelText: 'Tag (optional)',
                      border: OutlineInputBorder(),
                      isDense: true,
                    ),
                  ),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 16,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                DropdownButton<NotificationUrgency>(
                  key: const Key('dropdown-urgency'),
                  value: urgency,
                  items: NotificationUrgency.values
                      .map(
                        (u) => DropdownMenuItem<NotificationUrgency>(
                          value: u,
                          child: Text('Urgency: ${urgencyLabel(u)}'),
                        ),
                      )
                      .toList(growable: false),
                  onChanged: (next) {
                    if (next != null) onUrgencyChanged(next);
                  },
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Silent'),
                    Switch(
                      key: const Key('switch-silent'),
                      value: silent,
                      onChanged: onSilentChanged,
                    ),
                  ],
                ),
                DropdownButton<int>(
                  key: const Key('dropdown-delay'),
                  value: delaySeconds,
                  items: const <int>[0, 2, 5]
                      .map(
                        (s) => DropdownMenuItem<int>(
                          value: s,
                          child: Text(s == 0 ? 'Delay: Instant' : 'Delay: ${s}s'),
                        ),
                      )
                      .toList(growable: false),
                  onChanged: (next) {
                    if (next != null) onDelayChanged(next);
                  },
                ),
              ],
            ),
            const SizedBox(height: 12),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text(
                  'Action Buttons (${actionControllers.length}/${NvNotificationsPolicy.maxNotificationActionLabels})',
                  style: const TextStyle(fontWeight: FontWeight.w500),
                ),
                TextButton(
                  key: const Key('btn-add-action'),
                  onPressed: actionControllers.length >=
                          NvNotificationsPolicy.maxNotificationActionLabels
                      ? null
                      : onAddAction,
                  child: const Text('Add Action'),
                ),
              ],
            ),
            for (var i = 0; i < actionControllers.length; i++)
              Padding(
                padding: const EdgeInsets.only(bottom: 8),
                child: Row(
                  children: <Widget>[
                    Expanded(
                      child: TextField(
                        key: Key('field-action-$i'),
                        controller: actionControllers[i],
                        decoration: InputDecoration(
                          labelText: 'Action #${i + 1}',
                          border: const OutlineInputBorder(),
                          isDense: true,
                        ),
                      ),
                    ),
                    IconButton(
                      key: Key('btn-remove-action-$i'),
                      onPressed: () => onRemoveAction(i),
                      icon: const Icon(Icons.close),
                    ),
                  ],
                ),
              ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton(
                  key: const Key('btn-send'),
                  onPressed: onSend,
                  child: Text(delaySeconds > 0 ? 'Schedule (+${delaySeconds}s)' : 'Send Now'),
                ),
                OutlinedButton(
                  key: const Key('btn-validate'),
                  onPressed: onValidate,
                  child: const Text('Validate Only'),
                ),
              ],
            ),
            const Divider(height: 24),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                const Text('Presets:'),
                for (final preset in kNotificationShowcasePresets)
                  ActionChip(
                    key: Key(preset.keyName),
                    label: Text(preset.label),
                    onPressed: () => onPresetSelected(preset),
                  ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                const Text('Validation Probes:'),
                ActionChip(
                  key: const Key('probe-invalid-id'),
                  label: const Text('Invalid ID'),
                  onPressed: onInvalidIdProbe,
                ),
                ActionChip(
                  key: const Key('probe-oversized-title'),
                  label: const Text('Oversized Title'),
                  onPressed: onOversizedTitleProbe,
                ),
                ActionChip(
                  key: const Key('probe-too-many-actions'),
                  label: const Text('Too Many Actions'),
                  onPressed: onTooManyActionsProbe,
                ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

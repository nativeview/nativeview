/// Interactive Material 3 Flutter showcase app exercising `nativeview_haptics_dart`.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_haptics_dart/nativeview_haptics_dart.dart';

import 'controller.dart';
import 'presets.dart';

/// Root Flutter application wrapping [HapticsShowcaseScreen].
final class HapticsShowcaseApp extends StatelessWidget {
  const HapticsShowcaseApp({super.key, this.controller});

  final HapticsShowcaseController? controller;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Haptics Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        brightness: Brightness.dark,
        scaffoldBackgroundColor: const Color(0xFF0F172A),
        colorScheme: const ColorScheme.dark(
          primary: Color(0xFF38BDF8),
          secondary: Color(0xFF818CF8),
          surface: Color(0xFF1E293B),
        ),
        useMaterial3: true,
      ),
      home: HapticsShowcaseScreen(controller: controller),
    );
  }
}

/// Interactive haptics showcase screen backed by [HapticsShowcaseController].
final class HapticsShowcaseScreen extends StatefulWidget {
  const HapticsShowcaseScreen({super.key, this.controller});

  final HapticsShowcaseController? controller;

  @override
  State<HapticsShowcaseScreen> createState() => _HapticsShowcaseScreenState();
}

final class _HapticsShowcaseScreenState extends State<HapticsShowcaseScreen> {
  late HapticsShowcaseController _controller;
  late bool _ownsController;

  @override
  void initState() {
    super.initState();
    _ownsController = widget.controller == null;
    _controller = widget.controller ?? HapticsShowcaseController();
  }

  @override
  void didUpdateWidget(covariant HapticsShowcaseScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.controller != widget.controller) {
      if (_ownsController) {
        _controller.dispose();
      }
      _ownsController = widget.controller == null;
      _controller = widget.controller ?? HapticsShowcaseController();
    }
  }

  @override
  void dispose() {
    if (_ownsController) {
      _controller.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: _controller,
      builder: (BuildContext context, Widget? _) {
        return Scaffold(
          body: SafeArea(
            child: SingleChildScrollView(
              padding: const EdgeInsets.all(16),
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 820),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: <Widget>[
                      _buildHeader(),
                      const SizedBox(height: 12),
                      _buildCapabilityCard(),
                      const SizedBox(height: 12),
                      _buildImpactCard(),
                      const SizedBox(height: 12),
                      _buildNotificationAndSelectionCard(),
                      const SizedBox(height: 12),
                      _buildInteractionsCard(),
                      const SizedBox(height: 12),
                      _buildPrepareCard(),
                      const SizedBox(height: 12),
                      _buildEventLogCard(),
                    ],
                  ),
                ),
              ),
            ),
          ),
        );
      },
    );
  }

  Widget _buildHeader() {
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: <Widget>[
        Wrap(
          alignment: WrapAlignment.spaceBetween,
          crossAxisAlignment: WrapCrossAlignment.center,
          spacing: 12,
          runSpacing: 8,
          children: <Widget>[
            const Text(
              'NativeView Haptics Showcase',
              style: TextStyle(fontSize: 20, fontWeight: FontWeight.w600),
            ),
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: <Widget>[
                _StatusBadge(
                  key: const ValueKey<String>('badge-status'),
                  label: _controller.isMuted ? 'Muted' : 'Enabled',
                  color: _controller.isMuted
                      ? const Color(0xFFF59E0B)
                      : const Color(0xFF10B981),
                ),
                _StatusBadge(
                  key: const ValueKey<String>('badge-fires'),
                  label: 'Fires: ${_controller.totalFiredCount}',
                  color: const Color(0xFF38BDF8),
                ),
                _StatusBadge(
                  key: const ValueKey<String>('badge-prepared'),
                  label: 'Prepared: ${_controller.preparedCount}',
                  color: const Color(0xFFA78BFA),
                ),
              ],
            ),
          ],
        ),
        const SizedBox(height: 6),
        const Text(
          'DartHapticsHost Direct-FFI leaf wired to Flutter HapticFeedback across impact, notification, selection, declarative interaction, and prepare APIs.',
          style: TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
        ),
        const SizedBox(height: 8),
        Wrap(
          spacing: 16,
          runSpacing: 4,
          crossAxisAlignment: WrapCrossAlignment.center,
          children: <Widget>[
            Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Switch(
                  key: const ValueKey<String>('toggle-mute'),
                  value: _controller.isMuted,
                  onChanged: _controller.setMuted,
                ),
                const Text('Mute Haptics', style: TextStyle(fontSize: 13)),
              ],
            ),
            Row(
              mainAxisSize: MainAxisSize.min,
              children: <Widget>[
                Switch(
                  key: const ValueKey<String>('toggle-auto-prepare'),
                  value: _controller.autoPrepareOnTrigger,
                  onChanged: _controller.setAutoPrepareOnTrigger,
                ),
                const Text(
                  'Auto-Prepare Before Trigger',
                  style: TextStyle(fontSize: 13),
                ),
              ],
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildCapabilityCard() {
    return _SectionCard(
      title: 'Host Capability',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Text(
            _controller.backendSummary,
            style: const TextStyle(fontWeight: FontWeight.w500, fontSize: 13),
          ),
          const SizedBox(height: 4),
          Text(
            'Surface #${_controller.surface.surfaceId} (gen ${_controller.surface.reloadGen}) · Flutter services.HapticFeedback platform channel',
            style: const TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
          ),
          if (_controller.lastError != null) ...<Widget>[
            const SizedBox(height: 6),
            Text(
              'Last error: ${_controller.lastError}',
              key: const ValueKey<String>('capability-last-error'),
              style: const TextStyle(fontSize: 12, color: Color(0xFFF87171)),
            ),
          ],
        ],
      ),
    );
  }

  Widget _buildImpactCard() {
    return _SectionCard(
      title: 'Impact Styles (ImpactStyle)',
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: HapticsCatalog.impacts.map((preset) {
          return FilledButton.tonal(
            key: ValueKey<String>(preset.keyName),
            onPressed: () => _controller.triggerImpact(preset.style),
            child: Padding(
              padding: const EdgeInsets.symmetric(vertical: 6, horizontal: 4),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: <Widget>[
                  Text(preset.label),
                  Text(
                    preset.channelMapping,
                    style: const TextStyle(fontSize: 10, color: Color(0xFF94A3B8)),
                  ),
                ],
              ),
            ),
          );
        }).toList(),
      ),
    );
  }

  Widget _buildNotificationAndSelectionCard() {
    return _SectionCard(
      title: 'Notifications (NotificationHaptic) & Selection',
      child: Wrap(
        spacing: 8,
        runSpacing: 8,
        children: <Widget>[
          ...HapticsCatalog.notifications.map((preset) {
            final color = switch (preset.kind) {
              NotificationHaptic.success => const Color(0xFF10B981),
              NotificationHaptic.warning => const Color(0xFFF59E0B),
              NotificationHaptic.error => const Color(0xFFEF4444),
            };
            return FilledButton(
              key: ValueKey<String>(preset.keyName),
              style: FilledButton.styleFrom(
                backgroundColor: color.withValues(alpha: 0.22),
                foregroundColor: color,
              ),
              onPressed: () => _controller.triggerNotification(preset.kind),
              child: Text(preset.label),
            );
          }),
          FilledButton(
            key: const ValueKey<String>('action-selection'),
            style: FilledButton.styleFrom(
              backgroundColor: const Color(0xFF38BDF8).withValues(alpha: 0.22),
              foregroundColor: const Color(0xFF38BDF8),
            ),
            onPressed: _controller.triggerSelection,
            child: const Text('Selection Click'),
          ),
        ],
      ),
    );
  }

  Widget _buildInteractionsCard() {
    return _SectionCard(
      title: 'Declarative Interactions (HapticInteraction)',
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: <Widget>[
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: <Widget>[
              OutlinedButton(
                key: ValueKey<String>(HapticInteraction.tap.keyName),
                onPressed: () =>
                    _controller.triggerDeclarative(HapticInteraction.tap),
                child: const Text('Tap (PressActivate)'),
              ),
              OutlinedButton(
                key: ValueKey<String>(HapticInteraction.pressDown.keyName),
                onPressed: () =>
                    _controller.triggerDeclarative(HapticInteraction.pressDown),
                child: const Text('Press Down'),
              ),
              OutlinedButton(
                key: ValueKey<String>(HapticInteraction.longPress.keyName),
                onPressed: () =>
                    _controller.triggerDeclarative(HapticInteraction.longPress),
                onLongPress: () =>
                    _controller.triggerDeclarative(HapticInteraction.longPress),
                child: const Text('Long Press'),
              ),
            ],
          ),
          const SizedBox(height: 10),
          SwitchListTile(
            key: const ValueKey<String>('interaction-toggle-switch'),
            contentPadding: EdgeInsets.zero,
            title: const Text(
              'Toggle Switch (ToggleOn / ToggleOff)',
              style: TextStyle(fontSize: 13, fontWeight: FontWeight.w500),
            ),
            subtitle: Text(
              'State: ${_controller.switchOn ? 'On' : 'Off'}',
              style: const TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
            ),
            value: _controller.switchOn,
            onChanged: _controller.setSwitchOn,
          ),
          const SizedBox(height: 6),
          const Text(
            'Scroll Snap Detents',
            style: TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
          ),
          const SizedBox(height: 6),
          Wrap(
            spacing: 6,
            runSpacing: 6,
            children: List<Widget>.generate(5, (int detent) {
              final selected = _controller.selectedSnapDetent == detent;
              return ChoiceChip(
                key: ValueKey<String>('snap-detent-$detent'),
                label: Text('Detent ${detent + 1}'),
                selected: selected,
                onSelected: (_) => _controller.selectSnapDetent(detent),
              );
            }),
          ),
        ],
      ),
    );
  }

  Widget _buildPrepareCard() {
    return _SectionCard(
      title: 'Generator Pre-Warming (prepare)',
      child: Wrap(
        spacing: 10,
        runSpacing: 8,
        crossAxisAlignment: WrapCrossAlignment.center,
        children: <Widget>[
          DropdownButton<HapticStyle>(
            key: const ValueKey<String>('prepare-style-dropdown'),
            value: _controller.selectedPrepareStyle,
            items: HapticsCatalog.prepareStyles
                .map(
                  (preset) => DropdownMenuItem<HapticStyle>(
                    value: preset.style,
                    child: Text(preset.label),
                  ),
                )
                .toList(),
            onChanged: (HapticStyle? next) {
              if (next != null) {
                _controller.setSelectedPrepareStyle(next);
              }
            },
          ),
          OutlinedButton(
            key: const ValueKey<String>('action-prepare-selected'),
            onPressed: () => _controller.prepare(_controller.selectedPrepareStyle),
            child: const Text('Prepare Selected'),
          ),
          FilledButton.tonal(
            key: const ValueKey<String>('action-prepare-all'),
            onPressed: _controller.prepareAllStyles,
            child: const Text('Prepare All (12)'),
          ),
        ],
      ),
    );
  }

  Widget _buildEventLogCard() {
    final entries = _controller.events;
    return _SectionCard(
      title: 'Live Trigger History (${entries.length})',
      trailing: TextButton(
        key: const ValueKey<String>('action-clear-log'),
        onPressed: entries.isEmpty ? null : _controller.clearLog,
        child: const Text('Clear Log'),
      ),
      child: entries.isEmpty
          ? const Padding(
              padding: EdgeInsets.symmetric(vertical: 8),
              child: Text(
                'No haptics fired yet. Tap any control above to inspect dispatch events.',
                key: ValueKey<String>('event-log-empty'),
                style: TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
              ),
            )
          : Column(
              key: const ValueKey<String>('haptics-event-log'),
              children: entries.take(12).map((entry) {
                final statusColor = switch (entry.status) {
                  HapticEventStatus.dispatched => const Color(0xFF10B981),
                  HapticEventStatus.muted => const Color(0xFFF59E0B),
                  HapticEventStatus.failed => const Color(0xFFEF4444),
                };
                return Container(
                  margin: const EdgeInsets.only(bottom: 4),
                  padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
                  decoration: BoxDecoration(
                    color: Colors.white.withValues(alpha: 0.04),
                    borderRadius: BorderRadius.circular(6),
                  ),
                  child: Row(
                    children: <Widget>[
                      SizedBox(
                        width: 34,
                        child: Text(
                          '#${entry.id}',
                          style: const TextStyle(
                            fontSize: 11,
                            color: Color(0xFF94A3B8),
                          ),
                        ),
                      ),
                      _StatusBadge(
                        label: entry.category.label,
                        color: const Color(0xFF818CF8),
                      ),
                      const SizedBox(width: 8),
                      Expanded(
                        child: Text(
                          '${entry.label} · ${entry.detail}',
                          overflow: TextOverflow.ellipsis,
                          style: const TextStyle(fontSize: 12),
                        ),
                      ),
                      const SizedBox(width: 8),
                      _StatusBadge(
                        label: entry.outcomeText,
                        color: statusColor,
                      ),
                    ],
                  ),
                );
              }).toList(),
            ),
    );
  }
}

final class _SectionCard extends StatelessWidget {
  const _SectionCard({
    required this.title,
    required this.child,
    this.trailing,
  });

  final String title;
  final Widget child;
  final Widget? trailing;

  @override
  Widget build(BuildContext context) {
    return Material(
      color: const Color(0xFF1E293B),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(10),
        side: BorderSide(color: Colors.white.withValues(alpha: 0.08)),
      ),
      child: Padding(
        padding: const EdgeInsets.all(12),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    title,
                    style: const TextStyle(
                      fontSize: 12,
                      fontWeight: FontWeight.w600,
                      color: Color(0xFFE2E8F0),
                    ),
                  ),
                ),
                if (trailing != null) trailing!,
              ],
            ),
            const SizedBox(height: 8),
            child,
          ],
        ),
      ),
    );
  }
}

final class _StatusBadge extends StatelessWidget {
  const _StatusBadge({
    super.key,
    required this.label,
    required this.color,
  });

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
      decoration: BoxDecoration(
        color: color.withValues(alpha: 0.18),
        borderRadius: BorderRadius.circular(999),
      ),
      child: Text(
        label,
        style: TextStyle(
          fontSize: 11,
          fontWeight: FontWeight.w600,
          color: color,
        ),
      ),
    );
  }
}

/// Reusable theme, locale, and event-log cards for the Flutter `system-env` showcase.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_system_env_dart/web.dart' as nv;

import 'controller.dart';
import 'presets.dart';

/// Pill badge used across showcase cards.
Widget showcaseBadge({Key? key, required String label, required Color color}) {
  return Container(
    key: key,
    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
    decoration: BoxDecoration(
      color: color.withValues(alpha: 0.16),
      borderRadius: BorderRadius.circular(999),
    ),
    child: Text(
      label,
      style: TextStyle(
        color: color,
        fontSize: 12,
        fontWeight: FontWeight.w600,
      ),
    ),
  );
}

Widget _metricRow(String label, String value, {required String valueKey}) {
  return Padding(
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: Row(
      children: <Widget>[
        Text(label),
        const Spacer(),
        Text(
          value,
          key: ValueKey<String>(valueKey),
          style: const TextStyle(fontFamily: 'monospace'),
        ),
      ],
    ),
  );
}

/// Card displaying all fields of [nv.RawThemeSnapshot] including live accent swatch.
final class ThemeSnapshotCard extends StatelessWidget {
  const ThemeSnapshotCard({
    super.key,
    required this.theme,
    required this.accent,
    required this.isOverridden,
  });

  final nv.RawThemeSnapshot theme;
  final Color accent;
  final bool isOverridden;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    'Theme Snapshot (RawThemeSnapshot)',
                    style: textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                  ),
                ),
                if (isOverridden) showcaseBadge(label: 'Simulated', color: Colors.orange),
              ],
            ),
            const SizedBox(height: 10),
            _metricRow(
              'Color Scheme',
              SystemEnvCatalog.colorSchemeLabel(theme.colorScheme),
              valueKey: 'readout-color-scheme',
            ),
            _metricRow(
              'Contrast',
              SystemEnvCatalog.contrastLabel(theme.contrast),
              valueKey: 'readout-contrast',
            ),
            _metricRow(
              'Reduced Motion',
              theme.reducedMotion ? 'Enabled' : 'Off',
              valueKey: 'readout-reduced-motion',
            ),
            _metricRow(
              'Reduced Transparency',
              theme.reducedTransparency ? 'Enabled' : 'Off',
              valueKey: 'readout-reduced-transparency',
            ),
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: Row(
                children: <Widget>[
                  const Text('Accent Color'),
                  const Spacer(),
                  Container(
                    key: const ValueKey<String>('readout-accent-swatch'),
                    width: 20,
                    height: 20,
                    decoration: BoxDecoration(
                      color: accent,
                      borderRadius: BorderRadius.circular(4),
                      border: Border.all(color: Colors.grey.withValues(alpha: 0.5)),
                    ),
                  ),
                  const SizedBox(width: 8),
                  Text(
                    SystemEnvCatalog.accentHex(theme.accentRgba),
                    key: const ValueKey<String>('readout-accent-hex'),
                    style: const TextStyle(fontFamily: 'monospace'),
                  ),
                ],
              ),
            ),
            _metricRow(
              'Font Scale',
              SystemEnvCatalog.fontScaleText(theme.fontScaleX1000),
              valueKey: 'readout-font-scale',
            ),
            _metricRow(
              'Display Scale (DPR)',
              SystemEnvCatalog.scaleFactorText(theme.scaleFactorX100),
              valueKey: 'readout-dpr',
            ),
          ],
        ),
      ),
    );
  }
}

/// Card displaying [nv.LocaleSnapshot] and an RTL/LTR [Directionality] preview strip.
final class LocaleSnapshotCard extends StatelessWidget {
  const LocaleSnapshotCard({
    super.key,
    required this.locale,
    required this.accent,
    required this.isOverridden,
  });

  final nv.LocaleSnapshot locale;
  final Color accent;
  final bool isOverridden;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    final isRtl = locale.textDirection == nv.TextDirection.rtl;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    'Locale Snapshot (LocaleSnapshot)',
                    style: textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                  ),
                ),
                if (isOverridden) showcaseBadge(label: 'Simulated', color: Colors.orange),
              ],
            ),
            const SizedBox(height: 10),
            _metricRow('BCP-47 Tag', locale.tag, valueKey: 'readout-locale-tag'),
            _metricRow('Language', locale.language, valueKey: 'readout-locale-language'),
            _metricRow(
              'Region',
              locale.region.isEmpty ? '—' : locale.region,
              valueKey: 'readout-locale-region',
            ),
            Padding(
              padding: const EdgeInsets.symmetric(vertical: 4),
              child: Row(
                children: <Widget>[
                  const Text('Text Direction'),
                  const Spacer(),
                  showcaseBadge(
                    key: const ValueKey<String>('readout-direction-badge'),
                    label: SystemEnvCatalog.directionLabel(locale.textDirection),
                    color: isRtl ? Colors.purple : Colors.blue,
                  ),
                ],
              ),
            ),
            _metricRow(
              'Clock Preference',
              locale.uses24hClock ? '24-hour' : '12-hour',
              valueKey: 'readout-clock',
            ),
            _metricRow('Timezone', locale.timezone, valueKey: 'readout-timezone'),
            const SizedBox(height: 10),
            Directionality(
              key: const ValueKey<String>('directionality-preview'),
              textDirection: isRtl ? TextDirection.rtl : TextDirection.ltr,
              child: Container(
                padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
                decoration: BoxDecoration(
                  color: accent.withValues(alpha: 0.14),
                  borderRadius: BorderRadius.circular(8),
                ),
                child: Row(
                  children: <Widget>[
                    Text(
                      isRtl ? 'اتجاه النص من اليمين إلى اليسار' : 'Directional layout preview',
                    ),
                    const Spacer(),
                    Text(
                      isRtl ? 'RTL' : 'LTR',
                      style: const TextStyle(
                        fontFamily: 'monospace',
                        fontWeight: FontWeight.w600,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Card displaying the live retained `theme_changed` / `locale_changed` event history.
final class EventLogCard extends StatelessWidget {
  const EventLogCard({
    super.key,
    required this.events,
    required this.onClear,
  });

  final List<SystemEnvEventEntry> events;
  final VoidCallback onClear;

  @override
  Widget build(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Row(
              children: <Widget>[
                Expanded(
                  child: Text(
                    'Retained Change-Event Log',
                    style: textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
                  ),
                ),
                TextButton(
                  key: const ValueKey<String>('action-clear-log'),
                  onPressed: onClear,
                  child: const Text('Clear Log'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            if (events.isEmpty)
              const Text(
                'No retained events recorded yet.',
                key: ValueKey<String>('event-log-empty'),
              )
            else
              Column(
                key: const ValueKey<String>('system-env-event-log'),
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  for (final entry in events.take(15))
                    Padding(
                      padding: const EdgeInsets.symmetric(vertical: 4),
                      child: Wrap(
                        spacing: 8,
                        runSpacing: 4,
                        crossAxisAlignment: WrapCrossAlignment.center,
                        children: <Widget>[
                          showcaseBadge(
                            label: entry.kind.label,
                            color: entry.kind == SystemEnvEventKind.themeChanged
                                ? Colors.blue
                                : Colors.purple,
                          ),
                          showcaseBadge(
                            label: entry.source.label,
                            color: entry.source == SystemEnvEventSource.liveMediaQuery
                                ? Colors.green
                                : Colors.orange,
                          ),
                          Text(
                            entry.summary,
                            style: const TextStyle(fontFamily: 'monospace', fontSize: 12),
                          ),
                          Text(
                            '(${entry.wireBytesCount} B • retained)',
                            style: textTheme.bodySmall,
                          ),
                        ],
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

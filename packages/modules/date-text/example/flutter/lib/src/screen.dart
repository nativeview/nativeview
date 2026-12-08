/// Interactive web-safe Flutter DateText showcase screen driving [NvDateTextSceneStage]
/// ([NvScenePainter] + [NvDateTextTablePainter]).
library;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/web.dart';

import 'stage.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application for `nativeview_date_text_flutter`.
final class DateTextShowcaseApp extends StatelessWidget {
  const DateTextShowcaseApp({
    super.key,
    this.initialConfig = const DateTextShowcaseConfig(),
    this.fixedNowEpochS,
  });

  final DateTextShowcaseConfig initialConfig;
  final int? fixedNowEpochS;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView DateText Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF38BDF8),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: DateTextShowcaseScreen(
        initialConfig: initialConfig,
        fixedNowEpochS: fixedNowEpochS,
      ),
    );
  }
}

/// Interactive showcase screen for `nativeview_date_text_flutter`.
final class DateTextShowcaseScreen extends StatefulWidget {
  const DateTextShowcaseScreen({
    super.key,
    this.initialConfig = const DateTextShowcaseConfig(),
    this.fixedNowEpochS,
  });

  final DateTextShowcaseConfig initialConfig;
  final int? fixedNowEpochS;

  @override
  State<DateTextShowcaseScreen> createState() => _DateTextShowcaseScreenState();
}

final class _DateTextShowcaseScreenState extends State<DateTextShowcaseScreen> {
  late DateTextShowcaseConfig _config = widget.initialConfig;
  int _generation = 1;

  void _update(DateTextShowcaseConfig next) {
    setState(() {
      _config = next;
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final row = _config.primaryRow;
    final nudgeSign = _config.nudgeS >= 0 ? '+' : '';
    final previewText = row.formatPreview(_config.anchorEpochS);

    return Scaffold(
      body: SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 780),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: <Widget>[
                  Wrap(
                    alignment: WrapAlignment.spaceBetween,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    spacing: 8,
                    runSpacing: 8,
                    children: <Widget>[
                      Text(
                        'NativeView DateText Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-mode'),
                            label: 'Mode: ${_config.mode.wireName}',
                            color: const Color(0xFF38BDF8),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-iso'),
                            label: 'ISO: ${row.iso8601Label}',
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-clock'),
                            label: row.isTimeVarying ? 'Clock: live' : 'Clock: static',
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-preview'),
                            label: 'Ref: $previewText',
                            color: const Color(0xFFF59E0B),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    _config.mode.subtitle,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  Semantics(
                    label: 'Primary formatted DateText (${_config.mode.label})',
                    value: previewText,
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(12),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          border: Border.all(color: Colors.white24),
                          borderRadius: BorderRadius.circular(12),
                        ),
                        child: SizedBox(
                          height: DateTextShowcaseConfig.defaultStageSize.height,
                          child: NvDateTextSceneStage(
                            key: const ValueKey<String>('date-text-scene-stage'),
                            config: _config,
                            fixedNowEpochS: widget.fixedNowEpochS,
                            onFrameBuilt: (gen) {
                              if (!mounted || _generation == gen) {
                                return;
                              }
                              setState(() {
                                _generation = gen;
                              });
                            },
                          ),
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(height: 6),
                  Text(
                    'start=${row.startEpochS} target=${row.targetEpochS} fallback="${row.fallback}" nudge=$nudgeSign${_config.nudgeS}s',
                    key: const ValueKey<String>('stage-metadata'),
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  Text(
                    'All 6 Modes Live Comparison',
                    style: theme.textTheme.titleSmall,
                  ),
                  const SizedBox(height: 8),
                  LayoutBuilder(
                    builder: (context, constraints) {
                      final cardWidth = (constraints.maxWidth - 16) / 3;
                      return Wrap(
                        key: const ValueKey<String>('compare-strip'),
                        spacing: 8,
                        runSpacing: 8,
                        children: <Widget>[
                          for (final item in DateTextModeOption.values)
                            SizedBox(
                              width: cardWidth > 140 ? cardWidth : constraints.maxWidth,
                              child: InkWell(
                                key: ValueKey<String>(item.compareKeyName),
                                borderRadius: BorderRadius.circular(8),
                                onTap: () => _update(_config.copyWith(mode: item)),
                                child: Container(
                                  padding: const EdgeInsets.all(8),
                                  decoration: BoxDecoration(
                                    color: const Color(0xFF0F172A),
                                    borderRadius: BorderRadius.circular(8),
                                    border: Border.all(
                                      color: _config.mode == item
                                          ? const Color(0xFF38BDF8)
                                          : Colors.white24,
                                      width: _config.mode == item ? 1.5 : 1.0,
                                    ),
                                  ),
                                  child: Column(
                                    crossAxisAlignment: CrossAxisAlignment.start,
                                    children: <Widget>[
                                      Text(
                                        item.label,
                                        style: theme.textTheme.labelSmall?.copyWith(
                                          color: theme.colorScheme.onSurfaceVariant,
                                        ),
                                      ),
                                      const SizedBox(height: 4),
                                      SizedBox(
                                        height: 26,
                                        width: double.infinity,
                                        child: NvDateTextSceneStage(
                                          config: _config,
                                          fixedNowEpochS: widget.fixedNowEpochS,
                                          modeOverride: item,
                                          fontSize: 14.0,
                                          textColorRgba: dateTextCompareTextColorRgba,
                                          textAlign: NvTextAlign.left,
                                          cornerRadius: 4.0,
                                        ),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                        ],
                      );
                    },
                  ),
                  const SizedBox(height: 16),
                  Card(
                    margin: EdgeInsets.zero,
                    child: Padding(
                      padding: const EdgeInsets.all(14),
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: <Widget>[
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Mode:', style: theme.textTheme.titleSmall),
                              for (final item in DateTextModeOption.values)
                                ChoiceChip(
                                  key: ValueKey<String>(item.keyName),
                                  label: Text(item.label),
                                  selected: _config.mode == item,
                                  onSelected: (_) => _update(_config.copyWith(mode: item)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Preset:', style: theme.textTheme.titleSmall),
                              for (final preset in DateTextTimestampPreset.values)
                                ChoiceChip(
                                  key: ValueKey<String>(preset.keyName),
                                  label: Text(preset.label),
                                  selected: _config.preset == preset,
                                  onSelected: (_) => _update(_config.selectPreset(preset)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('UTC Epoch:', style: theme.textTheme.titleSmall),
                              for (final epoch in DateTextEpochPreset.values)
                                ChoiceChip(
                                  key: ValueKey<String>(epoch.keyName),
                                  label: Text(epoch.label),
                                  selected: _config.selectedEpochPreset == epoch,
                                  onSelected: (_) => _update(_config.selectEpoch(epoch)),
                                ),
                              if (widget.fixedNowEpochS == null)
                                ChoiceChip(
                                  key: const ValueKey<String>('epoch-btn-live-now'),
                                  label: const Text('Live Now'),
                                  selected: _config.selectedEpochPreset == null,
                                  onSelected: (_) => _update(
                                    _config.withAnchorEpoch(
                                      DateTime.now().millisecondsSinceEpoch ~/ 1000,
                                    ),
                                  ),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Nudge:', style: theme.textTheme.titleSmall),
                              OutlinedButton(
                                key: const ValueKey<String>('nudge-minus-btn'),
                                onPressed: () =>
                                    _update(_config.nudgedBy(-dateTextNudgeStepS)),
                                child: const Text('-60s'),
                              ),
                              OutlinedButton(
                                key: const ValueKey<String>('nudge-plus-btn'),
                                onPressed: () =>
                                    _update(_config.nudgedBy(dateTextNudgeStepS)),
                                child: const Text('+60s'),
                              ),
                              FilledButton(
                                key: const ValueKey<String>('reset-nudge-btn'),
                                onPressed: _config.nudgeS == 0
                                    ? null
                                    : () => _update(_config.resetNudge()),
                                child: const Text('Reset'),
                              ),
                              Text(
                                'frame $_generation',
                                key: const ValueKey<String>('telemetry-generation'),
                                style: theme.textTheme.bodySmall?.copyWith(
                                  color: theme.colorScheme.onSurfaceVariant,
                                ),
                              ),
                            ],
                          ),
                        ],
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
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
      padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
      decoration: BoxDecoration(
        color: color.withAlpha(46),
        borderRadius: BorderRadius.circular(999),
        border: Border.all(color: color.withAlpha(110)),
      ),
      child: Text(
        label,
        style: Theme.of(context).textTheme.labelSmall?.copyWith(
              fontWeight: FontWeight.w600,
            ),
      ),
    );
  }
}

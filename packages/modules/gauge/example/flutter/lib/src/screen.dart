/// Interactive web-safe Flutter gauge showcase screen driving [NvGaugeSceneStage]
/// ([NvScenePainter] + [NvGaugeTablePainter]).
library;

import 'package:flutter/material.dart';

import 'stage.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application for `nativeview_gauge_flutter`.
final class GaugeShowcaseApp extends StatelessWidget {
  const GaugeShowcaseApp({
    super.key,
    this.initialConfig = const GaugeShowcaseConfig(),
  });

  final GaugeShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Gauge Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF38BDF8),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: GaugeShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_gauge_flutter`.
final class GaugeShowcaseScreen extends StatefulWidget {
  const GaugeShowcaseScreen({
    super.key,
    this.initialConfig = const GaugeShowcaseConfig(),
  });

  final GaugeShowcaseConfig initialConfig;

  @override
  State<GaugeShowcaseScreen> createState() => _GaugeShowcaseScreenState();
}

final class _GaugeShowcaseScreenState extends State<GaugeShowcaseScreen> {
  late GaugeShowcaseConfig _config = widget.initialConfig;
  int _generation = 1;

  void _update(GaugeShowcaseConfig next) {
    setState(() {
      _config = next;
    });
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);

    return Scaffold(
      body: SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 740),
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
                        'NativeView Gauge Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-style'),
                            label: _config.style.label,
                            color: const Color(0xFF38BDF8),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-value'),
                            label: _config.valueText,
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-range'),
                            label: _config.range.label,
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-tint'),
                            label: _config.tint.label,
                            color: const Color(0xFFF59E0B),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    _config.style.subtitle,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  Semantics(
                    label: '${_config.metricLabel} (${_config.style.label})',
                    value: _config.valueText,
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(12),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          border: Border.all(color: Colors.white24),
                          borderRadius: BorderRadius.circular(12),
                        ),
                        child: SizedBox(
                          height: GaugeShowcaseConfig.defaultStageSize.height,
                          child: NvGaugeSceneStage(
                            key: const ValueKey<String>('gauge-scene-stage'),
                            config: _config,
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
                              Text('Style:', style: theme.textTheme.titleSmall),
                              for (final style in GaugeStyleOption.values)
                                ChoiceChip(
                                  key: ValueKey<String>(style.keyName),
                                  label: Text(style.label),
                                  selected: _config.style == style,
                                  onSelected: (_) => _update(_config.copyWith(style: style)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Value:', style: theme.textTheme.titleSmall),
                              for (final step in GaugeStep.values)
                                ChoiceChip(
                                  key: ValueKey<String>(step.keyName),
                                  label: Text(step.label),
                                  selected: _config.step == step,
                                  onSelected: (_) => _update(_config.copyWith(step: step)),
                                ),
                              FilledButton(
                                key: const ValueKey<String>('action-step-forward'),
                                onPressed: () =>
                                    _update(_config.copyWith(step: _config.step.next)),
                                child: const Text('Step +25%'),
                              ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Range:', style: theme.textTheme.titleSmall),
                              for (final range in GaugeRangePreset.values)
                                ChoiceChip(
                                  key: ValueKey<String>(range.keyName),
                                  label: Text(range.label),
                                  selected: _config.range == range,
                                  onSelected: (_) => _update(_config.copyWith(range: range)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Tint:', style: theme.textTheme.titleSmall),
                              for (final tint in GaugeTintPreset.values)
                                ChoiceChip(
                                  key: ValueKey<String>(tint.keyName),
                                  label: Text(tint.label),
                                  avatar: CircleAvatar(
                                    radius: 7,
                                    backgroundColor: tint.swatchColor,
                                  ),
                                  selected: _config.tint == tint,
                                  onSelected: (_) => _update(_config.copyWith(tint: tint)),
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

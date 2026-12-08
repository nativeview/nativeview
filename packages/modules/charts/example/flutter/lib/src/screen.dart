/// Interactive web-safe Flutter charts showcase screen driving [NvChartSceneStage]
/// ([NvScenePainter] + [NvChartTablePainter]).
library;

import 'package:flutter/material.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';

import 'stage.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application for `nativeview_charts_flutter`.
final class ChartsShowcaseApp extends StatelessWidget {
  const ChartsShowcaseApp({
    super.key,
    this.initialConfig = const ChartsShowcaseConfig(),
  });

  final ChartsShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Charts Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF38BDF8),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: ChartsShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_charts_flutter`.
final class ChartsShowcaseScreen extends StatefulWidget {
  const ChartsShowcaseScreen({
    super.key,
    this.initialConfig = const ChartsShowcaseConfig(),
  });

  final ChartsShowcaseConfig initialConfig;

  @override
  State<ChartsShowcaseScreen> createState() => _ChartsShowcaseScreenState();
}

final class _ChartsShowcaseScreenState extends State<ChartsShowcaseScreen> {
  late ChartsShowcaseConfig _config = widget.initialConfig;
  ChartSpecMetrics _metrics = const ChartSpecMetrics(pointCount: 0, byteCount: 0);
  int _generation = 0;

  void _update(ChartsShowcaseConfig next) {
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
                        'NativeView Charts Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-kind'),
                            label: _config.kind.label,
                            color: const Color(0xFF38BDF8),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-scale'),
                            label: _config.yScale.label,
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-palette'),
                            label: _config.palette.label,
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-points'),
                            label: '${_metrics.pointCount} pts',
                            color: const Color(0xFFF59E0B),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-rev'),
                            label: 'rev #${_config.revision}',
                            color: const Color(0xFFA78BFA),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    _config.kind.subtitle,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  Semantics(
                    label: '${_config.kind.title} (${_config.kind.label}, ${_config.palette.label} palette)',
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(12),
                      child: DecoratedBox(
                        decoration: BoxDecoration(
                          border: Border.all(color: Colors.white24),
                          borderRadius: BorderRadius.circular(12),
                        ),
                        child: SizedBox(
                          height: ChartsShowcaseConfig.defaultStageSize.height,
                          child: NvChartSceneStage(
                            key: const ValueKey<String>('chart-scene-stage'),
                            config: _config,
                            onMetrics: (metrics, generation) {
                              if (!mounted) {
                                return;
                              }
                              if (_metrics != metrics || _generation != generation) {
                                setState(() {
                                  _metrics = metrics;
                                  _generation = generation;
                                });
                              }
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
                              Text('Kind:', style: theme.textTheme.titleSmall),
                              for (final kind in allChartKinds)
                                ChoiceChip(
                                  key: ValueKey<String>(kind.keyName),
                                  label: Text(kind.label),
                                  selected: _config.kind == kind,
                                  onSelected: (_) => _update(
                                    _config.copyWith(kind: kind, clearSelection: true),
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
                              Text('Palette:', style: theme.textTheme.titleSmall),
                              for (final preset in ChartPalettePreset.values)
                                ChoiceChip(
                                  key: ValueKey<String>(preset.keyName),
                                  label: Text(preset.label),
                                  avatar: CircleAvatar(
                                    radius: 7,
                                    backgroundColor: preset.swatchColor,
                                  ),
                                  selected: _config.palette == preset,
                                  onSelected: (_) => _update(_config.copyWith(palette: preset)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Y-Axis Scale:', style: theme.textTheme.titleSmall),
                              for (final scale in NvChartAxisScale.values)
                                ChoiceChip(
                                  key: ValueKey<String>(scale.keyName),
                                  label: Text(scale.label),
                                  selected: _config.yScale == scale,
                                  onSelected: _config.kind.supportsYScale
                                      ? (_) => _update(_config.copyWith(yScale: scale))
                                      : null,
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 12,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              FilledButton(
                                key: const ValueKey<String>('action-update-data'),
                                onPressed: () =>
                                    _update(_config.copyWith(revision: _config.revision + 1)),
                                child: Text('Update Data (#${_config.revision + 1})'),
                              ),
                              OutlinedButton(
                                key: const ValueKey<String>('action-reset'),
                                onPressed: () => _update(
                                  _config.copyWith(revision: 0, clearSelection: true),
                                ),
                                child: const Text('Reset'),
                              ),
                              Text(
                                '${_metrics.byteCount} B • frame $_generation',
                                key: const ValueKey<String>('telemetry-summary'),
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

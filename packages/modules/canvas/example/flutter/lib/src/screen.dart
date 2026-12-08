/// Interactive Flutter Canvas showcase screen driving [NvCanvasSceneStage]
/// ([NvScenePainter] + [NvCanvasTablePainter]).
library;

import 'dart:async';

import 'package:flutter/material.dart';

import 'scenes.dart';
import 'stage.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application for `nativeview_canvas_flutter`.
final class CanvasShowcaseApp extends StatelessWidget {
  const CanvasShowcaseApp({
    super.key,
    this.initialConfig = const CanvasShowcaseConfig(),
  });

  final CanvasShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Canvas Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF38BDF8),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: CanvasShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_canvas_flutter`.
final class CanvasShowcaseScreen extends StatefulWidget {
  const CanvasShowcaseScreen({
    super.key,
    this.initialConfig = const CanvasShowcaseConfig(),
  });

  final CanvasShowcaseConfig initialConfig;

  @override
  State<CanvasShowcaseScreen> createState() => _CanvasShowcaseScreenState();
}

final class _CanvasShowcaseScreenState extends State<CanvasShowcaseScreen> {
  late CanvasShowcaseConfig _config = widget.initialConfig;
  late DrawListMetrics _metrics = encodeShowcaseScene(widget.initialConfig).$2;
  int _generation = 1;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _syncTimer();
  }

  @override
  void dispose() {
    _timer?.cancel();
    _timer = null;
    super.dispose();
  }

  void _syncTimer() {
    _timer?.cancel();
    _timer = null;
    if (_config.animating) {
      _timer = Timer.periodic(const Duration(milliseconds: 250), (_) {
        if (!mounted) {
          return;
        }
        _update(_config.copyWith(phaseStep: _config.phaseStep + 1));
      });
    }
  }

  void _update(CanvasShowcaseConfig next) {
    final animChanged = next.animating != _config.animating;
    setState(() {
      _config = next;
      _metrics = encodeShowcaseScene(next).$2;
    });
    if (animChanged) {
      _syncTimer();
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final opacityPct = (_config.clampedWashOpacity * 100.0).round();

    return Scaffold(
      body: SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Center(
            child: ConstrainedBox(
              constraints: const BoxConstraints(maxWidth: 760),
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
                        'NativeView Canvas Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-scene'),
                            label: _config.scene.label,
                            color: const Color(0xFF38BDF8),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-ops'),
                            label: '${_metrics.opCount} ops',
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-bytes'),
                            label: '${_metrics.byteCount} B',
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-gen'),
                            label: 'gen $_generation',
                            color: const Color(0xFFF59E0B),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    _config.scene.subtitle,
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(12),
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        border: Border.all(color: Colors.white24),
                        borderRadius: BorderRadius.circular(12),
                      ),
                      child: SizedBox(
                        height: CanvasShowcaseConfig.defaultStageSize.height,
                        child: NvCanvasSceneStage(
                          key: const ValueKey<String>('canvas-scene-stage'),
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
                              Text('Scene:', style: theme.textTheme.titleSmall),
                              for (final scene in ShowcaseScene.values)
                                ChoiceChip(
                                  key: ValueKey<String>(scene.keyName),
                                  label: Text(scene.label),
                                  selected: _config.scene == scene,
                                  onSelected: (_) => _update(_config.copyWith(scene: scene)),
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
                              for (final palette in ShowcasePalette.values)
                                ChoiceChip(
                                  key: ValueKey<String>(palette.keyName),
                                  label: Text(palette.label),
                                  avatar: CircleAvatar(
                                    radius: 7,
                                    backgroundColor: palette.swatchColor,
                                  ),
                                  selected: _config.palette == palette,
                                  onSelected: (_) => _update(_config.copyWith(palette: palette)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Zoom:', style: theme.textTheme.titleSmall),
                              for (final zoom in ShowcaseZoom.values)
                                ChoiceChip(
                                  key: ValueKey<String>(zoom.keyName),
                                  label: Text(zoom.label),
                                  selected: _config.zoom == zoom,
                                  onSelected: (_) => _update(_config.copyWith(zoom: zoom)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Row(
                            mainAxisAlignment: MainAxisAlignment.spaceBetween,
                            children: <Widget>[
                              Text('Wash Opacity', style: theme.textTheme.titleSmall),
                              Text('$opacityPct%', style: theme.textTheme.bodySmall),
                            ],
                          ),
                          Slider(
                            key: const ValueKey<String>('slider-wash-opacity'),
                            value: _config.clampedWashOpacity,
                            min: 0.05,
                            max: 0.95,
                            divisions: 18,
                            label: '$opacityPct%',
                            onChanged: (v) => _update(_config.copyWith(washOpacity: v)),
                          ),
                          const SizedBox(height: 8),
                          Wrap(
                            spacing: 12,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              FilterChip(
                                key: const ValueKey<String>('toggle-clip'),
                                label: const Text('Clip Mask'),
                                selected: _config.clipEnabled,
                                onSelected: (v) => _update(_config.copyWith(clipEnabled: v)),
                              ),
                              FilterChip(
                                key: const ValueKey<String>('toggle-animate'),
                                label: const Text('Animate'),
                                selected: _config.animating,
                                onSelected: (v) => _update(_config.copyWith(animating: v)),
                              ),
                              FilledButton(
                                key: const ValueKey<String>('action-step-frame'),
                                onPressed: () =>
                                    _update(_config.copyWith(phaseStep: _config.phaseStep + 1)),
                                child: Text('Step Frame (#${_config.phaseStep})'),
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

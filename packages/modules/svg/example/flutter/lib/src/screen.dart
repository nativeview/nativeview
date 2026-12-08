/// Interactive Flutter SVG showcase screen driving [NvSvgSceneStage]
/// ([NvScenePainter] + [NvSvgTablePainter]).
library;

import 'package:flutter/material.dart';

import 'stage.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application for `nativeview_svg_flutter`.
final class SvgShowcaseApp extends StatelessWidget {
  const SvgShowcaseApp({
    super.key,
    this.initialConfig = const SvgShowcaseConfig(),
  });

  final SvgShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView SVG Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF38BDF8),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: SvgShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_svg_flutter`.
final class SvgShowcaseScreen extends StatefulWidget {
  const SvgShowcaseScreen({
    super.key,
    this.initialConfig = const SvgShowcaseConfig(),
  });

  final SvgShowcaseConfig initialConfig;

  @override
  State<SvgShowcaseScreen> createState() => _SvgShowcaseScreenState();
}

final class _SvgShowcaseScreenState extends State<SvgShowcaseScreen> {
  late SvgShowcaseConfig _config = widget.initialConfig;
  PictureMetrics _metrics = const PictureMetrics(
    shapeCount: 0,
    opCount: 0,
    byteCount: 0,
    hasCurrentColor: false,
  );

  void _update(SvgShowcaseConfig next) {
    setState(() => _config = next);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final metrics = _metrics;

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
                        'NativeView SVG Showcase',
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
                            key: const ValueKey<String>('badge-shapes'),
                            label: '${metrics.shapeCount} shapes',
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-dir'),
                            label: _config.isRtl ? 'RTL' : 'LTR',
                            color: _config.isRtl
                                ? const Color(0xFFF59E0B)
                                : const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-tint'),
                            label: _config.tint.label,
                            color: const Color(0xFF94A3B8),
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
                        height: SvgShowcaseConfig.defaultStageSize.height,
                        child: NvSvgSceneStage(
                          key: const ValueKey<String>('svg-scene-stage'),
                          config: _config,
                          onMetrics: (metrics) {
                            if (!mounted || _metrics == metrics) {
                              return;
                            }
                            setState(() => _metrics = metrics);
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
                                  onSelected: (_) => _update(_config.selectScene(scene)),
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
                              for (final tint in ShowcaseTint.values)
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
                          Wrap(
                            spacing: 8,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              Text('Fit:', style: theme.textTheme.titleSmall),
                              for (final mode in ShowcaseFitMode.values)
                                ChoiceChip(
                                  key: ValueKey<String>(mode.keyName),
                                  label: Text(mode.label),
                                  selected: _config.fitMode == mode,
                                  onSelected: (_) => _update(_config.copyWith(fitMode: mode)),
                                ),
                            ],
                          ),
                          const SizedBox(height: 12),
                          Wrap(
                            spacing: 12,
                            runSpacing: 8,
                            crossAxisAlignment: WrapCrossAlignment.center,
                            children: <Widget>[
                              FilterChip(
                                key: const ValueKey<String>('toggle-rtl'),
                                label: const Text('RTL Direction'),
                                selected: _config.isRtl,
                                onSelected: (v) => _update(_config.copyWith(isRtl: v)),
                              ),
                              FilterChip(
                                key: const ValueKey<String>('toggle-mirror'),
                                label: const Text('Mirror Directional'),
                                selected: _config.mirrorDirectional,
                                onSelected: (v) => _update(_config.copyWith(mirrorDirectional: v)),
                              ),
                              Text(
                                '${metrics.opCount} ops · ${metrics.byteCount} B',
                                style: theme.textTheme.bodySmall,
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

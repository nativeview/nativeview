/// Interactive Flutter blur showcase screen exercising [NvBlurTableLayerPainter] and live
/// [BackdropFilter] tiles across all 6 [ShowcaseMaterial] tiers, intensity slider, tint presets,
/// and `Circular` vs `Continuous` corner curves.
library;

import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';

import 'stage_scene.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application.
final class BlurShowcaseApp extends StatelessWidget {
  const BlurShowcaseApp({
    super.key,
    this.initialConfig = const BlurShowcaseConfig(),
  });

  final BlurShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Blur Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF6366F1),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: BlurShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_blur_flutter`.
final class BlurShowcaseScreen extends StatefulWidget {
  const BlurShowcaseScreen({
    super.key,
    this.initialConfig = const BlurShowcaseConfig(),
  });

  final BlurShowcaseConfig initialConfig;

  @override
  State<BlurShowcaseScreen> createState() => _BlurShowcaseScreenState();
}

final class _BlurShowcaseScreenState extends State<BlurShowcaseScreen> {
  late BlurShowcaseConfig _config = widget.initialConfig;

  void _update(BlurShowcaseConfig next) {
    setState(() => _config = next);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final pct = (_config.clampedIntensity * 100.0).round();
    final sigmaStr = _config.effectiveSigma.toStringAsFixed(1);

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
                        'NativeView Blur Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-material'),
                            label: _config.material.label,
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-intensity'),
                            label: '$pct% (${sigmaStr}px)',
                            color: const Color(0xFF10B981),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-tint'),
                            label: _config.tint.label,
                            color: const Color(0xFF94A3B8),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-curve'),
                            label: _config.cornerCurve.label,
                            color: const Color(0xFF06B6D4),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    'Live NvBlurTableLayerPainter compositing BackdropFilterLayer via NvScenePainter alongside all 6 material tiers.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(14),
                    child: DecoratedBox(
                      decoration: BoxDecoration(
                        border: Border.all(color: Colors.white24),
                        borderRadius: BorderRadius.circular(14),
                      ),
                      child: SizedBox(
                        height: ShowcaseBackdrop.referenceHeight,
                        child: NvBlurSceneStage(
                          key: const ValueKey<String>('blur-scene-stage'),
                          config: _config,
                        ),
                      ),
                    ),
                  ),
                  const SizedBox(height: 16),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: <Widget>[
                      Text(
                        'All 6 BlurMaterial Presets',
                        style: theme.textTheme.titleSmall,
                      ),
                      OutlinedButton(
                        key: const ValueKey<String>('action-cycle-material'),
                        onPressed: () => _update(
                          _config.copyWith(material: _config.material.next),
                        ),
                        child: const Text('Cycle Material'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  GridView.count(
                    crossAxisCount: 3,
                    mainAxisSpacing: 8,
                    crossAxisSpacing: 8,
                    childAspectRatio: 2.35,
                    shrinkWrap: true,
                    physics: const NeverScrollableScrollPhysics(),
                    children: <Widget>[
                      for (final mat in ShowcaseMaterial.values)
                        _MaterialBackdropTile(
                          material: mat,
                          intensity: _config.clampedIntensity,
                          tint: _config.tint,
                          continuous: _config.cornerCurve.isContinuous,
                          selected: _config.material == mat,
                          onTap: () => _update(_config.copyWith(material: mat)),
                        ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  _ControlsCard(config: _config, onChanged: _update),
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

final class _MaterialBackdropTile extends StatelessWidget {
  const _MaterialBackdropTile({
    required this.material,
    required this.intensity,
    required this.tint,
    required this.continuous,
    required this.selected,
    required this.onTap,
  });

  final ShowcaseMaterial material;
  final double intensity;
  final ShowcaseTint tint;
  final bool continuous;
  final bool selected;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final sigma = nvBlurSigma(material.wireValue, intensity);
    final tintColor = tint.color;
    return Semantics(
      button: true,
      selected: selected,
      label: '${material.label} blur material',
      child: InkWell(
        key: ValueKey<String>(material.keyName),
        onTap: onTap,
        customBorder: continuous
            ? ContinuousRectangleBorder(
                borderRadius: BorderRadius.circular(12),
              )
            : RoundedRectangleBorder(
                borderRadius: BorderRadius.circular(12),
              ),
        child: CustomPaint(
          key: ValueKey<String>('tile-border-${material.keyName}'),
          foregroundPainter: BoxCurveBorderPainter(
            radius: 12,
            continuous: continuous,
            color: selected ? const Color(0xFFFFFFFF) : Colors.white24,
            strokeWidth: selected ? 2.0 : 1.0,
          ),
          child: ClipPath(
            clipper: BoxCurveClipper(radius: 12, continuous: continuous),
            child: DecoratedBox(
              decoration: const BoxDecoration(
                gradient: LinearGradient(
                  colors: <Color>[
                    Color(0xFF06B6D4),
                    Color(0xFFEC4899),
                    Color(0xFFF59E0B),
                  ],
                  begin: Alignment.topLeft,
                  end: Alignment.bottomRight,
                ),
              ),
              child: Stack(
                fit: StackFit.expand,
                children: <Widget>[
                  Padding(
                    padding: const EdgeInsets.all(4),
                    child: ClipPath(
                      clipper: BoxCurveClipper(radius: 9, continuous: continuous),
                      child: BackdropFilter(
                        key: ValueKey<String>('backdrop-${material.keyName}'),
                        filter: ui.ImageFilter.blur(
                          sigmaX: sigma,
                          sigmaY: sigma,
                          tileMode: ui.TileMode.clamp,
                        ),
                        child: ColoredBox(
                          color: tintColor ?? const Color(0x18FFFFFF),
                          child: Center(
                            child: Column(
                              mainAxisSize: MainAxisSize.min,
                              children: <Widget>[
                                Text(
                                  material.label,
                                  style: const TextStyle(
                                    fontSize: 12,
                                    fontWeight: FontWeight.w700,
                                    color: Colors.white,
                                  ),
                                ),
                                Text(
                                  '${sigma.toStringAsFixed(1)}px',
                                  style: const TextStyle(
                                    fontSize: 10,
                                    color: Colors.white70,
                                  ),
                                ),
                              ],
                            ),
                          ),
                        ),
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

final class _ControlsCard extends StatelessWidget {
  const _ControlsCard({
    required this.config,
    required this.onChanged,
  });

  final BlurShowcaseConfig config;
  final ValueChanged<BlurShowcaseConfig> onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final pct = (config.clampedIntensity * 100.0).round();
    return Card(
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text('Intensity', style: theme.textTheme.titleSmall),
                Text(
                  '${config.clampedIntensity.toStringAsFixed(2)} ($pct%)',
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            Slider(
              key: const ValueKey<String>('slider-intensity'),
              value: config.clampedIntensity,
              min: 0.0,
              max: 1.0,
              divisions: 20,
              label: '$pct%',
              onChanged: (v) => onChanged(config.copyWith(intensity: v)),
            ),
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
                    selected: config.tint == tint,
                    onSelected: (_) => onChanged(config.copyWith(tint: tint)),
                  ),
              ],
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                Text('Corner Curve:', style: theme.textTheme.titleSmall),
                for (final curve in ShowcaseCornerCurve.values)
                  ChoiceChip(
                    key: ValueKey<String>(curve.keyName),
                    label: Text(curve.label),
                    selected: config.cornerCurve == curve,
                    onSelected: (_) => onChanged(config.copyWith(cornerCurve: curve)),
                  ),
              ],
            ),
            const SizedBox(height: 10),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text('Corner Radius', style: theme.textTheme.titleSmall),
                Text(
                  '${config.cornerRadius.round()} px',
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            Slider(
              key: const ValueKey<String>('slider-radius'),
              value: config.cornerRadius.clamp(0.0, 48.0),
              min: 0.0,
              max: 48.0,
              divisions: 48,
              onChanged: (v) => onChanged(config.copyWith(cornerRadius: v)),
            ),
          ],
        ),
      ),
    );
  }
}

/// Interactive Flutter shader showcase screen exercising [NvShaderTablePainter] across all 5
/// built-in [ShowcasePreset]s, curated color palettes, `iTime` stepping, animate/pause controls,
/// and live uniform readouts.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

import 'stage_scene.dart';
import 'state.dart';

/// Top-level runnable Flutter showcase application.
final class ShaderShowcaseApp extends StatelessWidget {
  const ShaderShowcaseApp({
    super.key,
    this.initialConfig = const ShaderShowcaseConfig(),
  });

  final ShaderShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView Shader Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF0EA5E9),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: ShaderShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

/// Interactive showcase screen for `nativeview_shader_flutter`.
final class ShaderShowcaseScreen extends StatefulWidget {
  const ShaderShowcaseScreen({
    super.key,
    this.initialConfig = const ShaderShowcaseConfig(),
  });

  final ShaderShowcaseConfig initialConfig;

  @override
  State<ShaderShowcaseScreen> createState() => _ShaderShowcaseScreenState();
}

final class _ShaderShowcaseScreenState extends State<ShaderShowcaseScreen> {
  late ShaderShowcaseConfig _config = widget.initialConfig;

  void _update(ShaderShowcaseConfig next) {
    setState(() => _config = next);
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final uniformBytes = _config.encodeUniformBytes();
    final decodedUniforms = NvShaderUniformsView.tryDecode(uniformBytes);
    final playbackLabel = !_config.animate
        ? 'Static'
        : (_config.paused ? 'Paused' : 'Animating');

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
                        'NativeView Shader Showcase',
                        style: theme.textTheme.titleLarge?.copyWith(
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      Wrap(
                        spacing: 6,
                        runSpacing: 6,
                        children: <Widget>[
                          _StatusBadge(
                            key: const ValueKey<String>('badge-preset'),
                            label: _config.preset.label,
                            color: const Color(0xFF0EA5E9),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-palette'),
                            label: _config.palette.label,
                            color: const Color(0xFF6366F1),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-time'),
                            label: 't=${_config.sanitizedTimeS.toStringAsFixed(2)}s',
                            color: const Color(0xFF06B6D4),
                          ),
                          _StatusBadge(
                            key: const ValueKey<String>('badge-playback'),
                            label: playbackLabel,
                            color: _config.isRunning
                                ? const Color(0xFF10B981)
                                : const Color(0xFF94A3B8),
                          ),
                        ],
                      ),
                    ],
                  ),
                  const SizedBox(height: 6),
                  Text(
                    'Live NvShaderTablePainter rendering built-in presets and typed ShaderUniforms via NvScenePainter.',
                    style: theme.textTheme.bodySmall?.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                  const SizedBox(height: 14),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(14),
                    child: SizedBox(
                      height: ShaderShowcaseConfig.referenceHeight,
                      child: NvShaderSceneStage(
                        key: const ValueKey<String>('shader-scene-stage'),
                        config: _config,
                      ),
                    ),
                  ),
                  const SizedBox(height: 16),
                  Row(
                    mainAxisAlignment: MainAxisAlignment.spaceBetween,
                    children: <Widget>[
                      Text(
                        'All 5 Built-in Presets',
                        style: theme.textTheme.titleSmall,
                      ),
                      OutlinedButton(
                        key: const ValueKey<String>('action-next-preset'),
                        onPressed: () => _update(
                          _config.copyWith(preset: _config.preset.next),
                        ),
                        child: const Text('Next Preset'),
                      ),
                    ],
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: <Widget>[
                      for (final preset in ShowcasePreset.values)
                        ChoiceChip(
                          key: ValueKey<String>(preset.keyName),
                          label: Text(preset.label),
                          selected: _config.preset == preset,
                          onSelected: (_) =>
                              _update(_config.copyWith(preset: preset)),
                        ),
                    ],
                  ),
                  const SizedBox(height: 16),
                  _ControlsCard(config: _config, onChanged: _update),
                  const SizedBox(height: 16),
                  _UniformReadoutCard(
                    config: _config,
                    uniformCount: decodedUniforms?.length ?? 0,
                    uniformBytesLength: uniformBytes.length,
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

final class _ControlsCard extends StatelessWidget {
  const _ControlsCard({
    required this.config,
    required this.onChanged,
  });

  final ShaderShowcaseConfig config;
  final ValueChanged<ShaderShowcaseConfig> onChanged;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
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
                Text('Palette', style: theme.textTheme.titleSmall),
                OutlinedButton(
                  key: const ValueKey<String>('action-cycle-palette'),
                  onPressed: () =>
                      onChanged(config.copyWith(palette: config.palette.next)),
                  child: const Text('Cycle Palette'),
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final palette in ShowcasePalette.values)
                  ChoiceChip(
                    key: ValueKey<String>(palette.keyName),
                    label: Text(palette.label),
                    avatar: CircleAvatar(
                      radius: 7,
                      backgroundColor: palette.swatches.first,
                    ),
                    selected: config.palette == palette,
                    onSelected: (_) =>
                        onChanged(config.copyWith(palette: palette)),
                  ),
              ],
            ),
            const SizedBox(height: 14),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text('Time & Animation', style: theme.textTheme.titleSmall),
                Text(
                  'iTime = ${config.sanitizedTimeS.toStringAsFixed(2)}s',
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            const SizedBox(height: 8),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton.tonal(
                  key: const ValueKey<String>('action-step-time'),
                  onPressed: () => onChanged(config.stepTime(0.25)),
                  child: const Text('Step +0.25s'),
                ),
                OutlinedButton(
                  key: const ValueKey<String>('action-reset-time'),
                  onPressed: () => onChanged(config.resetTime()),
                  child: const Text('Reset Time'),
                ),
                FilledButton(
                  key: const ValueKey<String>('action-toggle-animate'),
                  onPressed: () => onChanged(config.toggleAnimate()),
                  child: Text(config.animate ? 'Animate: On' : 'Animate: Off'),
                ),
                OutlinedButton(
                  key: const ValueKey<String>('action-toggle-pause'),
                  onPressed: config.animate
                      ? () => onChanged(config.togglePause())
                      : null,
                  child: Text(config.paused ? 'Resume' : 'Pause'),
                ),
              ],
            ),
            const SizedBox(height: 12),
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text('Uniform Intensity', style: theme.textTheme.titleSmall),
                Text(
                  config.sanitizedIntensity.toStringAsFixed(2),
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            Slider(
              key: const ValueKey<String>('slider-intensity'),
              value: config.sanitizedIntensity.clamp(0.1, 1.5),
              min: 0.1,
              max: 1.5,
              divisions: 28,
              onChanged: (v) => onChanged(config.copyWith(intensity: v)),
            ),
            const SizedBox(height: 6),
            Wrap(
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    Text('Clip to Bounds', style: theme.textTheme.titleSmall),
                    const SizedBox(width: 6),
                    Switch(
                      key: const ValueKey<String>('switch-clip'),
                      value: config.clipToBounds,
                      onChanged: (v) =>
                          onChanged(config.copyWith(clipToBounds: v)),
                    ),
                  ],
                ),
                for (final curve in ShowcaseCornerCurve.values)
                  ChoiceChip(
                    key: ValueKey<String>(curve.keyName),
                    label: Text(curve.label),
                    selected: config.cornerCurve == curve,
                    onSelected: config.clipToBounds
                        ? (_) => onChanged(config.copyWith(cornerCurve: curve))
                        : null,
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

final class _UniformReadoutCard extends StatelessWidget {
  const _UniformReadoutCard({
    required this.config,
    required this.uniformCount,
    required this.uniformBytesLength,
  });

  final ShaderShowcaseConfig config;
  final int uniformCount;
  final int uniformBytesLength;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final items = config.uniformReadout;
    return Card(
      key: const ValueKey<String>('uniform-readout-card'),
      margin: EdgeInsets.zero,
      child: Padding(
        padding: const EdgeInsets.all(14),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Row(
              mainAxisAlignment: MainAxisAlignment.spaceBetween,
              children: <Widget>[
                Text('Uniform Readout', style: theme.textTheme.titleSmall),
                Text(
                  '${config.preset.fullName} · $uniformCount uniforms ($uniformBytesLength B)',
                  style: theme.textTheme.bodySmall,
                ),
              ],
            ),
            const SizedBox(height: 10),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final item in items)
                  Container(
                    key: ValueKey<String>('uniform-${item.name}'),
                    padding:
                        const EdgeInsets.symmetric(horizontal: 10, vertical: 6),
                    decoration: BoxDecoration(
                      color: theme.colorScheme.surfaceContainerHighest,
                      borderRadius: BorderRadius.circular(8),
                    ),
                    child: Text(
                      '${item.name}: ${item.value}',
                      style: theme.textTheme.bodySmall?.copyWith(
                        fontFamily: 'monospace',
                      ),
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

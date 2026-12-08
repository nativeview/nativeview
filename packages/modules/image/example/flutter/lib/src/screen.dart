/// Interactive Material shell for the standalone web-safe Flutter `nv.image` showcase.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

import 'stage.dart';
import 'state.dart';

final class ImageShowcaseApp extends StatelessWidget {
  const ImageShowcaseApp({
    super.key,
    this.initialConfig = const ImageShowcaseConfig(),
  });

  final ImageShowcaseConfig initialConfig;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'nativeview-image · Flutter Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData.dark(useMaterial3: true).copyWith(
        scaffoldBackgroundColor: const Color(0xFF0B1120),
        colorScheme: const ColorScheme.dark(
          primary: Color(0xFF38BDF8),
          surface: Color(0xFF111827),
        ),
      ),
      home: ImageShowcaseScreen(initialConfig: initialConfig),
    );
  }
}

final class ImageShowcaseScreen extends StatefulWidget {
  const ImageShowcaseScreen({
    super.key,
    this.initialConfig = const ImageShowcaseConfig(),
  });

  final ImageShowcaseConfig initialConfig;

  @override
  State<ImageShowcaseScreen> createState() => _ImageShowcaseScreenState();
}

final class _ImageShowcaseScreenState extends State<ImageShowcaseScreen> {
  late ImageShowcaseConfig _config;
  late final NvSceneImageCache _cache;
  late final InMemoryImageResources _resources;

  @override
  void initState() {
    super.initState();
    _config = widget.initialConfig;
    _cache = NvSceneImageCache(maxEntries: 32);
    _resources = InMemoryImageResources();
  }

  @override
  void dispose() {
    _cache.dispose();
    super.dispose();
  }

  Widget _chipRow<T>(
    String label,
    List<T> items,
    T active,
    String Function(T) labelOf,
    void Function(T) onSelect,
    String keyPrefix,
  ) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: <Widget>[
        SizedBox(
          width: 76,
          child: Text(
            label,
            style: const TextStyle(
              fontSize: 12,
              fontWeight: FontWeight.w600,
              color: Color(0xFF94A3B8),
            ),
          ),
        ),
        Expanded(
          child: Wrap(
            spacing: 6,
            runSpacing: 6,
            children: <Widget>[
              for (final item in items)
                ChoiceChip(
                  key: ValueKey<String>('$keyPrefix-${labelOf(item)}'),
                  label: Text(labelOf(item)),
                  selected: item == active,
                  onSelected: (_) => onSelect(item),
                ),
            ],
          ),
        ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final stageSize = _config.stage.size;
    return Scaffold(
      body: SafeArea(
        child: SingleChildScrollView(
          padding: const EdgeInsets.all(20),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: <Widget>[
              const Text(
                'nativeview-image · Flutter Showcase',
                style: TextStyle(fontSize: 20, fontWeight: FontWeight.bold),
              ),
              const SizedBox(height: 4),
              Text(
                _config.altText,
                key: const ValueKey<String>('showcase-alt-readout'),
                style: const TextStyle(fontSize: 12, color: Color(0xFF94A3B8)),
              ),
              const SizedBox(height: 14),
              Container(
                padding: const EdgeInsets.all(14),
                decoration: BoxDecoration(
                  color: const Color(0xFF111827),
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: const Color(0xFF1E293B)),
                ),
                child: Column(
                  children: <Widget>[
                    _chipRow<ImagePreset>(
                      'Preset',
                      ImagePreset.values,
                      _config.preset,
                      (p) => p.label,
                      (p) => setState(() => _config = _config.copyWith(preset: p)),
                      'preset',
                    ),
                    const SizedBox(height: 8),
                    _chipRow<FitOption>(
                      'Fit',
                      FitOption.values,
                      _config.fit,
                      (f) => f.label,
                      (f) => setState(() => _config = _config.copyWith(fit: f)),
                      'fit',
                    ),
                    const SizedBox(height: 8),
                    _chipRow<SamplingOption>(
                      'Sampling',
                      SamplingOption.values,
                      _config.sampling,
                      (s) => s.label,
                      (s) => setState(() => _config = _config.copyWith(sampling: s)),
                      'sampling',
                    ),
                    const SizedBox(height: 8),
                    _chipRow<TintOption>(
                      'Tint',
                      TintOption.values,
                      _config.tint,
                      (t) => t.label,
                      (t) => setState(() => _config = _config.copyWith(tint: t)),
                      'tint',
                    ),
                    const SizedBox(height: 8),
                    Row(
                      children: <Widget>[
                        Expanded(
                          child: _chipRow<StageShapeOption>(
                            'Stage',
                            StageShapeOption.values,
                            _config.stage,
                            (s) => s.label,
                            (s) => setState(() => _config = _config.copyWith(stage: s)),
                            'stage',
                          ),
                        ),
                        FilterChip(
                          key: const ValueKey<String>('toggle-rounded'),
                          label: const Text('Rounded 18px'),
                          selected: _config.rounded,
                          onSelected: (v) => setState(() => _config = _config.copyWith(rounded: v)),
                        ),
                      ],
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 16),
              Container(
                height: 224,
                alignment: Alignment.center,
                decoration: BoxDecoration(
                  color: const Color(0xFF111827),
                  borderRadius: BorderRadius.circular(12),
                  border: Border.all(color: const Color(0xFF1E293B)),
                ),
                child: Container(
                  width: stageSize.width,
                  height: stageSize.height,
                  decoration: BoxDecoration(
                    borderRadius: BorderRadius.circular(_config.cornerRadius),
                    border: Border.all(color: const Color(0xFF38BDF8), width: 1.5),
                  ),
                  child: NvImageSceneStage(
                    key: const ValueKey<String>('primary-image-stage'),
                    config: _config,
                    resources: _resources,
                    imageCache: _cache,
                  ),
                ),
              ),
              const SizedBox(height: 16),
              Row(
                children: <Widget>[
                  for (final fit in FitOption.values)
                    Expanded(
                      child: Container(
                        margin: const EdgeInsets.symmetric(horizontal: 4),
                        padding: const EdgeInsets.all(8),
                        decoration: BoxDecoration(
                          color: const Color(0xFF111827),
                          borderRadius: BorderRadius.circular(10),
                          border: Border.all(
                            color: fit == _config.fit
                                ? const Color(0xFF38BDF8)
                                : const Color(0xFF1E293B),
                          ),
                        ),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: <Widget>[
                            Text(
                              fit.label,
                              style: TextStyle(
                                fontSize: 11,
                                fontWeight: FontWeight.w600,
                                color: fit == _config.fit
                                    ? const Color(0xFF38BDF8)
                                    : const Color(0xFF94A3B8),
                              ),
                            ),
                            const SizedBox(height: 6),
                            SizedBox(
                              height: 84,
                              width: double.infinity,
                              child: NvImageSceneStage(
                                key: ValueKey<String>('compare-stage-${fit.label}'),
                                config: _config,
                                resources: _resources,
                                imageCache: _cache,
                                fitOverride: fit,
                                cornerRadiusOverride: 0.0,
                              ),
                            ),
                          ],
                        ),
                      ),
                    ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

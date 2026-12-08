/// Interactive Material 3 Flutter showcase app exercising `nativeview_system_env_dart`.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_system_env_dart/web.dart' as nv;

import 'cards.dart';
import 'controller.dart';
import 'presets.dart';
import 'provider.dart';

/// Root Flutter application wrapping [SystemEnvShowcaseScreen].
final class SystemEnvShowcaseApp extends StatelessWidget {
  const SystemEnvShowcaseApp({
    super.key,
    this.controller,
    this.accentColor,
    this.timezone,
  });

  final SystemEnvShowcaseController? controller;
  final Color? accentColor;
  final String? timezone;

  @override
  Widget build(BuildContext context) {
    return MaterialApp(
      title: 'NativeView SystemEnv Showcase',
      debugShowCheckedModeBanner: false,
      theme: ThemeData(
        brightness: Brightness.light,
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF007AFF),
          brightness: Brightness.light,
        ),
        useMaterial3: true,
      ),
      darkTheme: ThemeData(
        brightness: Brightness.dark,
        colorScheme: ColorScheme.fromSeed(
          seedColor: const Color(0xFF5E5CE6),
          brightness: Brightness.dark,
        ),
        useMaterial3: true,
      ),
      home: SystemEnvShowcaseScreen(
        controller: controller,
        accentColor: accentColor,
        timezone: timezone,
      ),
    );
  }
}

/// Interactive system-environment showcase screen backed by [SystemEnvShowcaseController].
final class SystemEnvShowcaseScreen extends StatefulWidget {
  const SystemEnvShowcaseScreen({
    super.key,
    this.controller,
    this.accentColor,
    this.timezone,
  });

  final SystemEnvShowcaseController? controller;
  final Color? accentColor;
  final String? timezone;

  @override
  State<SystemEnvShowcaseScreen> createState() => _SystemEnvShowcaseScreenState();
}

final class _SystemEnvShowcaseScreenState extends State<SystemEnvShowcaseScreen> {
  late SystemEnvShowcaseController _controller;
  late bool _ownsController;

  @override
  void initState() {
    super.initState();
    _ownsController = widget.controller == null;
    _controller = widget.controller ?? SystemEnvShowcaseController();
  }

  void _syncFromContext({required bool notify}) {
    final media = MediaQuery.of(context);
    final locale = _resolvePlatformLocale(context);
    _controller.syncFromFlutter(
      media,
      locale,
      accentColor: widget.accentColor,
      timezone: widget.timezone,
      notify: notify,
    );
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _syncFromContext(notify: false);
  }

  @override
  void didUpdateWidget(covariant SystemEnvShowcaseScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    final controllerChanged = oldWidget.controller != widget.controller;
    if (controllerChanged) {
      if (_ownsController) {
        _controller.dispose();
      }
      _ownsController = widget.controller == null;
      _controller = widget.controller ?? SystemEnvShowcaseController();
    }
    if (controllerChanged ||
        oldWidget.accentColor != widget.accentColor ||
        oldWidget.timezone != widget.timezone) {
      _syncFromContext(notify: false);
    }
  }

  @override
  void dispose() {
    if (_ownsController) {
      _controller.dispose();
    }
    super.dispose();
  }

  Locale _resolvePlatformLocale(BuildContext context) {
    return View.of(context).platformDispatcher.locale;
  }

  @override
  Widget build(BuildContext context) {
    return AnimatedBuilder(
      animation: _controller,
      builder: (BuildContext context, Widget? _) {
        final activeTheme = _controller.activeTheme;
        final activeLocale = _controller.activeLocale;
        final accent = unpackRgbaToFlutterColor(activeTheme.accentRgba);
        final isDark = activeTheme.colorScheme == nv.RawColorScheme.dark;
        final isHighContrast = activeTheme.contrast == nv.RawContrastLevel.high;

        final palette = isDark
            ? ColorScheme.dark(
                primary: accent,
                surface: isHighContrast ? const Color(0xFF000000) : const Color(0xFF141B2D),
                onSurface: Colors.white,
              )
            : ColorScheme.light(
                primary: accent,
                surface: isHighContrast ? Colors.white : const Color(0xFFF8FAFC),
                onSurface: const Color(0xFF0F172A),
              );

        return Theme(
          data: ThemeData(
            useMaterial3: true,
            colorScheme: palette,
            scaffoldBackgroundColor: isDark
                ? (isHighContrast ? const Color(0xFF000000) : const Color(0xFF0B1120))
                : (isHighContrast ? Colors.white : const Color(0xFFF1F5F9)),
          ),
          child: Builder(
            builder: (BuildContext themedContext) {
              return Scaffold(
                body: SafeArea(
                  child: SingleChildScrollView(
                    padding: const EdgeInsets.all(16),
                    child: Center(
                      child: ConstrainedBox(
                        constraints: const BoxConstraints(maxWidth: 880),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: <Widget>[
                            _buildHeader(themedContext),
                            const SizedBox(height: 12),
                            ThemeSnapshotCard(
                              theme: activeTheme,
                              accent: accent,
                              isOverridden: _controller.isThemeOverridden,
                            ),
                            const SizedBox(height: 12),
                            LocaleSnapshotCard(
                              locale: activeLocale,
                              accent: accent,
                              isOverridden: _controller.isLocaleOverridden,
                            ),
                            const SizedBox(height: 12),
                            _buildSimulationCard(themedContext, activeTheme),
                            const SizedBox(height: 12),
                            EventLogCard(
                              events: _controller.events,
                              onClear: _controller.clearLog,
                            ),
                          ],
                        ),
                      ),
                    ),
                  ),
                ),
              );
            },
          ),
        );
      },
    );
  }

  Widget _buildHeader(BuildContext context) {
    final textTheme = Theme.of(context).textTheme;
    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Wrap(
              spacing: 8,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                Text(
                  'NativeView SystemEnv Showcase',
                  style: textTheme.titleLarge?.copyWith(fontWeight: FontWeight.w600),
                ),
                showcaseBadge(
                  key: const ValueKey<String>('badge-mode'),
                  label: _controller.hasAnyOverride ? 'Override Active' : 'Live MediaQuery',
                  color: _controller.hasAnyOverride ? Colors.orange : Colors.green,
                ),
                showcaseBadge(
                  key: const ValueKey<String>('badge-theme-events'),
                  label: 'theme_changed: ${_controller.themeEventCount}',
                  color: Colors.blue,
                ),
                showcaseBadge(
                  key: const ValueKey<String>('badge-locale-events'),
                  label: 'locale_changed: ${_controller.localeEventCount}',
                  color: Colors.purple,
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text('Host: ${_controller.backendSummary}', style: textTheme.bodySmall),
            const SizedBox(height: 12),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                FilledButton.icon(
                  key: const ValueKey<String>('action-refresh-live'),
                  onPressed: () {
                    _controller.refreshLive(
                      MediaQuery.of(context),
                      _resolvePlatformLocale(context),
                      accentColor: widget.accentColor,
                      timezone: widget.timezone,
                    );
                  },
                  icon: const Icon(Icons.refresh, size: 18),
                  label: const Text('Refresh Live OS'),
                ),
                if (_controller.hasAnyOverride)
                  OutlinedButton(
                    key: const ValueKey<String>('action-clear-overrides'),
                    onPressed: _controller.clearOverrides,
                    child: const Text('Clear Overrides'),
                  ),
              ],
            ),
            if (_controller.lastError != null) ...<Widget>[
              const SizedBox(height: 8),
              Text(
                'Error: ${_controller.lastError}',
                key: const ValueKey<String>('host-last-error'),
                style: textTheme.bodySmall?.copyWith(color: Colors.redAccent),
              ),
            ],
          ],
        ),
      ),
    );
  }

  Widget _buildSimulationCard(BuildContext context, nv.RawThemeSnapshot theme) {
    final textTheme = Theme.of(context).textTheme;
    final fontScale = (theme.fontScaleX1000 / 1000.0).clamp(0.5, 3.5);
    final dpr = (theme.scaleFactorX100 / 100.0).clamp(0.5, 4.0);

    return Card(
      child: Padding(
        padding: const EdgeInsets.all(16),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: <Widget>[
            Text(
              'Interactive Simulation & Override Presets',
              style: textTheme.titleMedium?.copyWith(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 10),
            Text('Theme Presets', style: textTheme.labelLarge),
            const SizedBox(height: 6),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in SystemEnvCatalog.themePresets)
                  OutlinedButton(
                    key: ValueKey<String>(preset.keyName),
                    onPressed: () => _controller.applyThemePreset(preset),
                    child: Text(preset.label),
                  ),
              ],
            ),
            const SizedBox(height: 12),
            Wrap(
              spacing: 12,
              runSpacing: 8,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                OutlinedButton(
                  key: const ValueKey<String>('toggle-scheme-light'),
                  onPressed: () => _controller.setColorScheme(nv.RawColorScheme.light),
                  child: const Text('Light'),
                ),
                OutlinedButton(
                  key: const ValueKey<String>('toggle-scheme-dark'),
                  onPressed: () => _controller.setColorScheme(nv.RawColorScheme.dark),
                  child: const Text('Dark'),
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('High Contrast'),
                    Switch(
                      key: const ValueKey<String>('switch-high-contrast'),
                      value: theme.contrast == nv.RawContrastLevel.high,
                      onChanged: (bool value) => _controller.setContrast(
                        value ? nv.RawContrastLevel.high : nv.RawContrastLevel.standard,
                      ),
                    ),
                  ],
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Reduced Motion'),
                    Switch(
                      key: const ValueKey<String>('switch-reduced-motion'),
                      value: theme.reducedMotion,
                      onChanged: _controller.setReducedMotion,
                    ),
                  ],
                ),
                Row(
                  mainAxisSize: MainAxisSize.min,
                  children: <Widget>[
                    const Text('Reduced Transparency'),
                    Switch(
                      key: const ValueKey<String>('switch-reduced-transparency'),
                      value: theme.reducedTransparency,
                      onChanged: _controller.setReducedTransparency,
                    ),
                  ],
                ),
              ],
            ),
            const SizedBox(height: 8),
            Text('Font Scale: ${SystemEnvCatalog.fontScaleText(theme.fontScaleX1000)}'),
            Slider(
              key: const ValueKey<String>('slider-font-scale'),
              value: fontScale,
              min: 0.50,
              max: 3.50,
              divisions: 60,
              onChanged: _controller.setFontScale,
            ),
            Text('Display Scale (DPR): ${SystemEnvCatalog.scaleFactorText(theme.scaleFactorX100)}'),
            Slider(
              key: const ValueKey<String>('slider-dpr'),
              value: dpr,
              min: 0.50,
              max: 4.00,
              divisions: 14,
              onChanged: _controller.setScaleFactor,
            ),
            const Divider(),
            Text('Locale Presets (parsePlatformLocale)', style: textTheme.labelLarge),
            const SizedBox(height: 6),
            Wrap(
              spacing: 8,
              runSpacing: 8,
              children: <Widget>[
                for (final preset in SystemEnvCatalog.localePresets)
                  OutlinedButton(
                    key: ValueKey<String>(preset.keyName),
                    onPressed: () => _controller.applyLocalePreset(preset),
                    child: Text(preset.label),
                  ),
              ],
            ),
          ],
        ),
      ),
    );
  }
}

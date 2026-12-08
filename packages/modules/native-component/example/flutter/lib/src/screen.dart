/// Interactive showcase screen mounting live [NvCanvasView] + [NvNativeComponentFlutterOverlay]
/// with reactive prop controls, dynamic registry/component swapping, and a live custom-event log.
library;

import 'package:flutter/material.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_native_component_flutter/nativeview_native_component_flutter.dart';

import 'controller.dart';
import 'rating_card.dart';
import 'state.dart';

/// Main interactive screen for the `nativeview_native_component_flutter` showcase.
final class ShowcaseScreen extends StatefulWidget {
  const ShowcaseScreen({
    super.key,
    this.controller,
    this.registry,
    this.onRatingCardEmitCaptured,
  });

  /// Optional caller-owned controller (useful for tests observing events and listener teardown).
  final ShowcaseCanvasController? controller;

  /// Optional caller-owned registry (defaults to a fresh [NvNativeComponentRegistry]).
  final NvNativeComponentRegistry<NvNativeComponentBuilder>? registry;

  /// Optional test hook observing the latest [NvNativeComponentEmit] passed to `RatingCard`.
  final void Function(NvNativeComponentEmit emit)? onRatingCardEmitCaptured;

  @override
  State<ShowcaseScreen> createState() => _ShowcaseScreenState();
}

final class _ShowcaseScreenState extends State<ShowcaseScreen> {
  bool _ownsController = false;
  late ShowcaseCanvasController _controller;
  late NvNativeComponentRegistry<NvNativeComponentBuilder> _registry;
  late NvNativeComponentFlutterOverlay _overlay;

  ShowcaseState get _state => _controller.state;

  void _attachController(ShowcaseCanvasController? external) {
    if (external != null) {
      _ownsController = false;
      _controller = external;
      _controller.addListener(_onControllerStateChanged);
    } else {
      _ownsController = true;
      _controller = ShowcaseCanvasController(
        ShowcaseState(),
        onStateChanged: _onControllerStateChanged,
      );
    }
  }

  void _detachController() {
    if (_ownsController) {
      _controller.dispose();
    } else {
      _controller.removeListener(_onControllerStateChanged);
    }
  }

  void _bindRegistry(NvNativeComponentRegistry<NvNativeComponentBuilder>? external) {
    _registry = external ?? NvNativeComponentRegistry<NvNativeComponentBuilder>();
    if (_registry.find(kRatingCardComponent) == null) {
      registerDefaultShowcaseComponents(
        _registry,
        onRatingCardBuilt: widget.onRatingCardEmitCaptured,
      );
    }
    _overlay = NvNativeComponentFlutterOverlay(registry: _registry);
  }

  @override
  void initState() {
    super.initState();
    _attachController(widget.controller);
    _bindRegistry(widget.registry);
  }

  @override
  void didUpdateWidget(covariant ShowcaseScreen oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.controller, widget.controller)) {
      _detachController();
      _attachController(widget.controller);
    }
    if (!identical(oldWidget.registry, widget.registry)) {
      _bindRegistry(widget.registry);
    }
  }

  @override
  void dispose() {
    _detachController();
    super.dispose();
  }

  void _onControllerStateChanged() {
    if (mounted) {
      setState(() {});
    }
  }

  void _mutate(VoidCallback fn) {
    setState(() {
      fn();
      _controller.syncFromState();
    });
  }

  void _toggleLegacyBannerRegistration(bool register) {
    setState(() {
      _state.legacyBannerRegistered = register;
      if (register) {
        _registry.register(
          kUnregisteredBannerComponent,
          (context, props, emit) => StatusBannerView(
            componentName: kUnregisteredBannerComponent,
            propsBytes: props,
          ),
        );
        _state.lastOp = 'Registered $kUnregisteredBannerComponent';
      } else {
        _registry.unregister(kUnregisteredBannerComponent);
        _state.lastOp = 'Unregistered $kUnregisteredBannerComponent';
      }
      // Replacing the overlay instance notifies NvCanvasView to re-evaluate the registry immediately.
      _overlay = NvNativeComponentFlutterOverlay(registry: _registry);
      _controller.syncFromState();
    });
  }

  @override
  Widget build(BuildContext context) {
    return Scaffold(
      appBar: AppBar(
        title: const Text('NativeView Native Component — Flutter Showcase'),
      ),
      body: SingleChildScrollView(
        padding: const EdgeInsets.all(16.0),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: <Widget>[
            Wrap(
              spacing: 8.0,
              runSpacing: 8.0,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                FilterChip(
                  key: const Key('ctrl-interactive'),
                  label: const Text('Interactive'),
                  selected: _state.interactive,
                  onSelected: (_) => _mutate(_state.toggleInteractive),
                ),
                OutlinedButton(
                  key: const Key('ctrl-variant'),
                  onPressed: () => _mutate(_state.cycleVariant),
                  child: Text('Variant: ${_state.variant}'),
                ),
                OutlinedButton(
                  key: const Key('ctrl-title'),
                  onPressed: () => _mutate(_state.cycleTitle),
                  child: const Text('Cycle Title'),
                ),
                for (var i = 0; i < kAccentPresets.length; i++)
                  ChoiceChip(
                    key: Key('ctrl-accent-${kAccentPresets[i].keyId}'),
                    label: Text(kAccentPresets[i].label),
                    selected: _state.accentIndex == i,
                    onSelected: (_) => _mutate(() => _state.selectAccent(i)),
                  ),
              ],
            ),
            const SizedBox(height: 10.0),
            Wrap(
              spacing: 8.0,
              runSpacing: 8.0,
              crossAxisAlignment: WrapCrossAlignment.center,
              children: <Widget>[
                FilterChip(
                  key: const Key('ctrl-register-legacy'),
                  label: const Text('Register Legacy Banner'),
                  selected: _state.legacyBannerRegistered,
                  onSelected: _toggleLegacyBannerRegistration,
                ),
                OutlinedButton(
                  key: const Key('ctrl-swap-secondary'),
                  onPressed: () => _mutate(_state.toggleSecondaryComponentName),
                  child: Text('Secondary Node: ${_state.secondaryComponentName}'),
                ),
              ],
            ),
            const SizedBox(height: 16.0),
            const Text(
              'Live NvCanvasView + NvNativeComponentFlutterOverlay',
              style: TextStyle(fontWeight: FontWeight.w600),
            ),
            const SizedBox(height: 8.0),
            SizedBox(
              height: kShowcaseStageHeight,
              child: NvCanvasView(
                controller: _controller,
                overlays: <NvTableOverlay<NvOverlayNodeSnapshot>>[_overlay],
              ),
            ),
            const SizedBox(height: 16.0),
            Card(
              child: Padding(
                padding: const EdgeInsets.all(12.0),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: <Widget>[
                    Text(
                      _state.propsSummary(),
                      key: const Key('props-summary'),
                      style: const TextStyle(fontSize: 12.5),
                    ),
                    const SizedBox(height: 6.0),
                    Text(
                      _state.eventsSummary(),
                      key: const Key('events-summary'),
                      style: const TextStyle(fontSize: 12.5, color: Color(0xFF94A3B8)),
                    ),
                    const SizedBox(height: 4.0),
                    Text(
                      'Last Op: ${_state.lastOp}',
                      key: const Key('last-op'),
                      style: const TextStyle(fontSize: 11.5, color: Color(0xFF64748B)),
                    ),
                    if (_state.eventLog.isNotEmpty) ...<Widget>[
                      const Divider(height: 16.0),
                      const Text(
                        'Event Log',
                        style: TextStyle(fontSize: 12.0, fontWeight: FontWeight.w600),
                      ),
                      const SizedBox(height: 4.0),
                      Column(
                        key: const Key('event-log'),
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: <Widget>[
                          for (final entry in _state.eventLog)
                            Text(
                              entry.format(),
                              style: const TextStyle(fontSize: 11.5, color: Color(0xFFCBD5E1)),
                            ),
                        ],
                      ),
                    ],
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

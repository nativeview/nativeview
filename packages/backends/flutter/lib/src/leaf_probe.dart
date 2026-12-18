/// Intrinsic leaf measurement from the real Flutter control an [NvTableOverlay] mounts: the control
/// is laid out offscreen (its own [BuildOwner] / [PipelineOwner], no frame) under loose
/// constraints, so a leaf gets the size the overlay will actually draw instead of a fixed policy box.
library;

import 'dart:collection' show LinkedHashMap;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Natural size of [control] laid out offscreen under loose constraints, rounded up; `null` when no
/// [WidgetsBinding] exists (no view to take text scaling from) or the control reports no size.
///
/// [control] is wrapped in the implicit view's [MediaQuery] and an LTR [Directionality]; it must
/// supply any further ancestors it needs (e.g. `Material`).
Size? nvProbeWidgetSize(Widget control) {
  final MediaQueryData media;
  try {
    final dispatcher = WidgetsBinding.instance.platformDispatcher;
    final view = dispatcher.implicitView ?? (dispatcher.views.isEmpty ? null : dispatcher.views.first);
    media = view == null ? const MediaQueryData() : MediaQueryData.fromView(view);
  } on FlutterError {
    return null; // `WidgetsBinding` not initialized.
  }
  final focus = FocusManager();
  final buildOwner = BuildOwner(focusManager: focus);
  final pipeline = PipelineOwner();
  final root = _NvProbeRoot();
  pipeline.rootNode = root;
  root.scheduleInitialLayout();
  final element = RenderObjectToWidgetAdapter<RenderBox>(
    container: root,
    child: MediaQuery(
      data: media,
      child: Directionality(textDirection: TextDirection.ltr, child: control),
    ),
  ).attachToRenderTree(buildOwner);
  try {
    pipeline.flushLayout();
    final size = root.hasSize ? root.size : Size.zero;
    final ok = size.width.isFinite && size.height.isFinite && size.width > 0.0 && size.height > 0.0;
    return ok ? Size(size.width.ceilToDouble(), size.height.ceilToDouble()) : null;
  } finally {
    RenderObjectToWidgetAdapter<RenderBox>(container: root).attachToRenderTree(buildOwner, element);
    buildOwner.buildScope(element);
    buildOwner.finalizeTree();
    pipeline.rootNode = null;
    root.dispose();
    pipeline.dispose();
    focus.dispose();
  }
}

/// Root render box giving its child loose, unbounded constraints and taking the child's size.
final class _NvProbeRoot extends RenderBox with RenderObjectWithChildMixin<RenderBox> {
  @override
  BoxConstraints get constraints => const BoxConstraints();

  @override
  void performLayout() {
    final c = child;
    if (c == null) {
      size = Size.zero;
      return;
    }
    c.layout(constraints, parentUsesSize: true);
    size = c.size;
  }
}

/// Measures leaves realized by one real Flutter control (one instance per overlay): sizes each leaf
/// to the control's natural border box ([nvProbeWidgetSize]) and remembers the last natural height;
/// when the control cannot be laid out, [measure] falls back to the shared content measure at that
/// last natural height ([defaultHeight], the policy height, before any).
final class NvNativeLeafProbe {
  NvNativeLeafProbe({required this.defaultHeight, this.cacheCapacity = 64});

  /// Height the content-measure fallback uses before any control was measured.
  final double defaultHeight;

  /// Natural sizes kept, keyed by what the control shows (oldest dropped first).
  final int cacheCapacity;

  double? _lastHeight;
  final LinkedHashMap<Object, Size> _sizes = LinkedHashMap<Object, Size>();

  /// Last natural control height, else [defaultHeight].
  double get fallbackHeight => _lastHeight ?? defaultHeight;

  /// Natural size of the control [build] returns, memoized under [key] (everything the control's
  /// size depends on, e.g. its labels and font); `null` when it cannot be laid out.
  Size? naturalSize(Object key, Widget Function() build) {
    final cached = _sizes.remove(key);
    final size = cached ?? nvProbeWidgetSize(build());
    if (size == null) return null;
    _sizes[key] = size;
    if (_sizes.length > cacheCapacity) _sizes.remove(_sizes.keys.first);
    _lastHeight = size.height;
    return size;
  }

  /// Content-box size of a leaf whose border box is the control [build] returns (`null` with
  /// visual children): its natural width clamped like [NvLeafMeasureInput.measureClampedBox]
  /// (`minWidth(naturalWidth)` under min-content) at its natural height. Without a natural size it
  /// returns `fallback(fallbackHeight)`.
  NvLeafMeasureSize? measure(
    NvLeafMeasureInput input, {
    required Object key,
    required Widget Function() build,
    required double Function(double naturalWidth) minWidth,
    required NvLeafMeasureSize? Function(double minHeight) fallback,
  }) {
    if (input.hasVisualChildren) return null;
    final size = naturalSize(key, build);
    if (size == null) return fallback(fallbackHeight);
    return input.measureClampedBox(size.width, size.height, minWidth: minWidth(size.width));
  }
}

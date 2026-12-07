/// Flutter [NvTableOverlay] for `nv.native_component` ([NativeComponentTable]): mounts the widget
/// the registered [NvNativeComponentBuilder] of each node's component name builds, rebuilds it on
/// props changes, recreates it on a name change, reports its events as non-bubbling custom named
/// events with payload, and shows [NvNativeComponentPlaceholder] (one diagnostic per name) for
/// unregistered or oversized names.
library;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_native_component_dart/nativeview_native_component_dart.dart';

/// Reports a component event: custom event [name] (e.g. `onChange`) with `NvBinValue` payload
/// [data]; `false` when dropped (widget disposed, surface disposed, or the host is building).
typedef NvNativeComponentEmit = bool Function(String name, [Uint8List? data]);

/// Builds the widget of one component name from its `NvBinValue` map [props] bytes.
typedef NvNativeComponentBuilder = Widget Function(BuildContext context, Uint8List props, NvNativeComponentEmit emit);

/// The process-wide registry [NvNativeComponentFlutterOverlay] reads by default.
final NvNativeComponentRegistry<NvNativeComponentBuilder> nvNativeComponents =
    NvNativeComponentRegistry<NvNativeComponentBuilder>();

/// Frame-independent snapshot of one live `nv.native_component` node.
final class NvNativeComponentOverlaySnapshot extends NvOverlayNodeSnapshot {
  const NvNativeComponentOverlaySnapshot({
    required super.nodeId,
    required super.rect,
    required super.textStyle,
    required super.visible,
    required super.disabled,
    required super.zOrder,
    super.clipRect,
    super.transform,
    required this.name,
    required this.props,
  });

  /// Component name (the React Native `codegenNativeComponent` name).
  final String name;

  /// `NvBinValue` map bytes (empty when absent or over the props cap).
  final Uint8List props;

  @override
  bool operator ==(Object other) =>
      other is NvNativeComponentOverlaySnapshot &&
      other.nodeId == nodeId &&
      other.rect == rect &&
      other.textStyle == textStyle &&
      other.visible == visible &&
      other.disabled == disabled &&
      other.zOrder == zOrder &&
      other.clipRect == clipRect &&
      other.transform == transform &&
      other.name == name &&
      (identical(other.props, props) || listEquals(other.props, props));

  @override
  int get hashCode => Object.hash(nodeId, rect, textStyle, visible, disabled, zOrder, clipRect, transform, name, props.length);
}

/// Interactive `nv.native_component` overlay, mounted via [NvCanvasView.overlays].
final class NvNativeComponentFlutterOverlay extends NvTableOverlay<NvNativeComponentOverlaySnapshot> {
  /// Resolves names in [registry] (default: [nvNativeComponents]).
  const NvNativeComponentFlutterOverlay({NvNativeComponentRegistry<NvNativeComponentBuilder>? registry})
      : _registry = registry;

  final NvNativeComponentRegistry<NvNativeComponentBuilder>? _registry;

  NvNativeComponentRegistry<NvNativeComponentBuilder> get registry => _registry ?? nvNativeComponents;

  @override
  Key64 get tableKey => NativeComponentTable.key;

  @override
  NvNativeComponentOverlaySnapshot? capture(
    NvSceneTree tree,
    TableReader table,
    int row,
    int index,
    Rect visualRect,
    NvTextStyle textStyle, {
    required bool visible,
    required bool disabled,
    required int zOrder,
    Rect? clipRect,
    NvAffine2D? transform,
    NvSceneResources? resources,
  }) {
    final s = tree.s;
    final id = table.resource(row, NativeComponentTable.props);
    final payload = id == 0 ? null : resources?.payload(id, expectedKind: NativeComponentTable.propsResourceKind);
    return NvNativeComponentOverlaySnapshot(
      nodeId: s.nodeId(index),
      rect: visualRect,
      textStyle: textStyle,
      visible: visible,
      disabled: disabled,
      zOrder: zOrder,
      clipRect: clipRect,
      transform: transform,
      name: s.str(table, row, NativeComponentTable.component),
      props: nvNativeComponentProps(payload),
    );
  }

  @override
  Widget buildOverlay(BuildContext context, NvCanvasController controller, NvNativeComponentOverlaySnapshot snapshot) {
    final builder = registry.find(snapshot.name);
    if (builder == null) {
      NvNativeComponentPlaceholder.warnOnce(snapshot.name);
      return NvNativeComponentPlaceholder(key: ValueKey<String>(snapshot.name), name: snapshot.name);
    }
    return IgnorePointer(
      ignoring: snapshot.disabled,
      child: _NvNativeComponentHost(
        key: ValueKey<String>(snapshot.name),
        controller: controller,
        nodeId: snapshot.nodeId,
        props: snapshot.props,
        builder: builder,
      ),
    );
  }
}

/// Owns one registered component's emit callback for the lifetime of its name on a node.
class _NvNativeComponentHost extends StatefulWidget {
  const _NvNativeComponentHost({
    super.key,
    required this.controller,
    required this.nodeId,
    required this.props,
    required this.builder,
  });

  final NvCanvasController controller;
  final int nodeId;
  final Uint8List props;
  final NvNativeComponentBuilder builder;

  @override
  State<_NvNativeComponentHost> createState() => _NvNativeComponentHostState();
}

class _NvNativeComponentHostState extends State<_NvNativeComponentHost> {
  bool _emit(String name, [Uint8List? data]) {
    final c = widget.controller;
    if (!mounted || c.isDisposed || name.isEmpty) return false;
    // Like the native hosts, events raised while the host reconciles (build/layout/paint) drop.
    if (SchedulerBinding.instance.schedulerPhase == SchedulerPhase.persistentCallbacks) return false;
    c.dispatch(<RuntimeEvent>[
      RuntimeEvent.custom(widget.nodeId, name,
          data: data,
          flags: nvEventFlagNoBubble,
          timestampUs: DateTime.now().microsecondsSinceEpoch),
    ]);
    return true;
  }

  @override
  Widget build(BuildContext context) => widget.builder(context, widget.props, _emit);
}

/// Placeholder of an unregistered (or oversized) component name: its label in a magenta-tinted
/// box drawn with the shared policy colors.
class NvNativeComponentPlaceholder extends StatelessWidget {
  const NvNativeComponentPlaceholder({super.key, required this.name});

  final String name;

  static final Set<String> _warned = <String>{};

  /// Logs the placeholder label once per [name] per process; `true` when this call logged.
  static bool warnOnce(String name) {
    if (!_warned.add(name)) return false;
    debugPrint(nvNativeComponentPlaceholderLabel(name));
    return true;
  }

  /// Fill color.
  static Color get fill => rgbaColor(NvNativeComponentPolicy.nativeComponentPlaceholderFillRgba);

  /// Border and label color.
  static Color get stroke => rgbaColor(NvNativeComponentPolicy.nativeComponentPlaceholderStrokeRgba);

  /// Converts a packed engine `Rgba` word (`r | g << 8 | b << 16 | a << 24`) to a [Color].
  static Color rgbaColor(int rgba) =>
      Color.fromARGB((rgba >> 24) & 0xFF, rgba & 0xFF, (rgba >> 8) & 0xFF, (rgba >> 16) & 0xFF);

  @override
  Widget build(BuildContext context) => DecoratedBox(
        decoration: BoxDecoration(color: fill, border: Border.all(color: stroke)),
        child: Center(
          child: Text(
            nvNativeComponentPlaceholderLabel(name),
            textAlign: TextAlign.center,
            textDirection: TextDirection.ltr,
            style: TextStyle(color: stroke, fontSize: 12),
          ),
        ),
      );
}

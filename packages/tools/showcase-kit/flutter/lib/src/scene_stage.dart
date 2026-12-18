import 'package:flutter/foundation.dart' show protected;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart' show WidgetsBinding;
import 'package:nativeview_flutter/web.dart';

/// One frame a [SceneStageBox] paints: the scene and the resources its tables resolve.
abstract interface class SceneStageFrame {
  NvSceneTree get tree;
  NvSceneResources? get resources;
}

/// A [RenderBox] that paints an in-memory scene frame built from [config] through an
/// [NvScenePainter], rebuilding the frame only when the config or the laid-out size changes.
abstract class SceneStageBox<C, F extends SceneStageFrame> extends RenderBox {
  SceneStageBox(this._config, this._painter);

  C _config;
  NvScenePainter _painter;
  F? _frame;
  Size? _frameSize;
  int _generation = 0;
  bool _disposed = false;

  C get config => _config;
  set config(C value) {
    if (_config == value) return;
    _config = value;
    invalidateFrame();
  }

  /// How many frames this stage has built (`1` for the first).
  int get generation => _generation;

  /// The size the stage asks its parent for.
  @protected
  Size get preferredSize;

  /// Builds the frame for [config] at [size]; [generation] numbers it.
  @protected
  F buildFrame(Size size, int generation);

  /// Called once per newly built [frame], right after its first paint.
  @protected
  void didPaintNewFrame(F frame) {}

  /// Drops the cached frame (a frame input other than [config] changed) and repaints.
  @protected
  void invalidateFrame() {
    _frame = null;
    markNeedsPaint();
  }

  /// Replaces the scene painter (disposing the old one) and repaints.
  @protected
  set scenePainter(NvScenePainter value) {
    _painter.dispose();
    _painter = value;
    markNeedsPaint();
  }

  /// Calls [callback] with the current [generation] after this frame, unless the stage is
  /// detached or disposed by then.
  @protected
  void afterFrame(void Function(int generation) callback) {
    final g = _generation;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_disposed && attached) callback(g);
    });
  }

  @override
  void performLayout() {
    size = constraints.constrain(preferredSize);
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) return;
    var frame = _frame;
    var isNew = false;
    if (frame == null || _frameSize != size) {
      frame = _frame = buildFrame(size, ++_generation);
      _frameSize = size;
      isNew = true;
    }
    _painter.paint(context.canvas, frame.tree, offset, resources: frame.resources);
    if (isNew) didPaintNewFrame(frame);
  }

  @override
  void dispose() {
    _disposed = true;
    _painter.dispose();
    super.dispose();
  }
}

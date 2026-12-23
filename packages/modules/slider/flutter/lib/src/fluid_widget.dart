/// Interactive thumbless fluid capsule widget for `nv.slider` (`SliderStyle::Fluid`):
/// animates press expansion, applies Apple-style rubber-band edge stretch, emits signed
/// `SliderTable.eventStretch` (`0.0` on release/cancel), and paints via [paintFluidSliderCapsule].
library;

import 'package:flutter/gestures.dart' show DragStartBehavior;
import 'package:flutter/widgets.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

import 'table_painter.dart';

/// Live interactive fluid capsule slider mounted by [NvSliderFlutterOverlay] when `isFluid`.
final class NvFluidSliderWidget extends StatefulWidget {
  const NvFluidSliderWidget({
    super.key,
    required this.value,
    required this.min,
    required this.max,
    required this.step,
    required this.neutralValue,
    required this.tickCount,
    required this.snapToTicks,
    required this.vertical,
    required this.isRtl,
    required this.interactive,
    this.isDark = false,
    required this.activeColor,
    required this.trackColor,
    required this.onChanged,
    required this.onCommitted,
    required this.onStretch,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final double? neutralValue;
  final int tickCount;
  final bool snapToTicks;
  final bool vertical;
  final bool isRtl;
  final bool interactive;
  final bool isDark;
  final Color activeColor;
  final Color trackColor;
  final ValueChanged<double> onChanged;
  final ValueChanged<double> onCommitted;
  final ValueChanged<double> onStretch;

  @override
  State<NvFluidSliderWidget> createState() => _NvFluidSliderWidgetState();
}

final class _NvFluidSliderWidgetState extends State<NvFluidSliderWidget>
    with SingleTickerProviderStateMixin {
  late final AnimationController _expandController;
  late final Animation<double> _activeT;
  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  bool _dragging = false;
  double _dragValue = 0.0;
  double _stretchPx = 0.0;
  double _lastDispatchedStretch = 0.0;
  double? _lastUserValue;

  @override
  void initState() {
    super.initState();
    _dragValue = widget.value;
    _expandController = AnimationController(
      vsync: this,
      duration: const Duration(milliseconds: 180),
      reverseDuration: const Duration(milliseconds: 220),
    );
    _activeT = CurvedAnimation(parent: _expandController, curve: Curves.easeOutCubic);
  }

  @override
  void didUpdateWidget(covariant NvFluidSliderWidget oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!widget.interactive && (_dragging || _stretchPx != 0.0 || _lastDispatchedStretch != 0.0)) {
      _dragging = false;
      _lastUserValue = null;
      _dragValue = widget.value;
      _stretchPx = 0.0;
      _expandController.reverse();
      if (_lastDispatchedStretch != 0.0) {
        _lastDispatchedStretch = 0.0;
        final cb = widget.onStretch;
        WidgetsBinding.instance.addPostFrameCallback((_) => cb(0.0));
      }
    } else if (!_dragging) {
      _dragValue = widget.value;
    }
  }

  @override
  void dispose() {
    if (_lastDispatchedStretch != 0.0) {
      _lastDispatchedStretch = 0.0;
      final cb = widget.onStretch;
      WidgetsBinding.instance.addPostFrameCallback((_) => cb(0.0));
    }
    _expandController.dispose();
    super.dispose();
  }

  void _emitStretch(double newStretch) {
    final canonical = newStretch.abs() < 1e-4 ? 0.0 : newStretch;
    _stretchPx = canonical;
    if (canonical != _lastDispatchedStretch) {
      _lastDispatchedStretch = canonical;
      widget.onStretch(canonical);
    }
  }

  void _handlePosition(Offset localPosition, Size size, {required bool emitAlways}) {
    final span = widget.vertical ? size.height : size.width;
    if (span <= 0.0) return;
    final double pos;
    if (widget.vertical) {
      pos = span - localPosition.dy;
    } else if (widget.isRtl) {
      pos = span - localPosition.dx;
    } else {
      pos = localPosition.dx;
    }
    final double overscroll;
    if (pos < 0.0) {
      overscroll = pos;
    } else if (pos > span) {
      overscroll = pos - span;
    } else {
      overscroll = 0.0;
    }
    final stretch = rubberBandStretch(overscroll, nvSliderFluidStretchLimit);
    _emitStretch(stretch);

    final rawFrac = (pos / span).clamp(0.0, 1.0);
    final rawVal = widget.min + (widget.max - widget.min) * rawFrac;
    final q = quantizeSliderTicks(
      rawVal,
      widget.min,
      widget.max,
      widget.step,
      widget.tickCount,
      widget.snapToTicks,
    );
    final changed = _lastUserValue == null || _lastUserValue != q;
    setState(() {
      _dragValue = q;
      _lastUserValue = q;
    });
    if (emitAlways || changed) {
      widget.onChanged(q);
    }
  }

  void _startDrag(Offset localPosition, Size size) {
    if (!widget.interactive) return;
    _dragging = true;
    _lastUserValue = null;
    _expandController.forward();
    _handlePosition(localPosition, size, emitAlways: true);
  }

  void _finishDrag({required bool commit}) {
    if (!_dragging && _stretchPx == 0.0 && _lastDispatchedStretch == 0.0) return;
    final commitVal = _lastUserValue ?? widget.value;
    _dragging = false;
    _lastUserValue = null;
    _expandController.reverse();
    _emitStretch(0.0);
    setState(() {
      _dragValue = widget.value;
    });
    if (commit) {
      widget.onCommitted(commitVal);
    }
  }

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, constraints) {
        final size = constraints.biggest;
        final canInteract = widget.interactive;
        return Listener(
          onPointerCancel: canInteract ? (_) => _finishDrag(commit: false) : null,
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            dragStartBehavior: DragStartBehavior.down,
            onTapDown: canInteract ? (details) => _startDrag(details.localPosition, size) : null,
            onTapUp: canInteract ? (_) => _finishDrag(commit: true) : null,
            onTapCancel: canInteract ? () => _finishDrag(commit: false) : null,
            onHorizontalDragStart: (canInteract && !widget.vertical)
                ? (details) => _startDrag(details.localPosition, size)
                : null,
            onHorizontalDragUpdate: (canInteract && !widget.vertical)
                ? (details) {
                    if (!_dragging) return;
                    _handlePosition(details.localPosition, size, emitAlways: false);
                  }
                : null,
            onHorizontalDragEnd: (canInteract && !widget.vertical)
                ? (_) => _finishDrag(commit: true)
                : null,
            onHorizontalDragCancel: (canInteract && !widget.vertical)
                ? () => _finishDrag(commit: false)
                : null,
            onVerticalDragStart: (canInteract && widget.vertical)
                ? (details) => _startDrag(details.localPosition, size)
                : null,
            onVerticalDragUpdate: (canInteract && widget.vertical)
                ? (details) {
                    if (!_dragging) return;
                    _handlePosition(details.localPosition, size, emitAlways: false);
                  }
                : null,
            onVerticalDragEnd: (canInteract && widget.vertical)
                ? (_) => _finishDrag(commit: true)
                : null,
            onVerticalDragCancel: (canInteract && widget.vertical)
                ? () => _finishDrag(commit: false)
                : null,
            child: AnimatedBuilder(
              animation: _activeT,
              builder: (context, _) {
                final displayValue = _dragging ? _dragValue : widget.value;
                return CustomPaint(
                  size: Size.infinite,
                  painter: _FluidSliderPainter(
                    valueFraction: sliderFraction(displayValue, widget.min, widget.max),
                    neutralFraction: sliderNeutralFraction(widget.neutralValue, widget.min, widget.max),
                    tickCount: widget.tickCount,
                    vertical: widget.vertical,
                    isRtl: widget.isRtl,
                    activeT: _activeT.value,
                    stretchPx: _stretchPx,
                    isDark: widget.isDark,
                    activeColor: widget.activeColor,
                    trackColor: widget.trackColor,
                    fillPaint: _fill,
                  ),
                );
              },
            ),
          ),
        );
      },
    );
  }
}

final class _FluidSliderPainter extends CustomPainter {
  _FluidSliderPainter({
    required this.valueFraction,
    required this.neutralFraction,
    required this.tickCount,
    required this.vertical,
    required this.isRtl,
    required this.activeT,
    required this.stretchPx,
    required this.isDark,
    required this.activeColor,
    required this.trackColor,
    required this.fillPaint,
  });

  final double valueFraction;
  final double? neutralFraction;
  final int tickCount;
  final bool vertical;
  final bool isRtl;
  final double activeT;
  final double stretchPx;
  final bool isDark;
  final Color activeColor;
  final Color trackColor;
  final Paint fillPaint;

  @override
  void paint(Canvas canvas, Size size) {
    paintFluidSliderCapsule(
      canvas: canvas,
      rect: Offset.zero & size,
      valueFraction: valueFraction,
      neutralFraction: neutralFraction,
      tickCount: tickCount,
      vertical: vertical,
      isRtl: isRtl,
      activeT: activeT,
      stretchPx: stretchPx,
      isDark: isDark,
      activeColor: activeColor,
      trackColor: trackColor,
      fillPaint: fillPaint,
    );
  }

  @override
  bool shouldRepaint(covariant _FluidSliderPainter old) =>
      old.valueFraction != valueFraction ||
      old.neutralFraction != neutralFraction ||
      old.tickCount != tickCount ||
      old.vertical != vertical ||
      old.isRtl != isRtl ||
      old.activeT != activeT ||
      old.stretchPx != stretchPx ||
      old.isDark != isDark ||
      old.activeColor != activeColor ||
      old.trackColor != trackColor;
}

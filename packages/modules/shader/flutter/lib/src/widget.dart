/// Standalone Flutter [StatefulWidget] (`NvShader`) rendering built-in portable presets or
/// custom [ui.FragmentProgram] fragment shaders with on-demand VSync ticks (0 Hz at rest) and
/// zero `NvCanvasController` or Rust scene dependency.
library;

import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/scheduler.dart' show Ticker;
import 'package:flutter/widgets.dart';
import 'package:nativeview_host/nativeview_host.dart' show Key64;
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';

import 'cache.dart';
import 'fragment_binding.dart';
import 'table_painter.dart';

/// Standalone Flutter fragment shader widget.
///
/// Uses a [SingleTickerProviderStateMixin] [Ticker] that runs **only while** `animate && !paused`
/// (0 Hz at rest). When [fragmentProgram] is provided, paints directly via `ui.FragmentShader`;
/// otherwise rasterizes built-in presets via [renderShaderPresetRgba] into a bounded-LRU
/// [NvShaderImageCache].
class NvShader extends StatefulWidget {
  const NvShader({
    super.key,
    this.preset = NvShaderPreset.meshGradient,
    this.sourceBytes,
    this.uniformsBytes,
    this.timeS = 0.0,
    this.animate = false,
    this.paused = false,
    this.clipToBounds = true,
    this.cornerRadius = 0.0,
    this.fragmentProgram,
    this.fragmentBinding,
    this.width,
    this.height,
  });

  /// Built-in preset discriminant ([NvShaderPreset.meshGradient], [NvShaderPreset.auroraGlow],
  /// [NvShaderPreset.rippleWave], [NvShaderPreset.noiseGrain], [NvShaderPreset.chromaticGlass],
  /// or [NvShaderPreset.custom]).
  final int preset;

  /// Optional canonical `nv.res.shader_source` bytes.
  final Uint8List? sourceBytes;

  /// Optional canonical `nv.res.shader_uniforms` bytes.
  final Uint8List? uniformsBytes;

  /// Base shader timestamp in seconds (`iTime`).
  final double timeS;

  /// Enables continuous `iTime` animation via VSync [Ticker] (0 Hz when `false`).
  final bool animate;

  /// Freezes `iTime` animation while preserving the last rendered timestamp.
  final bool paused;

  /// Clips output to widget bounds and [cornerRadius].
  final bool clipToBounds;

  /// Corner radius in logical pixels when [clipToBounds] is enabled.
  final double cornerRadius;

  /// Optional compiled Flutter [ui.FragmentProgram] for custom shader execution.
  final ui.FragmentProgram? fragmentProgram;

  /// Optional [NvFragmentShaderBinding] mapping presets / custom sources to [ui.FragmentProgram]s.
  final NvFragmentShaderBinding? fragmentBinding;

  /// Optional explicit logical width.
  final double? width;

  /// Optional explicit logical height.
  final double? height;

  @override
  State<NvShader> createState() => NvShaderState();
}

final class _ShaderRepaintSignal extends ChangeNotifier {
  void bump() => notifyListeners();
}

/// State for [NvShader], managing decoded uniform/source caching, LRU image caching, and 0 Hz idle ticking.
class NvShaderState extends State<NvShader> with SingleTickerProviderStateMixin {
  final NvShaderImageCache _imageCache = NvShaderImageCache(maxEntries: 16);
  final _ShaderRepaintSignal _repaint = _ShaderRepaintSignal();

  late final Ticker _ticker;
  NvShaderSourceView? _source;
  NvShaderUniformsView? _uniforms;
  int _uniformsVersion = 1;
  ui.FragmentShader? _activeShader;
  ui.FragmentProgram? _activeProgram;

  double _accumulatedS = 0.0;
  Duration? _lastElapsed;

  @visibleForTesting
  bool get isTickerActive => _ticker.isActive;

  @visibleForTesting
  double get currentTimeS => sanitizeShaderF32(widget.timeS + _accumulatedS);

  bool _reducedMotion = false;
  bool get _isRunning => widget.animate && !widget.paused && !_reducedMotion;

  @override
  void initState() {
    super.initState();
    _ticker = createTicker(_onTick);
    _decodeResources(initial: true);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _reducedMotion = MediaQuery.maybeDisableAnimationsOf(context) ?? false;
    _syncTicker();
  }

  @override
  void didUpdateWidget(covariant NvShader oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.sourceBytes != widget.sourceBytes || oldWidget.uniformsBytes != widget.uniformsBytes) {
      _decodeResources(initial: false);
    }
    if (oldWidget.timeS != widget.timeS || oldWidget.animate != widget.animate) {
      _accumulatedS = 0.0;
      _lastElapsed = null;
    }
    if (oldWidget.fragmentProgram != widget.fragmentProgram) {
      _disposeActiveShader();
    }
    _syncTicker();
    _repaint.bump();
  }

  void _decodeResources({required bool initial}) {
    final sBytes = widget.sourceBytes;
    _source = (sBytes != null && sBytes.isNotEmpty) ? NvShaderSourceView.tryDecode(sBytes) : null;
    final uBytes = widget.uniformsBytes;
    _uniforms = (uBytes != null && uBytes.isNotEmpty) ? NvShaderUniformsView.tryDecode(uBytes) : null;
    if (!initial) {
      _uniformsVersion++;
    }
  }

  void _syncTicker() {
    if (_isRunning) {
      if (!_ticker.isActive) {
        _lastElapsed = null;
        _ticker.start();
      }
    } else if (_ticker.isActive) {
      _ticker.stop();
      _lastElapsed = null;
    }
  }

  void _onTick(Duration elapsed) {
    if (!_isRunning) {
      _syncTicker();
      return;
    }
    final prev = _lastElapsed;
    _lastElapsed = elapsed;
    if (prev != null && elapsed > prev) {
      _accumulatedS += (elapsed - prev).inMicroseconds * 1e-6;
    }
    _repaint.bump();
  }

  void _disposeActiveShader() {
    final s = _activeShader;
    _activeShader = null;
    _activeProgram = null;
    s?.dispose();
  }

  ui.FragmentShader _shaderFor(ui.FragmentProgram program) {
    if (_activeProgram == program && _activeShader != null) {
      return _activeShader!;
    }
    _disposeActiveShader();
    _activeProgram = program;
    _activeShader = program.fragmentShader();
    return _activeShader!;
  }

  @override
  void dispose() {
    _ticker.dispose();
    _disposeActiveShader();
    _imageCache.dispose();
    _repaint.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final dpr = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
    Widget painted = CustomPaint(
      painter: _NvShaderCustomPainter(
        repaint: _repaint,
        state: this,
        dpr: dpr,
      ),
      size: Size(widget.width ?? 0.0, widget.height ?? 0.0),
    );

    if (widget.clipToBounds) {
      final safeR = widget.cornerRadius.isFinite && widget.cornerRadius > 0.0 ? widget.cornerRadius : 0.0;
      painted = safeR > 0.0
          ? ClipRRect(borderRadius: BorderRadius.circular(safeR), child: painted)
          : ClipRect(child: painted);
    }

    if (widget.width != null || widget.height != null) {
      painted = SizedBox(width: widget.width, height: widget.height, child: painted);
    }
    return painted;
  }
}

final class _NvShaderCustomPainter extends CustomPainter {
  _NvShaderCustomPainter({
    required super.repaint,
    required this.state,
    required this.dpr,
  });

  final NvShaderState state;
  final double dpr;
  final Paint _paint = Paint()
    ..isAntiAlias = true
    ..filterQuality = FilterQuality.low;

  @override
  void paint(Canvas canvas, Size size) {
    if (!size.width.isFinite || !size.height.isFinite || size.width <= 0.0 || size.height <= 0.0) {
      return;
    }
    final w = state.widget;
    final rect = Offset.zero & size;
    final timeS = state.currentTimeS;

    final resolvedProgram = w.fragmentProgram;
    final (program, bindingEntry) = NvShaderTablePainter.resolveFragmentTarget<ui.FragmentProgram>(
      preset: w.preset,
      source: state._source,
      resolver: resolvedProgram != null ? (_, __) => resolvedProgram : null,
      binding: w.fragmentBinding,
      programOf: (entry) => entry.program,
    );

    if (program != null) {
      final shader = state._shaderFor(program);
      NvShaderTablePainter.bindResolvedFragmentUniforms(
        shader.setFloat,
        bindingEntry: bindingEntry,
        size: size,
        timeS: timeS,
        scale: dpr,
        uniforms: state._uniforms,
      );
      _paint
        ..color = const Color(0xFFFFFFFF)
        ..shader = shader;
      canvas.drawRect(rect, _paint);
      _paint.shader = null;
      return;
    }

    final s = (dpr.isFinite && dpr > 0.0) ? dpr.clamp(1.0, 4.0) : 1.0;
    final cap = NvShaderPolicy.maxShaderRasterDim.toDouble();
    var pw = (size.width * s).ceilToDouble();
    var ph = (size.height * s).ceilToDouble();
    if (pw > cap || ph > cap) {
      final ratio = cap / (pw > ph ? pw : ph);
      pw = (pw * ratio).floorToDouble();
      ph = (ph * ratio).floorToDouble();
    }
    final rw = pw.clamp(1.0, cap).toInt();
    final rh = ph.clamp(1.0, cap).toInt();
    final qTime = (sanitizeShaderF32(timeS) * 60.0).clamp(-1e15, 1e15).round();
    final renderTimeS = sanitizeShaderF32(qTime / 60.0);
    final sourceHash = state._source?.contentHash ?? const Key64(0, 0);
    final qScale = (s * 1000.0).clamp(1.0, 1e9).round();
    final key = (w.preset, state._uniformsVersion, qTime, rw, rh, sourceHash, qScale);
    final img = state._imageCache.resolveOrRequest(
      key,
      timeS: renderTimeS,
      uniforms: state._uniforms,
      onReady: state._repaint.bump,
    );
    if (img != null) {
      _paint
        ..shader = null
        ..color = const Color(0xFFFFFFFF);
      canvas.drawImageRect(
        img,
        Rect.fromLTWH(0.0, 0.0, img.width.toDouble(), img.height.toDouble()),
        rect,
        _paint,
      );
    } else {
      final px = evalShaderPresetRgba(w.preset, 0.5, 0.5, renderTimeS, state._uniforms);
      _paint
        ..shader = null
        ..color = Color.fromARGB(px.$4, px.$1, px.$2, px.$3);
      canvas.drawRect(rect, _paint);
    }
  }

  @override
  bool shouldRepaint(_NvShaderCustomPainter oldDelegate) => oldDelegate.dpr != dpr;
}

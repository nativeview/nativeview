/// Ergonomic `ui.FragmentProgram` / `ui.FragmentShader` registry and zero-alloc float-slot uniform
/// binder for `NvShaderTablePainter` (Impeller-compiled custom shaders from Naga/WESL output).
library;

import 'dart:collection' show LinkedHashMap;
import 'dart:ui' as ui;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';

/// Callback writing one IEEE-754 float uniform slot at [index] (matches `ui.FragmentShader.setFloat`).
typedef NvFloatUniformSetter = void Function(int index, double value);

/// Optional name extractor mapping a decoded [NvShaderSourceView] to a logical shader name.
typedef NvShaderNameResolver = String? Function(NvShaderSourceView source);

/// Scalar/vector kind for one ordered float-slot entry in a Flutter `FragmentShader`.
enum NvFlutterUniformSlotKind {
  float(1),
  vec2(2),
  vec3(3),
  vec4(4),
  color(4),
  intAsFloat(1);

  const NvFlutterUniformSlotKind(this.floatCount);

  /// Number of consecutive `setFloat` indices consumed by this slot.
  final int floatCount;
}

/// Declarative descriptor for one custom uniform bound to sequential `FragmentShader.setFloat` slots.
final class NvFlutterUniformSlot {
  const NvFlutterUniformSlot._(
    this.name,
    this.kind, [
    this._d0 = 0.0,
    this._d1 = 0.0,
    this._d2 = 0.0,
    this._d3 = 0.0,
    this._defaultInt = 0,
  ]);

  const NvFlutterUniformSlot.float(String name, {double defaultValue = 0.0})
      : this._(name, NvFlutterUniformSlotKind.float, defaultValue);

  const NvFlutterUniformSlot.vec2(String name, {double defaultX = 0.0, double defaultY = 0.0})
      : this._(name, NvFlutterUniformSlotKind.vec2, defaultX, defaultY);

  const NvFlutterUniformSlot.vec3(String name, {double defaultX = 0.0, double defaultY = 0.0, double defaultZ = 0.0})
      : this._(name, NvFlutterUniformSlotKind.vec3, defaultX, defaultY, defaultZ);

  const NvFlutterUniformSlot.vec4(
    String name, {
    double defaultX = 0.0,
    double defaultY = 0.0,
    double defaultZ = 0.0,
    double defaultW = 0.0,
  }) : this._(name, NvFlutterUniformSlotKind.vec4, defaultX, defaultY, defaultZ, defaultW);

  const NvFlutterUniformSlot.color(
    String name, {
    double r = 0.0,
    double g = 0.0,
    double b = 0.0,
    double a = 1.0,
  }) : this._(name, NvFlutterUniformSlotKind.color, r, g, b, a);

  const NvFlutterUniformSlot.intAsFloat(String name, {int defaultValue = 0})
      : this._(name, NvFlutterUniformSlotKind.intAsFloat, 0.0, 0.0, 0.0, 0.0, defaultValue);

  /// Verbatim uniform name matching `NvShaderUniformsView` (e.g. `'uColorA'`, `'uIntensity'`).
  final String name;
  final NvFlutterUniformSlotKind kind;
  final double _d0, _d1, _d2, _d3;
  final int _defaultInt;

  int get floatCount => kind.floatCount;
}

/// Compiled Flutter [ui.FragmentProgram] paired with its ordered uniform float-slot layout.
///
/// Precomputes `xxh64` uniform hashes once at construction so per-frame uniform packing performs
/// zero heap allocations.
final class NvFlutterShaderProgram {
  NvFlutterShaderProgram({
    this.program,
    this.includeResolution = true,
    this.includeTime = true,
    this.includeScale = true,
    List<NvFlutterUniformSlot> uniformSlots = const <NvFlutterUniformSlot>[],
  })  : uniformSlots = List<NvFlutterUniformSlot>.unmodifiable(uniformSlots),
        _slotHashes = List<Key64>.unmodifiable(
          <Key64>[for (final s in uniformSlots) constId(s.name)],
        );

  /// Convenience constructor binding a live compiled [ui.FragmentProgram].
  NvFlutterShaderProgram.fromProgram(
    ui.FragmentProgram program, {
    bool includeResolution = true,
    bool includeTime = true,
    bool includeScale = true,
    List<NvFlutterUniformSlot> uniformSlots = const <NvFlutterUniformSlot>[],
  }) : this(
          program: program,
          includeResolution: includeResolution,
          includeTime: includeTime,
          includeScale: includeScale,
          uniformSlots: uniformSlots,
        );

  final ui.FragmentProgram? program;
  final bool includeResolution;
  final bool includeTime;
  final bool includeScale;
  final List<NvFlutterUniformSlot> uniformSlots;
  final List<Key64> _slotHashes;

  /// Total number of float slots written per frame.
  int get totalFloatCount {
    var count = 0;
    if (includeResolution) count += 2;
    if (includeTime) count += 1;
    if (includeScale) count += 1;
    for (var i = 0; i < uniformSlots.length; i++) {
      count += uniformSlots[i].floatCount;
    }
    return count;
  }

  /// Packs built-in (`iResolution`, `iTime`, `iScale`) and ordered custom [uniforms] (with
  /// per-node [overrides] taking precedence on kind match) into sequential float slots.
  int packUniformFloats(
    NvFloatUniformSetter setFloat, {
    required ui.Size size,
    required double timeS,
    double scale = 1.0,
    NvShaderUniformsView? uniforms,
    NvShaderParamOverrides? overrides,
  }) {
    var idx = 0;
    if (includeResolution) {
      setFloat(idx++, sanitizeShaderF32(size.width));
      setFloat(idx++, sanitizeShaderF32(size.height));
    }
    if (includeTime) setFloat(idx++, sanitizeShaderF32(timeS));
    if (includeScale) setFloat(idx++, (scale.isFinite && scale > 0.0) ? sanitizeShaderF32(scale) : 1.0);
    final hasOv = overrides != null && !overrides.isEmpty;

    for (var i = 0; i < uniformSlots.length; i++) {
      final slot = uniformSlots[i], hash = _slotHashes[i];
      switch (slot.kind) {
        case NvFlutterUniformSlotKind.float:
          final ov = hasOv ? overrides.tryFloat(hash) : null;
          final v = ov ??
              switch (uniforms?.getByHashAndName(hash, slot.name)) {
                final NvShaderFloat f => f.value,
                _ => slot._d0,
              };
          setFloat(idx++, sanitizeShaderF32(v));
        case NvFlutterUniformSlotKind.vec2:
          final ov = hasOv ? overrides.tryVec2(hash) : null;
          if (ov != null) {
            setFloat(idx++, ov.$1);
            setFloat(idx++, ov.$2);
          } else if (uniforms?.getByHashAndName(hash, slot.name) case final NvShaderVec2 v) {
            setFloat(idx++, sanitizeShaderF32(v.x));
            setFloat(idx++, sanitizeShaderF32(v.y));
          } else {
            setFloat(idx++, sanitizeShaderF32(slot._d0));
            setFloat(idx++, sanitizeShaderF32(slot._d1));
          }
        case NvFlutterUniformSlotKind.vec3:
          final ov = hasOv ? overrides.tryVec3(hash) : null;
          if (ov != null) {
            setFloat(idx++, ov.$1);
            setFloat(idx++, ov.$2);
            setFloat(idx++, ov.$3);
          } else if (uniforms?.getByHashAndName(hash, slot.name) case final NvShaderVec3 v) {
            setFloat(idx++, sanitizeShaderF32(v.x));
            setFloat(idx++, sanitizeShaderF32(v.y));
            setFloat(idx++, sanitizeShaderF32(v.z));
          } else {
            setFloat(idx++, sanitizeShaderF32(slot._d0));
            setFloat(idx++, sanitizeShaderF32(slot._d1));
            setFloat(idx++, sanitizeShaderF32(slot._d2));
          }
        case NvFlutterUniformSlotKind.vec4:
        case NvFlutterUniformSlotKind.color:
          final rgba = (hasOv ? overrides.tryVec4(hash) : null) ??
              uniforms?.getByHashAndName(hash, slot.name)?.asRgbaF32;
          if (rgba != null) {
            setFloat(idx++, sanitizeShaderF32(rgba.$1));
            setFloat(idx++, sanitizeShaderF32(rgba.$2));
            setFloat(idx++, sanitizeShaderF32(rgba.$3));
            setFloat(idx++, sanitizeShaderF32(rgba.$4));
          } else {
            setFloat(idx++, sanitizeShaderF32(slot._d0));
            setFloat(idx++, sanitizeShaderF32(slot._d1));
            setFloat(idx++, sanitizeShaderF32(slot._d2));
            setFloat(idx++, sanitizeShaderF32(slot._d3));
          }
        case NvFlutterUniformSlotKind.intAsFloat:
          final ov = hasOv ? overrides.tryInt(hash) : null;
          final v = ov ??
              switch (uniforms?.getByHashAndName(hash, slot.name)) {
                final NvShaderInt iv => iv.value,
                _ => slot._defaultInt,
              };
          setFloat(idx++, sanitizeShaderF32(v.toDouble()));
      }
    }
    return idx;
  }

  /// Applies packed built-in and custom uniforms directly to a live [ui.FragmentShader].
  int applyToShader(
    ui.FragmentShader shader, {
    required ui.Size size,
    required double timeS,
    double scale = 1.0,
    NvShaderUniformsView? uniforms,
    NvShaderParamOverrides? overrides,
  }) =>
      packUniformFloats(
        shader.setFloat,
        size: size,
        timeS: timeS,
        scale: scale,
        uniforms: uniforms,
        overrides: overrides,
      );
}

/// Bounded-LRU registry binding Impeller-compiled [NvFlutterShaderProgram]s to
/// [NvShaderTablePainter] by `ShaderSource.contentHash` or logical shader name.
final class NvFragmentShaderBinding {
  NvFragmentShaderBinding({
    this.maxEntries = 64,
    this.shaderNameResolver,
  }) : assert(maxEntries > 0, 'maxEntries must be positive');

  final int maxEntries;
  final NvShaderNameResolver? shaderNameResolver;

  final LinkedHashMap<Key64, NvFlutterShaderProgram> _byHash =
      LinkedHashMap<Key64, NvFlutterShaderProgram>();
  final LinkedHashMap<String, NvFlutterShaderProgram> _byName =
      LinkedHashMap<String, NvFlutterShaderProgram>();
  NvFlutterShaderProgram? _defaultCustom;

  int get hashEntryCount => _byHash.length;
  int get nameEntryCount => _byName.length;

  /// Registers [entry] keyed by `ShaderSource.contentHash`.
  void registerByHash(Key64 contentHash, NvFlutterShaderProgram entry) {
    _byHash.remove(contentHash);
    while (_byHash.length >= maxEntries) {
      _byHash.remove(_byHash.keys.first);
    }
    _byHash[contentHash] = entry;
  }

  /// Convenience overload registering [entry] directly from a validated [NvShaderSourceView].
  void registerForSource(NvShaderSourceView source, NvFlutterShaderProgram entry) {
    registerByHash(source.contentHash, entry);
  }

  /// Registers [entry] keyed by a logical [name] resolved via [shaderNameResolver].
  void registerByName(String name, NvFlutterShaderProgram entry) {
    _byName.remove(name);
    while (_byName.length >= maxEntries) {
      _byName.remove(_byName.keys.first);
    }
    _byName[name] = entry;
  }

  /// Sets an optional fallback [NvFlutterShaderProgram] used when [NvShaderPreset.custom] matches
  /// neither hash nor name.
  void registerDefaultCustom(NvFlutterShaderProgram? entry) {
    _defaultCustom = entry;
  }

  bool unregisterByHash(Key64 contentHash) => _byHash.remove(contentHash) != null;
  bool unregisterByName(String name) => _byName.remove(name) != null;

  void clear() {
    _byHash.clear();
    _byName.clear();
    _defaultCustom = null;
  }

  /// Resolves the matching [NvFlutterShaderProgram] for `(preset, source)` and promotes LRU hits.
  /// Built-in presets always return `null` so preset nodes never accidentally bind custom shaders.
  NvFlutterShaderProgram? resolveEntry(int preset, NvShaderSourceView? source) {
    if (preset != NvShaderPreset.custom) {
      return null;
    }
    if (source != null) {
      final hash = source.contentHash;
      final byHash = _byHash.remove(hash);
      if (byHash != null) {
        _byHash[hash] = byHash;
        return byHash;
      }
      final name = shaderNameResolver?.call(source);
      if (name != null) {
        final byName = _byName.remove(name);
        if (byName != null) {
          _byName[name] = byName;
          return byName;
        }
      }
    }
    return _defaultCustom;
  }

  /// Resolves the underlying [ui.FragmentProgram] for `(preset, source)` (or `null` on miss).
  ui.FragmentProgram? resolveProgram(int preset, NvShaderSourceView? source) =>
      resolveEntry(preset, source)?.program;

  /// Binds built-in and ordered custom uniforms for the resolved [NvFlutterShaderProgram].
  /// Returns the number of float slots written, or `0` if no binding entry matched.
  int bindShader(
    ui.FragmentShader shader,
    ui.Size size,
    double timeS,
    int preset,
    NvShaderUniformsView? uniforms,
    NvShaderSourceView? source, {
    double scale = 1.0,
    NvShaderParamOverrides? overrides,
  }) {
    final entry = resolveEntry(preset, source);
    if (entry == null) return 0;
    return entry.applyToShader(shader, size: size, timeS: timeS, scale: scale, uniforms: uniforms, overrides: overrides);
  }
}

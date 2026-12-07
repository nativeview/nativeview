import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_shader_dart/nativeview_shader_dart.dart';
import 'package:test/test.dart';

Uint8List _rehashUniforms(Uint8List bytes) {
  final copy = Uint8List.fromList(bytes);
  final hash = (Xxh64Hasher(ShaderTable.uniformsResourceKind)..update(copy, 8, copy.length)).digest();
  hash.writeLE(copy, 0);
  return copy;
}

void _writeU32(Uint8List bytes, int offset, int v) {
  bytes[offset] = v & 0xFF;
  bytes[offset + 1] = (v >>> 8) & 0xFF;
  bytes[offset + 2] = (v >>> 16) & 0xFF;
  bytes[offset + 3] = (v >>> 24) & 0xFF;
}

Uint8List _rehashSource(Uint8List bytes) {
  final copy = Uint8List.fromList(bytes);
  final hash = (Xxh64Hasher(ShaderTable.sourceResourceKind)..update(copy, 8, copy.length)).digest();
  hash.writeLE(copy, 0);
  return copy;
}

void main() {
  group('ShaderTable & NvShaderFlags', () {
    test('generated table metadata matches nv.shader spec', () {
      expect(ShaderTable.key, constId('nv.shader'));
      expect(ShaderTable.words, 5);
      expect(ShaderTable.dense, isFalse);
      expect(ShaderTable.sourceResourceKind, constId('nv.res.shader_source'));
      expect(ShaderTable.uniformsResourceKind, constId('nv.res.shader_uniforms'));
      expect(NvShaderPreset.custom, 0);
      expect(NvShaderPreset.meshGradient, 1);
      expect(NvShaderPreset.auroraGlow, 2);
      expect(NvShaderPreset.rippleWave, 3);
      expect(NvShaderPreset.noiseGrain, 4);
      expect(NvShaderPreset.chromaticGlass, 5);
    });

    test('flag helpers evaluate animate, clipToBounds, paused, and isRunning', () {
      expect(NvShaderFlags.isClipToBounds(NvShaderFlags.defaultFlags), isTrue);
      expect(NvShaderFlags.isAnimate(NvShaderFlags.defaultFlags), isFalse);
      expect(NvShaderFlags.isPaused(NvShaderFlags.defaultFlags), isFalse);
      expect(NvShaderFlags.isRunning(NvShaderFlags.defaultFlags), isFalse);

      const running = NvShaderFlags.animate | NvShaderFlags.clipToBounds;
      expect(NvShaderFlags.isRunning(running), isTrue);
      expect(NvShaderFlags.isRunning(running | NvShaderFlags.paused), isFalse);
    });
  });

  group('NvShaderUniformsView & encodeShaderUniforms', () {
    test('canonical sort, float sanitization, order independence, and roundtrip', () {
      final a = encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uZeta': const NvShaderFloat(double.nan),
        'uCenter': const NvShaderVec2(0.25, double.infinity),
        'uDir': const NvShaderVec3(1.0, -0.0, 0.5),
        'uRect': const NvShaderVec4(0.0, 1.0, 2.0, double.negativeInfinity),
        'uTint': NvShaderColor.rgba(12, 34, 56, 200),
        'uMode': const NvShaderInt(-7),
        'uAlpha': const NvShaderFloat(0.75),
      });
      final b = encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uAlpha': const NvShaderFloat(0.75),
        'uMode': const NvShaderInt(-7),
        'uTint': NvShaderColor.rgba(12, 34, 56, 200),
        'uRect': const NvShaderVec4(0.0, 1.0, 2.0, 0.0),
        'uDir': const NvShaderVec3(1.0, 0.0, 0.5),
        'uCenter': const NvShaderVec2(0.25, 0.0),
        'uZeta': const NvShaderFloat(0.0),
      });
      expect(a, isNotNull);
      expect(b, isNotNull);
      expect(a, equals(b));

      final view = NvShaderUniformsView.tryDecode(a!);
      expect(view, isNotNull);
      expect(view!.length, 7);
      expect(view.isEmpty, isFalse);
      expect(view.get('uZeta'), const NvShaderFloat(0.0));
      expect(view.get('uCenter'), const NvShaderVec2(0.25, 0.0));
      expect(view.get('uDir'), const NvShaderVec3(1.0, 0.0, 0.5));
      expect(view.get('uRect'), const NvShaderVec4(0.0, 1.0, 2.0, 0.0));
      expect(view.get('uTint'), NvShaderColor.rgba(12, 34, 56, 200));
      expect(view.get('uMode'), const NvShaderInt(-7));
      expect(view.get('uAlpha'), const NvShaderFloat(0.75));
      expect(view.getByHash(constId('uAlpha')), const NvShaderFloat(0.75));
      expect(view.getByHashAndName(constId('uAlpha'), 'uAlpha'), const NvShaderFloat(0.75));
      expect(view.getByHashAndName(constId('uAlpha'), 'uWrongName'), isNull);
      expect(view.get('uMissing'), isNull);

      final entries = view.entries.toList();
      expect(entries.length, 7);
      for (var i = 1; i < entries.length; i++) {
        expect(entries[i - 1].nameHash.compareTo(entries[i].nameHash), lessThanOrEqualTo(0));
      }
    });

    test('empty uniform buffer encodes and decodes cleanly', () {
      final empty = encodeShaderUniforms(const <String, NvShaderUniformValue>{});
      expect(empty, isNotNull);
      expect(empty!.length, 12);
      final view = NvShaderUniformsView.tryDecode(empty);
      expect(view, isNotNull);
      expect(view!.isEmpty, isTrue);
      expect(view.entries, isEmpty);
    });

    test('rejects invalid names, overflow, truncation, spoofed hashes, -0.0, NaN, Inf, bad padding, and unsorted wire entries', () {
      expect(encodeShaderUniforms(<String, NvShaderUniformValue>{'': const NvShaderFloat(1.0)}), isNull);
      expect(encodeShaderUniforms(<String, NvShaderUniformValue>{'1bad': const NvShaderFloat(1.0)}), isNull);
      expect(encodeShaderUniforms(<String, NvShaderUniformValue>{'bad-name': const NvShaderFloat(1.0)}), isNull);
      expect(
        encodeShaderUniforms(<String, NvShaderUniformValue>{'a' * 65: const NvShaderFloat(1.0)}),
        isNull,
      );

      final full = <String, NvShaderUniformValue>{
        for (var i = 0; i < nvMaxShaderUniforms; i++) 'uVar$i': NvShaderInt(i),
      };
      final fullBytes = encodeShaderUniforms(full);
      expect(fullBytes, isNotNull);
      expect(NvShaderUniformsView.validate(fullBytes!), isTrue);

      full['uOverflow'] = const NvShaderFloat(1.0);
      expect(encodeShaderUniforms(full), isNull);

      // Spoofed hash rejected
      final spoofed = Uint8List.fromList(fullBytes)..[0] ^= 1;
      expect(NvShaderUniformsView.validate(spoofed), isFalse);

      // Every truncation rejected
      for (var cut = 0; cut < fullBytes.length; cut++) {
        expect(NvShaderUniformsView.validate(fullBytes.sublist(0, cut)), isFalse, reason: 'cut=$cut');
      }

      // Trailing word rejected
      final trailing = Uint8List(fullBytes.length + 4)..setAll(0, fullBytes);
      expect(NvShaderUniformsView.validate(_rehashUniforms(trailing)), isFalse);

      // Non-finite float and -0.0 rejected even with valid content hash
      final single = encodeShaderUniforms(<String, NvShaderUniformValue>{'uSpeed': const NvShaderFloat(1.0)})!;
      for (final badBits in <int>[0x7FC00000, 0x7F800000, 0xFF800000, 0x80000000]) {
        final bad = Uint8List.fromList(single);
        _writeU32(bad, 6 * 4, badBits);
        expect(NvShaderUniformsView.validate(_rehashUniforms(bad)), isFalse, reason: 'badBits=0x${badBits.toRadixString(16)}');
      }

      // Non-zero trailing string padding rejected even with valid hash
      final nonZeroPad = Uint8List.fromList(single);
      nonZeroPad[nonZeroPad.length - 1] = 0x01; // "uSpeed" is 6 bytes -> 2 pad bytes
      expect(NvShaderUniformsView.validate(_rehashUniforms(nonZeroPad)), isFalse);

      // Unsorted entries on wire rejected even with valid hash
      final two = encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uA': const NvShaderFloat(1.0),
        'uB': const NvShaderFloat(2.0),
      })!;
      // Each entry is 3 (hdr) + 1 (val) + 1 (len) + 1 (name word) = 6 words = 24 bytes
      final swapped = Uint8List.fromList(two);
      swapped.setRange(12, 36, two.sublist(36, 60));
      swapped.setRange(36, 60, two.sublist(12, 36));
      expect(NvShaderUniformsView.validate(_rehashUniforms(swapped)), isFalse);
    });
  });

  group('NvShaderSourceView & validateShaderText', () {
    test('comment-aware validation and entry-point boundaries match Rust', () {
      const withComments = '''
        // range [0, 1) and smiley :) { not an open brace
        /* block comment with ( and { and :) */
        half4 main(float2 p) { return half4(1.0); }
      ''';
      expect(validateShaderText(NvShaderLanguage.sksl, withComments), isNull);

      const wgslNested = '''
        /* outer /* inner ( { */ still in comment :) */
        @fragment
        fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }
      ''';
      expect(validateShaderText(NvShaderLanguage.wgsl, wgslNested), isNull);

      expect(
        validateShaderText(NvShaderLanguage.wgsl, '/* outer /* inner */ @fragment fn fs_main() {}'),
        NvShaderValidationError.unbalancedDelimiters,
      );
      expect(
        validateShaderText(NvShaderLanguage.sksl, '/* unterminated half4 main() {}'),
        NvShaderValidationError.unbalancedDelimiters,
      );
      expect(
        validateShaderText(NvShaderLanguage.sksl, '// half4 main(float2 p) {}\nhalf4 domain(float2 p) { return half4(1.0); }'),
        NvShaderValidationError.missingEntryPoint,
      );
      expect(
        validateShaderText(NvShaderLanguage.glslEs300, '/* void main() {} */ void main_helper() {}'),
        NvShaderValidationError.missingEntryPoint,
      );
      expect(
        validateShaderText(NvShaderLanguage.wgsl, '// @fragment\nfn helper() -> f32 { return 1.0; }'),
        NvShaderValidationError.missingEntryPoint,
      );
      expect(
        validateShaderText(NvShaderLanguage.msl, '// [[stitchable]]\nhalf4 fragment_helper(float2 p) { return half4(1.0h); }'),
        NvShaderValidationError.missingEntryPoint,
      );
      expect(
        validateShaderText(NvShaderLanguage.msl, 'fragment half4 my_frag(float2 p) { return half4(1.0h); }'),
        isNull,
      );
      expect(
        validateShaderText(NvShaderLanguage.sksl, '// \x00\nhalf4 main(float2 p) {}'),
        NvShaderValidationError.disallowedControlChar,
      );
    });

    test('multi-target roundtrip and malformed wire rejection', () {
      final encoded = encodeShaderSource(
        sksl: 'half4 main(float2 p) { return half4(1.0); }',
        glslEs300: '#version 300 es\nvoid main() {}',
        wgsl: '@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }',
        msl: '[[stitchable]] half4 f(float2 p) { return half4(1.0h); }',
      );
      expect(encoded, isNotNull);
      final view = NvShaderSourceView.tryDecode(encoded!);
      expect(view, isNotNull);
      expect(view!.sksl, contains('main'));
      expect(view.glslEs300, contains('#version 300 es'));
      expect(view.wgsl, contains('@fragment'));
      expect(view.msl, contains('[[stitchable]]'));
      expect(view.forLanguage(NvShaderLanguage.sksl), view.sksl);

      expect(encodeShaderSource(), isNull);
      expect(encodeShaderSource(sksl: '   '), isNull);
      expect(encodeShaderSource(sksl: 'half4 main(float2 p) { return half4(1.0);'), isNull);
      expect(encodeShaderSource(sksl: 'half4 helper() { return half4(1.0); }'), isNull);

      // Spoofed hash rejected
      final spoofed = Uint8List.fromList(encoded)..[0] ^= 0xFF;
      expect(NvShaderSourceView.validate(spoofed), isFalse);

      // Truncated rejected
      expect(NvShaderSourceView.validate(encoded.sublist(0, 24)), isFalse);

      // Mask clearing a non-empty slot rejected even with rehashed header
      final badMask = Uint8List.fromList(encoded);
      _writeU32(badMask, 8, 0x07); // clears MSL bit while slot 3 still has non-zero length
      expect(NvShaderSourceView.validate(_rehashSource(badMask)), isFalse);
    });
  });

  group('CPU preset evaluator parity', () {
    test('all 5 built-in presets and custom fallback produce deterministic opaque pixels', () {
      const presets = <int>[
        NvShaderPreset.meshGradient,
        NvShaderPreset.auroraGlow,
        NvShaderPreset.rippleWave,
        NvShaderPreset.noiseGrain,
        NvShaderPreset.chromaticGlass,
      ];

      for (final preset in presets) {
        final pxA = evalShaderPresetRgba(preset, 0.15, 0.25, 0.4);
        final pxB = evalShaderPresetRgba(preset, 0.5, 0.5, 0.4);
        expect(pxA.$4, 255);
        expect(pxB.$4, 255);
        expect(pxA, isNot(equals(pxB)), reason: 'preset $preset should vary spatially');

        final buf = renderShaderPresetRgba(preset, 16, 12, 0.4);
        expect(buf, isNotNull);
        expect(buf!.length, 16 * 12 * 4);
        final center = evalShaderPresetRgba(preset, 8.5 / 16.0, 6.5 / 12.0, 0.4);
        final off = (6 * 16 + 8) * 4;
        expect((buf[off], buf[off + 1], buf[off + 2], buf[off + 3]), center);
      }
      // RippleWave is radially symmetric around default center (0.5, 0.5)
      expect(
        evalShaderPresetRgba(NvShaderPreset.rippleWave, 0.15, 0.25, 0.4),
        evalShaderPresetRgba(NvShaderPreset.rippleWave, 0.85, 0.75, 0.4),
      );

      expect(evalShaderPresetRgba(NvShaderPreset.custom, 0.5, 0.5, 1.0), (15, 23, 42, 255));
      expect(renderShaderPresetRgba(NvShaderPreset.meshGradient, 0, 10, 0.0), isNull);
      expect(renderShaderPresetRgba(NvShaderPreset.meshGradient, 10, 0, 0.0), isNull);
      expect(
        renderShaderPresetRgba(NvShaderPreset.meshGradient, 4, 4, 0.0, out: Uint8List(10)),
        isNull,
      );
    });

    test('uniform overrides and non-finite inputs match Rust cpu.rs semantics', () {
      final uniformBytes = encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uColorA': NvShaderColor.rgba(255, 0, 0),
        'uColorB': NvShaderColor.rgba(255, 0, 0),
        'uColorC': NvShaderColor.rgba(255, 0, 0),
        'uColorD': NvShaderColor.rgba(255, 0, 0),
        'uSpeed': const NvShaderFloat(0.0),
      })!;
      final uview = NvShaderUniformsView.tryDecode(uniformBytes)!;
      expect(evalShaderPresetRgba(NvShaderPreset.meshGradient, 0.5, 0.5, 1.25, uview), (255, 0, 0, 255));

      // Vec4 override also accepted for color uniforms
      final vec4Bytes = encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uColorA': const NvShaderVec4(0.0, 1.0, 0.0, 1.0),
        'uColorB': const NvShaderVec4(0.0, 1.0, 0.0, 1.0),
        'uColorC': const NvShaderVec4(0.0, 1.0, 0.0, 1.0),
        'uColorD': const NvShaderVec4(0.0, 1.0, 0.0, 1.0),
      })!;
      final vec4View = NvShaderUniformsView.tryDecode(vec4Bytes)!;
      expect(evalShaderPresetRgba(NvShaderPreset.meshGradient, 0.3, 0.7, 0.0, vec4View), (0, 255, 0, 255));

      // Non-finite coordinates and time sanitize to 0.0
      expect(
        evalShaderPresetRgba(NvShaderPreset.auroraGlow, double.nan, double.infinity, double.negativeInfinity),
        evalShaderPresetRgba(NvShaderPreset.auroraGlow, 0.0, 0.0, 0.0),
      );
    });
  });
}

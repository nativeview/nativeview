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
        validateShaderText(NvShaderLanguage.hlsl, 'float4 main(float4 p : SV_Position) : SV_Target { return 1; }'),
        isNull,
      );
      expect(
        validateShaderText(NvShaderLanguage.hlsl, '// main() {\n/* fs_main ( */\nfloat4 fs_main() : SV_Target { return 1; }'),
        isNull,
      );
      expect(
        validateShaderText(NvShaderLanguage.hlsl, '// main()\n/* fs_main */\nfloat4 fs_main_helper() { return 1; }'),
        NvShaderValidationError.missingEntryPoint,
      );
      expect(
        validateShaderText(NvShaderLanguage.hlsl, 'float4 main() { return 1;'),
        NvShaderValidationError.unbalancedDelimiters,
      );
      expect(
        validateShaderText(NvShaderLanguage.spirv, 'void main() {}'),
        NvShaderValidationError.binaryTargetNotText,
      );
      expect(
        validateShaderText(NvShaderLanguage.sksl, '// \x00\nhalf4 main(float2 p) {}'),
        NvShaderValidationError.disallowedControlChar,
      );
    });

    test('multi-target 6-target roundtrip, SPIR-V validation, and malformed wire rejection', () {
      const spirv = <int>[
        nvShaderSpirvMagic,
        0x00010300,
        0x00080001,
        0x00000007,
        0x00000000,
        0x00020011,
        0x00000001,
      ];
      expect(validateSpirvWords(spirv), isNull);
      expect(validateSpirvWords(const <int>[]), NvShaderValidationError.empty);
      expect(validateSpirvWords(const <int>[nvShaderSpirvMagic, 0, 0, 1]), NvShaderValidationError.invalidSpirv);
      expect(validateSpirvWords(const <int>[0xDEADBEEF, 0, 0, 1, 0]), NvShaderValidationError.invalidSpirv);
      expect(validateSpirvWords(const <int>[nvShaderSpirvMagic, 0, 0, 0, 0]), NvShaderValidationError.invalidSpirv);
      expect(validateSpirvWords(const <int>[nvShaderSpirvMagic, 0, 0, 1, 1]), NvShaderValidationError.invalidSpirv);
      expect(validateSpirvBytes(Uint8List(19)), NvShaderValidationError.invalidSpirv);
      final hugeSpv = Uint32List(nvMaxShaderSpirvWords + 1)
        ..[0] = nvShaderSpirvMagic
        ..[3] = 1;
      expect(validateSpirvWords(hugeSpv), NvShaderValidationError.tooLarge);

      final encoded = encodeShaderSource(
        sksl: 'half4 main(float2 p) { return half4(1.0); }',
        glslEs300: '#version 300 es\nvoid main() {}',
        wgsl: '@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }',
        msl: '[[stitchable]] half4 f(float2 p) { return half4(1.0h); }',
        hlsl: 'float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }',
        spirv: spirv,
      );
      expect(encoded, isNotNull);
      final view = NvShaderSourceView.tryDecode(encoded!);
      expect(view, isNotNull);
      expect(view!.contentHash, const Key64(0xEC3A0C3A, 0xCA1076BE));
      expect(view.sksl, contains('main'));
      expect(view.glslEs300, contains('#version 300 es'));
      expect(view.wgsl, contains('@fragment'));
      expect(view.msl, contains('[[stitchable]]'));
      expect(view.hlsl, contains('fs_main'));
      expect(view.spirvWords, equals(spirv));
      expect(view.spirvWordCount, spirv.length);
      expect(view.spirvBytes?.length, spirv.length * 4);
      expect(view.has(NvShaderLanguage.hlsl), isTrue);
      expect(view.has(NvShaderLanguage.spirv), isTrue);
      expect(view.forLanguage(NvShaderLanguage.sksl), view.sksl);
      expect(view.forLanguage(NvShaderLanguage.hlsl), view.hlsl);
      expect(view.forLanguage(NvShaderLanguage.spirv), isNull);
      expect(() => view.spirvWords![0] = 0, throwsUnsupportedError);
      expect(() => view.spirvBytes![0] = 0, throwsUnsupportedError);

      // Non-4-byte-aligned sublistView (offset +1) exercises the unaligned spirvWords fallback.
      final padded = Uint8List(encoded.length + 1)..[0] = 0x5A;
      padded.setRange(1, 1 + encoded.length, encoded);
      final unaligned = Uint8List.sublistView(padded, 1, 1 + encoded.length);
      final unalignedView = NvShaderSourceView.tryDecode(unaligned);
      expect(unalignedView, isNotNull);
      expect(unalignedView!.contentHash, const Key64(0xEC3A0C3A, 0xCA1076BE));
      expect(unalignedView.spirvWords, equals(spirv));
      expect(() => unalignedView.spirvWords![0] = 0, throwsUnsupportedError);

      // SPIR-V-only bundle via spirvBytes roundtrips cleanly.
      final spvOnly = encodeShaderSource(spirvBytes: view.spirvBytes);
      expect(spvOnly, isNotNull);
      final spvOnlyView = NvShaderSourceView.tryDecode(spvOnly!);
      expect(spvOnlyView, isNotNull);
      expect(spvOnlyView!.has(NvShaderLanguage.spirv), isTrue);
      expect(spvOnlyView.has(NvShaderLanguage.sksl), isFalse);
      expect(spvOnlyView.spirvWords, equals(spirv));

      expect(encodeShaderSource(), isNull);
      expect(encodeShaderSource(sksl: '   '), isNull);
      expect(encodeShaderSource(sksl: 'half4 main(float2 p) { return half4(1.0);'), isNull);
      expect(encodeShaderSource(sksl: 'half4 helper() { return half4(1.0); }'), isNull);
      expect(encodeShaderSource(spirv: const <int>[nvShaderSpirvMagic, 0, 0, 0, 0]), isNull);
      expect(encodeShaderSource(spirv: spirv, spirvBytes: view.spirvBytes), isNull);

      // Spoofed hash rejected
      final spoofed = Uint8List.fromList(encoded)..[0] ^= 0xFF;
      expect(NvShaderSourceView.validate(spoofed), isFalse);

      // Truncated rejected
      expect(NvShaderSourceView.validate(encoded.sublist(0, 32)), isFalse);

      // Mask clearing BIT_SPIRV while spirvWordCount != 0 rejected even with rehashed header
      final badMask = Uint8List.fromList(encoded);
      _writeU32(badMask, 8, 0x1F);
      expect(NvShaderSourceView.validate(_rehashSource(badMask)), isFalse);

      // Non-zero spirvWordCount with BIT_SPIRV unset rejected even with rehashed header
      final textOnly = encodeShaderSource(hlsl: 'float4 main() { return 1; }')!;
      final badSpvWc = Uint8List.fromList(textOnly);
      _writeU32(badSpvWc, 12, 5);
      expect(NvShaderSourceView.validate(_rehashSource(badSpvWc)), isFalse);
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

    test('canonical Rust wire & pixel parity vectors, unmodifiable bytes, control chars, and overflow guard', () {
      // Exact wire words produced by Rust `nativeview_shader::ShaderUniforms::write_words`.
      const rustUniformWords = <int>[
        0xA8B71634, 0xD47E2648, 0x0000000F, 0x40C84890, 0x03B95588, 0x00000001, 0x3F000000, 0x00000007,
        0x6F6D4175, 0x00746E75, 0x7750D1A7, 0x061F2D55, 0x00000004, 0x3DCCCCCD, 0x3E4CCCCD, 0x3E99999A,
        0x3ECCCCCD, 0x00000006, 0x74784575, 0x00006172, 0x7D62685B, 0x0A8376AE, 0x00000001, 0x3ECCCCCD,
        0x0000000B, 0x73694475, 0x73726570, 0x006E6F69, 0xD36746F1, 0x12189A17, 0x00000001, 0x3F4CCCCD,
        0x0000000A, 0x706D4175, 0x7574696C, 0x00006564, 0x233F2FBB, 0x22B39B66, 0x00000005, 0xFF28B4F0,
        0x00000008, 0x69725075, 0x7972616D, 0xDAFA7639, 0x2E023288, 0x00000001, 0x3FE00000, 0x00000006,
        0x65705375, 0x00006465, 0x40233F16, 0x91DF2F5A, 0x00000006, 0xFFFFFFF9, 0x00000005, 0x646F4D75,
        0x00000065, 0xF189C601, 0xA872ADA9, 0x00000005, 0xFFFFC8B4, 0x00000005, 0x6E695475, 0x00000074,
        0x95BBECC0, 0xC2A6ECC8, 0x00000003, 0x3E800000, 0x3F000000, 0x3F400000, 0x00000004, 0x72694475,
        0x894F8B6F, 0xC4C1D9F5, 0x00000002, 0x3E99999A, 0x3F333333, 0x00000007, 0x6E654375, 0x00726574,
        0x78A904F1, 0xE0ABAF76, 0x00000001, 0x41400000, 0x0000000A, 0x65724675, 0x6E657571, 0x00007963,
        0x3FA2FB8D, 0xE1D3390C, 0x00000005, 0xFF2040FF, 0x00000007, 0x6C6F4375, 0x0041726F, 0x5CD200FB,
        0xE244D281, 0x00000005, 0xFF80DC10, 0x00000007, 0x6C6F4375, 0x0042726F, 0x03AE4AD6, 0xE478BEC7,
        0x00000001, 0x3FA00000, 0x0000000A, 0x746E4975, 0x69736E65, 0x00007974, 0xD92BC90A, 0xE753B061,
        0x00000001, 0x42000000, 0x00000006, 0x61635375, 0x0000656C,
      ];
      // Exact 6-target wire words produced by Rust `nativeview_shader::ShaderSource::write_words`.
      const rustSourceWords = <int>[
        0xEC3A0C3A, 0xCA1076BE, 0x0000003F, 0x00000007, 0x07230203, 0x00010300, 0x00080001, 0x00000007,
        0x00000000, 0x00020011, 0x00000001, 0x0000002B, 0x0000001E, 0x0000004B, 0x00000038, 0x0000005B,
        0x666C6168, 0x616D2034, 0x66286E69, 0x74616F6C, 0x29702032, 0x72207B20, 0x72757465, 0x6168206E,
        0x2834666C, 0x29302E31, 0x237D203B, 0x73726576, 0x206E6F69, 0x20303033, 0x760A7365, 0x2064696F,
        0x6E69616D, 0x7B202928, 0x7266407D, 0x656D6761, 0x6620746E, 0x7366206E, 0x69616D5F, 0x2029286E,
        0x40203E2D, 0x61636F6C, 0x6E6F6974, 0x20293028, 0x34636576, 0x3233663C, 0x207B203E, 0x75746572,
        0x76206E72, 0x3C346365, 0x3E323366, 0x302E3128, 0x7D203B29, 0x74735B5B, 0x68637469, 0x656C6261,
        0x68205D5D, 0x34666C61, 0x66286620, 0x74616F6C, 0x29702032, 0x72207B20, 0x72757465, 0x6168206E,
        0x2834666C, 0x68302E31, 0x7D203B29, 0x616F6C66, 0x66203474, 0x616D5F73, 0x66286E69, 0x74616F6C,
        0x6F702034, 0x203A2073, 0x505F5653, 0x7469736F, 0x296E6F69, 0x53203A20, 0x61545F56, 0x74656772,
        0x72207B20, 0x72757465, 0x6C66206E, 0x3474616F, 0x302E3128, 0x2E30202C, 0x30202C30, 0x202C302E,
        0x29302E31, 0x007D203B,
      ];

      Uint8List wordsToBytes(List<int> words) {
        final out = Uint8List(words.length * 4);
        for (var i = 0; i < words.length; i++) {
          write32LE(out, i * 4, words[i]);
        }
        return out;
      }

      final uView = NvShaderUniformsView.tryDecode(wordsToBytes(rustUniformWords));
      expect(uView, isNotNull);
      expect(uView!.contentHash, const Key64(0xA8B71634, 0xD47E2648));
      expect(uView.length, 15);
      expect(uView.get('uSpeed'), const NvShaderFloat(1.75));
      expect(uView.get('uMode'), const NvShaderInt(-7));

      // P2 #25: `bytes` returns an unmodifiable view.
      expect(() => uView.bytes[0] = 0, throwsUnsupportedError);

      final rustSourceBytes = wordsToBytes(rustSourceWords);
      final sView = NvShaderSourceView.tryDecode(rustSourceBytes);
      expect(sView, isNotNull);
      expect(sView!.contentHash, const Key64(0xEC3A0C3A, 0xCA1076BE));
      expect(sView.sksl, 'half4 main(float2 p) { return half4(1.0); }');
      expect(sView.glslEs300, '#version 300 es\nvoid main() {}');
      expect(sView.wgsl, '@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }');
      expect(sView.msl, '[[stitchable]] half4 f(float2 p) { return half4(1.0h); }');
      expect(sView.hlsl, 'float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }');
      expect(
        sView.spirvWords,
        equals(const <int>[0x07230203, 0x00010300, 0x00080001, 0x00000007, 0x00000000, 0x00020011, 0x00000001]),
      );
      expect(() => sView.bytes[0] = 0, throwsUnsupportedError);

      // Dart encoder emits bit-for-bit identical wire bytes & contentHash as Rust.
      final dartEncoded = encodeShaderSource(
        sksl: 'half4 main(float2 p) { return half4(1.0); }',
        glslEs300: '#version 300 es\nvoid main() {}',
        wgsl: '@fragment fn fs_main() -> @location(0) vec4<f32> { return vec4<f32>(1.0); }',
        msl: '[[stitchable]] half4 f(float2 p) { return half4(1.0h); }',
        hlsl: 'float4 fs_main(float4 pos : SV_Position) : SV_Target { return float4(1.0, 0.0, 0.0, 1.0); }',
        spirv: const <int>[0x07230203, 0x00010300, 0x00080001, 0x00000007, 0x00000000, 0x00020011, 0x00000001],
      );
      expect(dartEncoded, equals(rustSourceBytes));

      // Control char checked before whitespace emptiness.
      expect(validateShaderText(NvShaderLanguage.sksl, '\x00'), NvShaderValidationError.disallowedControlChar);
      expect(validateShaderText(NvShaderLanguage.sksl, '\x07'), NvShaderValidationError.disallowedControlChar);

      // P2 #26: Overflow-guarded render dimensions return null cleanly without throwing.
      expect(renderShaderPresetRgba(NvShaderPreset.meshGradient, 100000, 100000, 0.0), isNull);

      // Exact Rust pixel parity vectors (18 defaults + 6 custom uniform samples).
      const defaultSamples = <(int, double, double, double, (int, int, int, int))>[
        (NvShaderPreset.custom, 0.15, 0.25, 0.4, (15, 23, 42, 255)),
        (NvShaderPreset.custom, 0.85, 0.75, 1.25, (15, 23, 42, 255)),
        (NvShaderPreset.custom, 0.5, 0.5, 0.0, (15, 23, 42, 255)),
        (NvShaderPreset.meshGradient, 0.15, 0.25, 0.4, (52, 110, 230, 255)),
        (NvShaderPreset.meshGradient, 0.85, 0.75, 1.25, (196, 79, 174, 255)),
        (NvShaderPreset.meshGradient, 0.5, 0.5, 0.0, (130, 87, 208, 255)),
        (NvShaderPreset.auroraGlow, 0.15, 0.25, 0.4, (17, 56, 77, 255)),
        (NvShaderPreset.auroraGlow, 0.85, 0.75, 1.25, (109, 66, 177, 255)),
        (NvShaderPreset.auroraGlow, 0.5, 0.5, 0.0, (159, 237, 255, 255)),
        (NvShaderPreset.rippleWave, 0.15, 0.25, 0.4, (28, 77, 109, 255)),
        (NvShaderPreset.rippleWave, 0.85, 0.75, 1.25, (22, 50, 76, 255)),
        (NvShaderPreset.rippleWave, 0.5, 0.5, 0.0, (28, 77, 109, 255)),
        (NvShaderPreset.noiseGrain, 0.15, 0.25, 0.4, (56, 57, 65, 255)),
        (NvShaderPreset.noiseGrain, 0.85, 0.75, 1.25, (32, 32, 40, 255)),
        (NvShaderPreset.noiseGrain, 0.5, 0.5, 0.0, (63, 64, 72, 255)),
        (NvShaderPreset.chromaticGlass, 0.15, 0.25, 0.4, (151, 133, 103, 255)),
        (NvShaderPreset.chromaticGlass, 0.85, 0.75, 1.25, (149, 160, 146, 255)),
        (NvShaderPreset.chromaticGlass, 0.5, 0.5, 0.0, (67, 52, 72, 255)),
      ];
      for (final (preset, u, v, t, exp) in defaultSamples) {
        expect(evalShaderPresetRgba(preset, u, v, t), exp, reason: 'default preset=$preset');
      }

      const customSamples = <(int, (int, int, int, int))>[
        (NvShaderPreset.custom, (15, 23, 42, 255)),
        (NvShaderPreset.meshGradient, (92, 135, 186, 255)),
        (NvShaderPreset.auroraGlow, (255, 202, 255, 255)),
        (NvShaderPreset.rippleWave, (180, 113, 62, 255)),
        (NvShaderPreset.noiseGrain, (61, 66, 85, 255)),
        (NvShaderPreset.chromaticGlass, (92, 155, 255, 255)),
      ];
      for (final (preset, exp) in customSamples) {
        expect(evalShaderPresetRgba(preset, 0.35, 0.62, 0.75, uView), exp, reason: 'custom preset=$preset');
      }
    });
  });

  group('NvShaderParamOverrides', () {
    Uint32List packOverrides(List<(int nodeId, int kind, Key64 key, double v0, double v1, double v2, double v3, int i0)> recs) {
      final sorted = [...recs]..sort((a, b) {
          final nc = a.$1.compareTo(b.$1);
          return nc != 0 ? nc : a.$3.compareTo(b.$3);
        });
      final bd = ByteData(sorted.length * nvParamOverrideSize);
      for (var i = 0; i < sorted.length; i++) {
        final (nid, kind, key, v0, v1, v2, v3, i0) = sorted[i];
        final at = i * nvParamOverrideSize;
        bd
          ..setUint32(at, nid, Endian.little)
          ..setUint32(at + 4, kind, Endian.little)
          ..setUint32(at + 8, key.lo, Endian.little)
          ..setUint32(at + 12, key.hi, Endian.little);
        if (kind == nvParamOverrideI32) {
          bd.setInt32(at + 16, i0, Endian.little);
        } else {
          bd
            ..setFloat32(at + 16, v0, Endian.little)
            ..setFloat32(at + 20, v1, Endian.little)
            ..setFloat32(at + 24, v2, Endian.little)
            ..setFloat32(at + 28, v3, Endian.little);
        }
      }
      return Uint32List.view(bd.buffer);
    }

    test('all 6 kinds, unsigned Key64 binary search, kind-mismatch fallback, and deterministic hash', () {
      const kLow = Key64(1, 0);
      const kMidPos = Key64(0xFFFFFFFF, 0x7FFFFFFF);
      const kMidNeg = Key64(0, 0x80000000);
      const kMax = Key64(0xFFFFFFFF, 0xFFFFFFFF);
      final kVec3 = constId('uDir');
      final kColor = constId('uTint');
      final kMinI32 = constId('uMin');
      final kNeg1 = constId('uNeg1');
      final kMaxI32 = constId('uMax');

      const nodeId = 2;
      final ovWords = packOverrides([
        (nodeId, nvParamOverrideF32, kLow, 3.25, 0, 0, 0, 0),
        (nodeId, nvParamOverrideVec2, kMidPos, 0.25, 0.75, 0, 0, 0),
        (nodeId, nvParamOverrideVec4, kMidNeg, 1.5, -2.0, 3.0, 4.0, 0),
        (nodeId, nvParamOverrideI32, kMax, 0, 0, 0, 0, -37),
        (nodeId, nvParamOverrideVec3, kVec3, 0.125, 0.25, 0.5, 0, 0),
        (nodeId, nvParamOverrideColorRgba, kColor, 1.5, -0.25, 0.5, double.nan, 0),
        (nodeId, nvParamOverrideI32, kMinI32, 0, 0, 0, 0, -2147483648),
        (nodeId, nvParamOverrideI32, kNeg1, 0, 0, 0, 0, -1),
        (nodeId, nvParamOverrideI32, kMaxI32, 0, 0, 0, 0, 2147483647),
      ]);

      const schema = Key64(0x1234, 0x5678);
      final reader = SceneReader(
        expectedSchema: schema,
        schemaHash: schema,
        frameId: const Key64(1, 0),
        nodeCapacity: 4,
        rows: Uint32List(4 * nodeRowWords)
          ..[nodeRowWords + 7] = (1 << 24)
          ..[2 * nodeRowWords + 7] = (1 << 24),
        rects: Float32List(4 * layoutRectFloats),
        textSlab: Uint8List(0),
        childrenSlab: Uint32List(0),
        dirtyIndices: Uint32List(0),
        removedIds: Uint32List(0),
        facts: sceneFactEntries(topLayerStates: Uint8List(4), boxKinds: Uint8List(4)),
        paramOverrides: ovWords,
      );

      final fromScene = NvShaderParamOverrides.fromScene(reader, nodeId);
      final fromList = NvShaderParamOverrides.fromList(reader.paramOverridesOf(nodeId));
      expect(identical(reader.paramOverridesF, reader.paramOverridesF), isTrue);
      expect(reader.paramOverridesF.length, reader.paramOverrides.length);
      expect(fromScene.isEmpty, isFalse);
      expect(fromScene.length, 9);
      expect(fromScene.contentHash, isNot(Key64.zero));
      expect(fromList.contentHash, fromScene.contentHash);
      expect(NvShaderParamOverrides.fromScene(reader, 3).isEmpty, isTrue);
      expect(NvShaderParamOverrides.empty.contentHash, Key64.zero);

      final base = NvShaderUniformsView.tryDecode(encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uTint': const NvShaderFloat(9.5),
        'uDir': const NvShaderInt(42),
        'uBaseOnly': const NvShaderFloat(6.25),
      })!)!;

      // Unsigned 64-bit key lookup across signed boundary
      expect(fromScene.floatOr(kLow, base, 0.0), 3.25);
      expect(fromScene.vec2Or(kMidPos, base, (0.0, 0.0)), (0.25, 0.75));
      expect(fromScene.rgbaOr(kMidNeg, base, (0, 0, 0, 0)), (1.5, -2.0, 3.0, 4.0));
      expect(fromScene.intOr(kMax, base, 0), -37);
      expect(fromScene.vec3Or(kVec3, base, (0, 0, 0)), (0.125, 0.25, 0.5));
      expect(fromScene.rgbaOr(kColor, base, (0, 0, 0, 0)), (1.0, 0.0, 0.5, 0.0));
      expect(fromScene.intOr(kMinI32, base, 0), -2147483648);
      expect(fromScene.intOr(kNeg1, base, 0), -1);
      expect(fromScene.intOr(kMaxI32, base, 0), 2147483647);

      // Kind mismatch falls back cleanly to base NvShaderUniformsView
      expect(fromScene.floatOr(kColor, base, -1.0), 9.5);
      expect(fromScene.intOr(kVec3, base, -1), 42);
      expect(fromScene.floatOr(constId('uBaseOnly'), base, -1.0), 6.25);

      // Hash mixing is identity for empty and distinct for non-empty
      expect(NvShaderParamOverrides.mixHash(base.contentHash, Key64.zero), base.contentHash);
      expect(NvShaderParamOverrides.mixHash(base.contentHash, fromScene.contentHash), isNot(base.contentHash));

      // Preset evaluation prioritizes overrides over base uniforms and reverts when cleared
      final redBase = NvShaderUniformsView.tryDecode(encodeShaderUniforms(<String, NvShaderUniformValue>{
        'uColorA': NvShaderColor.rgba(255, 0, 0),
        'uColorB': NvShaderColor.rgba(255, 0, 0),
        'uColorC': NvShaderColor.rgba(255, 0, 0),
        'uColorD': NvShaderColor.rgba(255, 0, 0),
      })!)!;
      final greenOv = NvShaderParamOverrides.fromRange(
        packOverrides([
          (nodeId, nvParamOverrideColorRgba, NvShaderUniformKeys.colorA, 0, 1, 0, 1, 0),
          (nodeId, nvParamOverrideColorRgba, NvShaderUniformKeys.colorB, 0, 1, 0, 1, 0),
          (nodeId, nvParamOverrideColorRgba, NvShaderUniformKeys.colorC, 0, 1, 0, 1, 0),
          (nodeId, nvParamOverrideColorRgba, NvShaderUniformKeys.colorD, 0, 1, 0, 1, 0),
        ]),
        0,
        4,
      );
      expect(evalShaderPresetRgba(NvShaderPreset.meshGradient, 0.5, 0.5, 0.0, redBase), (255, 0, 0, 255));
      expect(evalShaderPresetRgba(NvShaderPreset.meshGradient, 0.5, 0.5, 0.0, redBase, greenOv), (0, 255, 0, 255));
      final rendered = renderShaderPresetRgba(NvShaderPreset.meshGradient, 4, 4, 0.0, uniforms: redBase, overrides: greenOv)!;
      expect((rendered[0], rendered[1], rendered[2], rendered[3]), (0, 255, 0, 255));
    });
  });
}

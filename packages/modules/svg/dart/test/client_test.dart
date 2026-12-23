import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_svg_dart/ffi.dart';
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';
import 'package:test/test.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint8List _buildSimplePictureBytes() {
  final body = <int>[
    _f32Bits(0.0),
    _f32Bits(0.0),
    _f32Bits(24.0),
    _f32Bits(24.0),
    NvSvgPicture.opMoveTo,
    _f32Bits(2.0),
    _f32Bits(2.0),
    NvSvgPicture.opLineTo,
    _f32Bits(22.0),
    _f32Bits(22.0),
    NvSvgPicture.opClose,
    NvSvgPicture.opPaintPath,
    nvSvgPaintFill | nvSvgPaintFillCurrentColor,
    0xFF000000,
    0,
    _f32Bits(0.0),
  ];
  final bodyBytes = ByteData(body.length * 4);
  for (var i = 0; i < body.length; i++) {
    bodyBytes.setUint32(i * 4, body[i], Endian.little);
  }
  final hash = xxh64(bodyBytes.buffer.asUint8List());
  final total = 3 + body.length;
  final out = ByteData(total * 4);
  out.setUint32(0, 4, Endian.little);
  out.setUint32(4, hash.lo, Endian.little);
  out.setUint32(8, hash.hi, Endian.little);
  for (var i = 0; i < body.length; i++) {
    out.setUint32((3 + i) * 4, body[i], Endian.little);
  }
  return out.buffer.asUint8List();
}

final class _FakeSvgTransport implements NvServiceTransport {
  _FakeSvgTransport(this.compiledBytes);

  final Uint8List compiledBytes;

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != SvgDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    if (methodId == SvgDirectConstants.methodParseMarkup ||
        methodId == SvgDirectConstants.methodParseMarkupBytes) {
      final src = utf8.decode(request);
      if (!src.contains('<svg')) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid svg markup');
      }
      return compiledBytes;
    }
    if (methodId == SvgDirectConstants.methodInspectPicture) {
      if (NvSvgPicture.validate(request) != null) {
        throw DirectException(ModStatus.codec.code, 'invalid picture bytes');
      }
      final bd = ByteData.sublistView(request);
      final info = SvgPictureInfo(
        viewBoxX: bd.getFloat32(12, Endian.little),
        viewBoxY: bd.getFloat32(16, Endian.little),
        viewBoxW: bd.getFloat32(20, Endian.little),
        viewBoxH: bd.getFloat32(24, Endian.little),
        opCount: bd.getUint32(0, Endian.little),
        wordCount: request.length ~/ 4,
        hashLo: bd.getUint32(4, Endian.little),
        hashHi: bd.getUint32(8, Endian.little),
      );
      final w = WireWriter();
      info.encodeWire(w);
      return w.toBytes();
    }
    if (methodId == SvgDirectConstants.methodValidatePicture) {
      final valid = NvSvgPicture.validate(request) == null;
      return Uint8List.fromList(<int>[valid ? 1 : 0]);
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method $methodId');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  test('SvgClient roundtrips parseMarkup, parseMarkupBytes, inspectPicture, validatePicture', () {
    final compiled = _buildSimplePictureBytes();
    expect(NvSvgPicture.validate(compiled), isNull);

    final client = SvgClient.transport(_FakeSvgTransport(compiled));
    addTearDown(client.dispose);

    final fromStr = client.parseMarkup('<svg viewBox="0 0 24 24"></svg>');
    expect(fromStr, equals(compiled));

    final fromBytes = client.parseMarkupBytes(Uint8List.fromList(utf8.encode('<svg viewBox="0 0 24 24"></svg>')));
    expect(fromBytes, equals(compiled));

    expect(client.validatePicture(compiled), isTrue);
    expect(client.validatePicture(Uint8List(4)), isFalse);

    final info = client.inspectPicture(compiled);
    expect(info.viewBoxX, equals(0.0));
    expect(info.viewBoxY, equals(0.0));
    expect(info.viewBoxW, equals(24.0));
    expect(info.viewBoxH, equals(24.0));
    expect(info.opCount, equals(4));
    expect(info.wordCount, equals(compiled.length ~/ 4));
    expect(info.hashLo != 0 || info.hashHi != 0, isTrue);
  });

  test('SvgClient propagates typed DirectException errors on invalid inputs', () {
    final compiled = _buildSimplePictureBytes();
    final client = SvgClient.transport(_FakeSvgTransport(compiled));
    addTearDown(client.dispose);

    expect(
      () => client.parseMarkup('<not-svg/>'),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.invalidArg.code)),
    );
    expect(
      () => client.inspectPicture(Uint8List(12)),
      throwsA(isA<DirectException>().having((e) => e.statusCode, 'statusCode', ModStatus.codec.code)),
    );
  });
}

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

int _fbits(double v) {
  final b = ByteData(4)..setFloat32(0, v, Endian.little);
  return b.getUint32(0, Endian.little);
}

int _hdr(int tag, int mode) =>
    (tag & nvMaskImageTagMask) | ((mode << nvMaskImageModeShift) & nvMaskImageModeMask);

Uint8List _words(List<int> ws) {
  final out = Uint8List(ws.length * 4);
  final bd = ByteData.sublistView(out);
  for (var i = 0; i < ws.length; i++) {
    bd.setUint32(i * 4, ws[i], Endian.little);
  }
  return out;
}

Uint8List _encodeImage(int mode, String uri, {int padByte = 0}) {
  final utf8 = encodeUtf8Strict(uri);
  final uriWords = (utf8.length + 3) >>> 2;
  final out = Uint8List((nvMaskImageImageHdrWords + uriWords) * 4)..fillRange(0, (nvMaskImageImageHdrWords + uriWords) * 4, padByte);
  final bd = ByteData.sublistView(out);
  bd.setUint32(0, _hdr(nvMaskImageTagImage, mode), Endian.little);
  bd.setUint32(4, utf8.length, Endian.little);
  out.setRange(8, 8 + utf8.length, utf8);
  return out;
}

void runMaskImage(Check c) {
  final lin = NvMaskImageView.decode(_words([
    _hdr(nvMaskImageTagLinear, nvMaskModeAlpha),
    _fbits(180.0), 2,
    _fbits(0.25), 0xFF000000,
    _fbits(1.0), 0x00000000,
  ]));
  c.that(lin != null, 'lin decoded');
  if (lin != null) {
    c.eq(lin.tag, nvMaskImageTagLinear, 'lin tag');
    c.that(!lin.isLuminance, 'lin alpha');
    c.eq(lin.stopCount, 2, 'lin stops');
    c.that((lin.stopOffset(0) - 0.25).abs() < 1e-6, 'lin stop0 off');
    c.eq(lin.stopColor(0), 0xFF000000, 'lin stop0 color');
    c.eq(lin.stopColor(1), 0, 'lin stop1 color');
  }

  final rad = NvMaskImageView.decode(_words([
    _hdr(nvMaskImageTagRadial, nvMaskModeLuminance),
    _fbits(0.5), _fbits(0.25), _fbits(1.2), _fbits(0.8), 2,
    _fbits(0.0), 0xFFFFFFFF,
    _fbits(1.0), 0xFF000000,
  ]));
  c.that(rad != null && rad.isLuminance, 'rad luminance decoded');

  final con = NvMaskImageView.decode(_words([
    _hdr(nvMaskImageTagConic, nvMaskModeAlpha),
    _fbits(-0.25), _fbits(1.5), _fbits(1.57), 2,
    _fbits(0.0), 0xFF000000,
    _fbits(0.5), 0,
  ]));
  c.that(con != null && con.tag == nvMaskImageTagConic, 'conic decoded');

  final img = NvMaskImageView.decode(_encodeImage(nvMaskModeLuminance, 'data:image/svg+xml;base64,PHN2Zz4='));
  c.that(img != null && img.isLuminance && img.uri == 'data:image/svg+xml;base64,PHN2Zz4=', 'img decoded');

  c.that(isValidNvBlendMode(NvBlendMode.normal), 'blend normal');
  c.that(isValidNvBlendMode(NvBlendMode.plusLighter), 'blend plusLighter');
  c.that(!isValidNvBlendMode(nvOverrideMixBlendModeMax + 1), 'blend oob');

  // Adversarial rejections
  c.that(NvMaskImageView.decode(Uint8List(0)) == null, 'empty');
  c.that(NvMaskImageView.decode(Uint8List(5)) == null, 'unaligned');
  c.that(NvMaskImageView.decode(_words([0x00010000 | _hdr(nvMaskImageTagLinear, 0), 0, 2, 0, 0, _fbits(1.0), 0])) == null, 'reserved');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 2), 0, 2, 0, 0, _fbits(1.0), 0])) == null, 'bad mode');
  c.that(NvMaskImageView.decode(_words([_hdr(5, 0), 0, 2, 0, 0, _fbits(1.0), 0])) == null, 'bad tag');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 0), _fbits(double.nan), 2, 0, 0, _fbits(1.0), 0])) == null, 'nan angle');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagRadial, 0), _fbits(0.5), _fbits(0.5), _fbits(-0.1), _fbits(1.0), 2, 0, 0, _fbits(1.0), 0])) == null, 'neg radius');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 0), 0, 1, 0, 0])) == null, 'too few stops');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 0), 0, 4097])) == null, 'too many stops');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 0), 0, 2, _fbits(0.7), 0, _fbits(0.3), 0])) == null, 'non-monotonic');
  c.that(NvMaskImageView.decode(_words([_hdr(nvMaskImageTagLinear, 0), 0, 2, 0, 0, _fbits(1.0), 0, 0])) == null, 'trailing word');
  c.that(NvMaskImageView.decode(_encodeImage(0, 'abc', padByte: 0xFF)) == null, 'nonzero pad');
  final badUtf8 = _encodeImage(0, 'abcd');
  badUtf8[8] = 0xFF;
  c.that(NvMaskImageView.decode(badUtf8) == null, 'bad utf8');
  c.that(NvMaskImageView.decode(_encodeImage(0, '/a)b.svg')) == null, 'css breakout');
  c.that(NvMaskImageView.decode(_encodeImage(0, '  JaVaScRiPt:alert(1)')) == null, 'js scheme');
  c.that(NvMaskImageView.decode(_encodeImage(0, '</style>')) == null, 'tag close');
  c.that(NvMaskImageView.decode(_encodeImage(0, '\uFEFFjavascript:alert(1)')) == null, 'bom js');
  c.that(NvMaskImageView.decode(_encodeImage(0, '  \uFEFF/mask.png')) == null, 'space bom');
  c.that(NvMaskImageView.decode(_encodeImage(0, '\u00A0javascript:alert(1)')) == null, 'nbsp js');
  c.that(NvMaskImageView.decode(_encodeImage(0, '   ')) == null, 'spaces only');
  c.that(NvMaskImageView.decode(_encodeImage(0, 'data:text/html,<script>alert(1)</script>')) == null, 'data html');
  c.that(NvMaskImageView.decode(_encodeImage(0, '  DATA: text/html;base64,PHNjcmlwdD4=')) == null, 'data html spaced');
  c.that(NvMaskImageView.decode(_encodeImage(0, 'data:application/xhtml+xml,<svg/>')) == null, 'data xhtml');
}

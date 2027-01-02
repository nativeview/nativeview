// Pure-Dart text helpers: CSS `font-family` lists (the vectors of `host-cxx/tests/runtime/hooks.cpp`)
// and `NvMeasuredParagraph` run decoding.
import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';

import 'check.dart';

void runText(Check c) {
  bool same(List<(String, bool)> a, List<(String, bool)> b) =>
      a.length == b.length && [for (var i = 0; i < a.length; i++) a[i] == b[i]].every((x) => x);

  c.that(same(nvSplitFontFamilies(" 'Fira Code' ,\t\"Segoe UI\",, monospace ,"),
      [('Fira Code', true), ('Segoe UI', true), ('monospace', false)]), 'quoted, tabbed, empty entries');
  c.that(same(nvSplitFontFamilies('"Foo, Bar", \'Baz Qux\' , serif'),
      [('Foo, Bar', true), ('Baz Qux', true), ('serif', false)]), 'quoted names keep commas');
  c.that(same(nvSplitFontFamilies("'Open, Sans"), [('Open, Sans', true)]), 'unterminated quote runs to the end');
  c.that(same(nvSplitFontFamilies('"A" junk, B'), [('A', true), ('B', false)]), 'junk after a quote is dropped');
  c.that(nvSplitFontFamilies('').isEmpty && nvSplitFontFamilies(" , '' ,").isEmpty, 'empty lists');
  c.eq(nvGenericFontFamily('MONOSPACE'), NvGenericFontFamily.monospace, 'generic monospace');
  c.eq(nvGenericFontFamily('Sans-Serif'), NvGenericFontFamily.sansSerif, 'generic sans-serif');
  c.eq(nvGenericFontFamily('ui-serif'), NvGenericFontFamily.serif, 'generic ui-serif');
  c.eq(nvGenericFontFamily('System-UI'), NvGenericFontFamily.systemUi, 'generic system-ui');
  c.eq(nvGenericFontFamily('Menlo'), NvGenericFontFamily.none, 'named family');
  c.eq(nvGenericFontFamily('monospaced'), NvGenericFontFamily.none, 'near-miss keyword');

  // Two runs over "héllo world" (UTF-8 offsets), the second with two variation axes.
  final text = Uint8List.fromList(utf8.encode('héllo world'));
  final families = Uint8List.fromList(utf8.encode('Inter, sans-serif'));
  final variations = Uint32List(6);
  final vf = Float32List.sublistView(variations);
  variations[0] = 0x77676874; // wght
  vf[1] = 700;
  variations[2] = 0x77647468; // wdth
  vf[3] = 87.5;
  variations[4] = 0x736C6E74; // slnt (unreferenced)
  vf[5] = -10;
  TextRun run(int off, int len,
          {int famOff = 0, int famLen = 0, int varOff = 0, int varLen = 0, int featOff = 0, int featLen = 0}) =>
      TextRun(
          textOff: off, textLen: len, nodeId: 7, color: 0, background: 0, fontSize: 14, letterSpacing: 0,
          lineHeight: 0, fontFamilyOff: famOff, fontFamilyLen: famLen, fontWeight: 400, lineHeightUnit: 2,
          fontStyle: 0, textDecoration: 0, runFlags: 0, fontVarOff: varOff, fontVarLen: varLen,
          fontFeatOff: featOff, fontFeatLen: featLen);
  final a = run(0, 6, famOff: 0, famLen: 5);
  final b = run(6, 6, varOff: 0, varLen: 2, featOff: 2, featLen: 1);
  final p = NvMeasuredParagraph(text: text, fontFamilies: families, runs: [a, b], fontSettings: variations);
  c.eq(p.runText(a), 'héllo', 'run text decodes UTF-8 offsets');
  c.eq(p.runText(b), ' world', 'second run text');
  c.eq(p.runFontFamily(a), 'Inter', 'run font family from the family slab');
  c.eq(p.runFontFamily(b), '', 'no family: host default');
  final axes = p.runVariations(b);
  c.that(axes.length == 2 && axes[0] == (0x77676874, 700.0) && axes[1] == (0x77647468, 87.5), 'run variation axes');
  c.that(p.runVariations(a).isEmpty, 'no axes');
  c.that(p.runFeatures(b).length == 1 && p.runFeatures(b)[0] == (0x736C6E74, -10.0), 'run features share the slab');
  c.that(p.runFeatures(a).isEmpty, 'no features');
  c.eq(p.runText(run(6, 99)), '', 'out-of-range run text is empty, never a throw');
  c.that(p.runVariations(run(0, 1, varOff: 2, varLen: 2)).isEmpty, 'out-of-range axes are empty');

  // `TextRun.decode` reads the 21-word ABI layout: `font_var_{off,len}` in word 13,
  // `font_feat_{off,len}` in word 15, the baseline shift in word 16, `font_family` in word 17.
  final words = Uint32List(textRunWords);
  final f = Float32List.sublistView(words);
  words
    ..[0] = 3
    ..[1] = 4
    ..[2] = 9
    ..[10] = 600 | (1 << 16) | (1 << 24)
    ..[11] = 1 | (8 << 8)
    ..[12] = 42
    ..[13] = 5 | (3 << 16)
    ..[14] = 77
    ..[15] = 8 | (2 << 16)
    ..[17] = 99
    ..[18] = 0xFF0000FF;
  f[5] = 13.5;
  f[16] = 4.5;
  f[19] = 2.5;
  f[20] = -1.0;
  final d = TextRun.decode(words, f, 0);
  c.that(d.textOff == 3 && d.textLen == 4 && d.nodeId == 9 && d.fontSize == 13.5, 'decode offsets / size');
  c.that(d.fontWeight == 600 && d.lineHeightUnit == 1 && d.fontStyle == 1, 'decode packed word 10');
  c.that(d.textDecoration == 1 && d.runFlags == 8, 'decode packed word 11');
  c.that(d.fontVariations == 42 && d.fontVarOff == 5 && d.fontVarLen == 3, 'decode font variation words');
  c.that(d.fontFeatures == 77 && d.fontFeatOff == 8 && d.fontFeatLen == 2, 'decode font feature words');
  c.that(d.baselineShift == 4.5, 'decode baseline shift');
  c.that(d.fontFamily == 99, 'decode font family resource id');
  c.that(d.textDecorationColor == null && d.textDecorationThickness == null && d.textUnderlineOffset == null,
      'decoration values without their bit are unset');
  words[11] |= 7 << 24;
  final lines = TextRun.decode(words, f, 0);
  c.that(lines.textDecorationStyle == 0 && lines.textDecorationColor == 0xFF0000FF, 'decode decoration color');
  c.that(lines.textDecorationThickness == 2.5 && lines.textUnderlineOffset == -1.0, 'decode thickness and offset');
}

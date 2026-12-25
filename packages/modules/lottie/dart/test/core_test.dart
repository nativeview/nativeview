import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show Key64;
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';
import 'package:test/test.dart';

int _f32(double v) => LottieHeader.f32ToBits(v);

const int _none = NvLottieFormatPolicy.lottieNoneIndex;

int _packRgba(int r, int g, int b, [int a = 255]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

int _cmpKey(Key64 a, Key64 b) => a.compareTo(b);

Uint32List buildSolidAssetWords(double w, double h, double fps, double ip, double op) {
  final total = NvLottieFormatPolicy.lottieHeaderWords +
      NvLottieFormatPolicy.lottieCompWords +
      NvLottieFormatPolicy.lottieLayerWords;
  final words = Uint32List(total);
  words[0] = NvLottieFormatPolicy.lottieAssetMagic;
  words[1] = NvLottieFormatPolicy.lottieAssetVersion;
  words[2] = 9999;
  words[4] = _f32(w);
  words[5] = _f32(h);
  words[6] = _f32(fps);
  words[7] = _f32(ip);
  words[8] = _f32(op);
  words[9] = 1;
  words[15] = 1;
  final cb = NvLottieFormatPolicy.lottieHeaderWords;
  words[cb] = 0;
  words[cb + 1] = 1;
  final lb = cb + NvLottieFormatPolicy.lottieCompWords;
  words[lb] = NvLottieFormatPolicy.lottieLayerSolid;
  words[lb + 1] = _none;
  words[lb + 2] = _f32(ip);
  words[lb + 3] = _f32(op);
  words[lb + 5] = _none;
  words[lb + 6] = _none;
  words[lb + 7] = _none;
  words[lb + 8] = _none;
  words[lb + 9] = _none;
  words[lb + 11] = 0xFF22C55E;
  words[lb + 12] = _f32(w);
  words[lb + 13] = _f32(h);
  words[lb + 14] = _f32(1.0);
  words[lb + 17] = _none;
  return words;
}

/// Builds a rich `NVLT` v2 asset containing:
/// - Markers (`idle` [0..20], `action` [20..60], plus high-bit unsigned keys)
/// - Property slots (`color.primary`, `style.solid`, `style.outline.width`, `slot.fallback` with
///   distinct `defaultTrack`)
/// - Layer 0 (matte source): circle at (60, 60) radius 40
/// - Layer 1 (content, alpha or inverted-alpha matted by layer 0): rect at (60, 60) with
///   keyframed radial gradient + focal point (h=50, a=90)
/// - Layer 2 (bottom): rect at (30, 60) with slot-bound fill & dashed stroke
Uint32List buildFullV2AssetWords({
  int matteMode = NvLottieFormatPolicy.lottieMatteAlpha,
  bool oddDash = false,
  bool useDefaultTrackTest = false,
}) {
  final floats = <double>[];
  int pushFloats(List<double> vs) {
    final off = floats.length;
    floats.addAll(vs);
    return off;
  }

  final tracks = <List<int>>[];
  final keyframes = <List<int>>[];

  int addStaticTrack(List<double> vals, {int slotIdx = _none}) {
    final off = pushFloats(vals);
    final idx = tracks.length;
    tracks.add([vals.length, off, 0, slotIdx]);
    return idx;
  }

  int addKfTrack(int dims, List<(double, List<double>)> kfs, {int slotIdx = _none}) {
    final firstKf = keyframes.length;
    for (final (t, vals) in kfs) {
      final vo = pushFloats(vals);
      keyframes.add([_f32(t), vo, _f32(0.0), _f32(0.0), _f32(1.0), _f32(1.0), 0, 0]);
    }
    final idx = tracks.length;
    tracks.add([dims, firstKf, kfs.length, slotIdx]);
    return idx;
  }

  // Raw unsorted slots: (Key64, kind, defaultTrackPlaceholder)
  final kPrimary = Key64.of('color.primary');
  final kSolid = Key64.of('style.solid');
  final kWidth = Key64.of('style.outline.width');
  final rawSlots = <(Key64, int, int)>[
    (kPrimary, NvLottieFormatPolicy.lottieSlotColor, _none),
    (kSolid, NvLottieFormatPolicy.lottieSlotScalar, _none),
    (kWidth, NvLottieFormatPolicy.lottieSlotScalar, _none),
  ]..sort((a, b) => _cmpKey(a.$1, b.$1));

  int slotIndexOf(Key64 k) => rawSlots.indexWhere((s) => s.$1 == k);
  final sPrimary = slotIndexOf(kPrimary);
  final sSolid = slotIndexOf(kSolid);
  final sWidth = slotIndexOf(kWidth);

  // Layer transform tracks
  final tPos60 = addStaticTrack([60.0, 60.0]);
  final tPos30 = addStaticTrack([30.0, 60.0]);
  final tOp50 = addStaticTrack([50.0]);
  final tSz80 = addStaticTrack([80.0, 80.0]);
  final tSz100 = addStaticTrack([100.0, 100.0]);
  final tSz30 = addStaticTrack([30.0, 30.0]);
  final tZero2 = addStaticTrack([0.0, 0.0]);
  final tWhite = addStaticTrack([1.0, 1.0, 1.0]);
  // Default track for color.primary (distinct from inline black track when useDefaultTrackTest)
  final tDefaultBlue = addStaticTrack([0.1, 0.2, 0.9]);
  final tInlineBlack = addStaticTrack([0.0, 0.0, 0.0], slotIdx: sPrimary);
  final tSolidOp = addStaticTrack([100.0], slotIdx: sSolid);
  final tStrokeW = addStaticTrack([4.0], slotIdx: sWidth);

  // Bind slot default tracks
  rawSlots[sPrimary] = (
    kPrimary,
    NvLottieFormatPolicy.lottieSlotColor,
    useDefaultTrackTest ? tDefaultBlue : _none,
  );
  rawSlots[sSolid] = (kSolid, NvLottieFormatPolicy.lottieSlotScalar, tSolidOp);
  rawSlots[sWidth] = (kWidth, NvLottieFormatPolicy.lottieSlotScalar, tStrokeW);

  // Gradient geometry tracks (radial: s=[0,0], e=[50,0], hl_len=50, hl_angle=90)
  final tGradEnd = addStaticTrack([50.0, 0.0]);
  final tHlLen = addStaticTrack([50.0]);
  final tHlAng = addStaticTrack([90.0]);

  // Gradient stops keyframes: 2 stops * 5 floats
  final gKf0Off = pushFloats([
    0.0, 1.0, 0.0, 0.0, 1.0, // offset 0: red alpha 1.0
    1.0, 0.0, 0.0, 1.0, 0.5, // offset 1: blue alpha 0.5
  ]);
  final gKf1Off = pushFloats([
    0.0, 0.0, 1.0, 0.0, 1.0, // offset 0: green alpha 1.0
    1.0, 1.0, 1.0, 0.0, 1.0, // offset 1: yellow alpha 1.0
  ]);
  final gFirstKf = keyframes.length;
  keyframes.add([_f32(0.0), gKf0Off, _f32(0.0), _f32(0.0), _f32(1.0), _f32(1.0), 0, 0]);
  keyframes.add([_f32(60.0), gKf1Off, _f32(0.0), _f32(0.0), _f32(1.0), _f32(1.0), 0, 0]);
  final gradients = <List<int>>[
    [2, gFirstKf, 2, 0], // stop_count=2, first_kf, kf_count=2
  ];

  // Dashes
  final tDash8 = addStaticTrack([8.0]);
  final tGap4 = addStaticTrack([4.0]);
  final tDashOff = addKfTrack(1, [(0.0, [0.0]), (60.0, [12.0])]);
  final dashes = oddDash
      ? <List<int>>[
          [NvLottieFormatPolicy.lottieDashLength, tDash8],
        ]
      : <List<int>>[
          [NvLottieFormatPolicy.lottieDashLength, tDash8],
          [NvLottieFormatPolicy.lottieDashGap, tGap4],
        ];

  // Shapes
  List<int> shapeRec(int kind, {int t0 = _none, int t1 = _none, int t2 = _none, int t3 = _none, int t4 = _none, int t5 = _none, int t6 = _none, int aux0 = 0, int aux1 = 0, int aux2 = 0, int flags = 0}) =>
      [kind, t0, t1, t2, t3, t4, t5, t6, aux0, aux1, aux2, flags];

  final shapes = <List<int>>[
    // Layer 0 (matte source): shapes 0..2
    shapeRec(NvLottieFormatPolicy.lottieShapeEllipse, t0: tZero2, t1: tSz80),
    shapeRec(NvLottieFormatPolicy.lottieShapeFill, t0: tWhite, aux2: 1),
    // Layer 1 (matted gradient rect): shapes 2..4
    shapeRec(NvLottieFormatPolicy.lottieShapeRect, t0: tZero2, t1: tSz100),
    shapeRec(
      NvLottieFormatPolicy.lottieShapeGradientFill,
      t0: tZero2,
      t1: tGradEnd,
      t2: _none,
      t3: tHlLen,
      t4: tHlAng,
      aux0: 0,
      aux1: NvLottieFormatPolicy.lottieGradientRadial,
      aux2: 1,
    ),
    // Layer 2 (bottom slot-bound rect + fill + dashed stroke): shapes 4..7
    shapeRec(NvLottieFormatPolicy.lottieShapeRect, t0: tZero2, t1: tSz30),
    shapeRec(NvLottieFormatPolicy.lottieShapeFill, t0: tInlineBlack, t1: tSolidOp, aux2: 1),
    shapeRec(
      NvLottieFormatPolicy.lottieShapeStroke,
      t0: tInlineBlack,
      t1: _none,
      t2: tStrokeW,
      t3: tDashOff,
      aux0: 0,
      aux1: dashes.length,
      aux2: (40 << 8) | (1 << 4) | 1,
    ),
  ];

  // Layers (3 * 18 words)
  List<int> layerRec({
    required int kind,
    required int posTrack,
    int opTrack = _none,
    required int firstShape,
    required int shapeCount,
    int flags = 0,
    int matteM = NvLottieFormatPolicy.lottieMatteNone,
    int matteIdx = _none,
  }) =>
      [
        kind,
        _none,
        _f32(0.0),
        _f32(60.0),
        _f32(0.0),
        _none,
        posTrack,
        _none,
        _none,
        opTrack,
        firstShape,
        shapeCount,
        0,
        0,
        _f32(1.0),
        flags,
        matteM,
        matteIdx,
      ];

  final layers = <List<int>>[
    layerRec(
      kind: NvLottieFormatPolicy.lottieLayerShape,
      posTrack: tPos60,
      firstShape: 0,
      shapeCount: 2,
      flags: NvLottieFormatPolicy.lottieLayerFlagMatteSource,
    ),
    layerRec(
      kind: NvLottieFormatPolicy.lottieLayerShape,
      posTrack: tPos60,
      opTrack: tOp50, // 50% opacity on matted content; mask must still evaluate with parentOp = 1.0!
      firstShape: 2,
      shapeCount: 2,
      matteM: matteMode,
      matteIdx: 0,
    ),
    layerRec(
      kind: NvLottieFormatPolicy.lottieLayerShape,
      posTrack: tPos30,
      firstShape: 4,
      shapeCount: 3,
    ),
  ];

  // Markers (sorted by unsigned Key64)
  final markers = <(Key64, double, double)>[
    (Key64.of('idle'), 0.0, 20.0),
    (Key64.of('action'), 20.0, 40.0),
    (const Key64(0xFFFFFFFF, 0x80000001), 10.0, 5.0),
    (const Key64(0x00000001, 0x7FFFFFFF), 5.0, 5.0),
  ]..sort((a, b) => _cmpKey(a.$1, b.$1));

  final out = <int>[
    // Header (20 words)
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0xCAFE0002,
    0x00000002,
    _f32(120.0),
    _f32(120.0),
    _f32(60.0),
    _f32(0.0),
    _f32(60.0),
    layers.length,
    shapes.length,
    tracks.length,
    keyframes.length,
    0, // pathKfCount
    floats.length,
    1, // compCount
    markers.length,
    rawSlots.length,
    gradients.length,
    dashes.length,
    // Comp 0
    0, layers.length,
    // Layers
    for (final l in layers) ...l,
    // Shapes
    for (final s in shapes) ...s,
    // Tracks
    for (final t in tracks) ...t,
    // Keyframes
    for (final kf in keyframes) ...kf,
    // Markers
    for (final m in markers) ...[m.$1.lo, m.$1.hi, _f32(m.$2), _f32(m.$3)],
    // Slots
    for (final s in rawSlots) ...[s.$1.lo, s.$1.hi, s.$2, s.$3],
    // Gradients
    for (final g in gradients) ...g,
    // Dashes
    for (final d in dashes) ...d,
    // Floats
    for (final f in floats) _f32(f),
  ];
  return Uint32List.fromList(out);
}

void main() {
  test('LottieHeader v2 parses all 20 header words & rejects v1', () {
    final words = buildFullV2AssetWords();
    final h = LottieHeader();
    expect(h.parse(words), isTrue);
    expect(h.markerCount, 4);
    expect(h.slotCount, 3);
    expect(h.gradientCount, 1);
    expect(h.dashCount, 2);

    final v1 = Uint32List.fromList(words);
    v1[1] = 1;
    expect(LottieHeader().parse(v1), isFalse);
  });

  test('LottiePlayback Once, scrub, and reduced motion idle at 0 Hz', () {
    final words = buildSolidAssetWords(100, 100, 60, 0, 30);
    final h = LottieHeader();
    expect(h.parse(words), isTrue);

    final pb = LottiePlayback();
    const once = LottieProps(
      assetId: 1,
      playing: true,
      loopMode: NvLottieLoopMode.once,
      fit: NvLottieFit.contain,
      flags: 0,
      speed: 1.0,
      progress: -1.0,
      startFrame: -1.0,
      endFrame: -1.0,
      reducedMotionFrame: -1.0,
      playSeq: 0,
    );
    expect(pb.wantsTick(once, h), isTrue);
    for (var i = 0; i < 40; i++) {
      pb.step(once, h, 1.0 / 60.0);
      if (!pb.active) break;
    }
    expect(pb.active, isFalse);
    expect(pb.wantsTick(once, h), isFalse);

    const rm = LottieProps(
      assetId: 1,
      playing: true,
      loopMode: NvLottieLoopMode.loop,
      fit: NvLottieFit.contain,
      flags: NvLottiePolicy.lottieFlagReducedMotion,
      speed: 1.0,
      progress: -1.0,
      startFrame: 0.0,
      endFrame: 30.0,
      reducedMotionFrame: 15.0,
      playSeq: 0,
    );
    expect(pb.wantsTick(rm, h), isFalse);
    pb.step(rm, h, 0.016);
    expect(pb.frame, closeTo(15.0, 1e-4));

    final eval = LottieEvaluator();
    eval.evaluateFrame(words, h, pb.frame);
    expect(eval.cmdCount, 1);
    expect(eval.cmdOp(0), LottieDrawOp.solidFill);
  });

  test('Named markers O(log M) unsigned 64-bit lookup and LottieProps.withMarker', () {
    final words = buildFullV2AssetWords();
    final h = LottieHeader()..parse(words);

    final idle = findMarkerByName(words, h, 'idle');
    expect(idle, isNotNull);
    expect(idle!.time, closeTo(0.0, 1e-4));
    expect(idle.duration, closeTo(20.0, 1e-4));
    expect(idle.endFrame, closeTo(20.0, 1e-4));

    final action = findMarkerByName(words, h, 'action');
    expect(action, isNotNull);
    expect(action!.time, closeTo(20.0, 1e-4));
    expect(action.endFrame, closeTo(60.0, 1e-4));

    // High-bit unsigned 64-bit comparison (must work identically on Dart VM & JS/WASM).
    final highBit = findMarker(words, h, 0xFFFFFFFF, 0x80000001);
    expect(highBit, isNotNull);
    expect(highBit!.time, closeTo(10.0, 1e-4));
    final midBit = findMarker(words, h, 0x00000001, 0x7FFFFFFF);
    expect(midBit, isNotNull);
    expect(midBit!.time, closeTo(5.0, 1e-4));

    expect(findMarkerByName(words, h, 'nonexistent'), isNull);

    // LottieAsset.marker & LottieProps.withMarker
    final bd = ByteData(words.length * 4);
    for (var i = 0; i < words.length; i++) {
      bd.setUint32(i * 4, words[i], Endian.little);
    }
    final asset = LottieAsset.decode(bd.buffer.asUint8List());
    final segProps = const LottieProps(progress: 0.5).withMarker(asset, 'action');
    expect(segProps.startFrame, closeTo(20.0, 1e-4));
    expect(segProps.endFrame, closeTo(60.0, 1e-4));
    final pb = LottiePlayback()..step(segProps, asset.header, 0.0);
    expect(pb.frame, closeTo(40.0, 1e-4));
  });

  test('NVLS v1 LottieSlotOverridesView validation, O(log N) lookup, and precedence', () {
    final slots = LottieSlotOverridesBuilder()
        .withColor('color.primary', 255, 64, 32, 128)
        .withScalar('style.solid', 50.0)
        .withScalar('style.outline.width', 10.0)
        .build();
    expect(slots.count, 3);
    final c = slots.getByName('color.primary');
    expect(c, isNotNull);
    expect(c!.kind, NvLottieFormatPolicy.lottieSlotColor);
    expect(c.v0, closeTo(1.0, 1e-3));
    expect(c.v3, closeTo(128.0 / 255.0, 1e-3));
    expect(slots.getByName('missing'), isNull);

    // Rejects unsorted keys.
    final badWords = Uint32List.fromList(slots.words);
    for (var i = 0; i < NvLottieFormatPolicy.lottieSlotsEntryWords; i++) {
      final a = NvLottieFormatPolicy.lottieSlotsHeaderWords + i;
      final b = a + NvLottieFormatPolicy.lottieSlotsEntryWords;
      final tmp = badWords[a];
      badWords[a] = badWords[b];
      badWords[b] = tmp;
    }
    expect(LottieSlotOverridesView.tryParse(badWords), isNull);

    // Evaluate precedence:
    // 1) Explicit slot beats primaryColor & defaultTrack & inline.
    final words = buildFullV2AssetWords(useDefaultTrackTest: true);
    final h = LottieHeader()..parse(words);
    final eval = LottieEvaluator();
    eval.evaluateFrame(
      words,
      h,
      30.0,
      slots: slots,
      primaryColor: _packRgba(0, 255, 0),
    );
    // Reverse painter's order on layer 2 shapes [Rect, Fill, Stroke] -> Stroke (0), Fill (1).
    expect(eval.cmdOp(0), LottieDrawOp.solidStroke);
    expect(eval.cmdOp(1), LottieDrawOp.solidFill);
    final fillArgb = eval.cmdArgb[1];
    expect((fillArgb >>> 16) & 0xFF, 255);
    expect((fillArgb >>> 8) & 0xFF, 64);
    expect(fillArgb & 0xFF, 32);
    // 50% opacity * (128/255) alpha * 255 ≈ 64
    expect(((fillArgb >>> 24) & 0xFF - 64).abs(), lessThanOrEqualTo(2));

    // 2) Fallback primaryColor applies to color.primary when slots is null.
    eval.evaluateFrame(words, h, 30.0, primaryColor: _packRgba(200, 100, 50));
    final fallbackArgb = eval.cmdArgb[1];
    expect((fallbackArgb >>> 16) & 0xFF, 200);
    expect((fallbackArgb >>> 8) & 0xFF, 100);
    expect(fallbackArgb & 0xFF, 50);

    // 3) Asset slot defaultTrack (blue: 0.1, 0.2, 0.9) applies when neither slots nor primaryColor.
    eval.evaluateFrame(words, h, 30.0);
    final defArgb = eval.cmdArgb[1];
    expect((defArgb >>> 16) & 0xFF, closeTo(0.1 * 255, 1));
    expect((defArgb >>> 8) & 0xFF, closeTo(0.2 * 255, 1));
    expect(defArgb & 0xFF, closeTo(0.9 * 255, 1));

    // 4) Inline track (black: 0, 0, 0) applies when defaultTrack == NONE.
    final wordsInline = buildFullV2AssetWords(useDefaultTrackTest: false);
    final hInline = LottieHeader()..parse(wordsInline);
    eval.evaluateFrame(wordsInline, hInline, 30.0);
    expect(eval.cmdArgb[1] & 0x00FFFFFF, 0x000000);
  });

  test('Gradients (keyframed radial + focal), dashes (even & odd), mattes, and RTL mirroring', () {
    final words = buildFullV2AssetWords(matteMode: NvLottieFormatPolicy.lottieMatteAlpha);
    final h = LottieHeader()..parse(words);
    final slots = LottieSlotOverridesBuilder()
        .withColor('color.primary', 255, 64, 32, 255)
        .withScalar('style.outline.width', 10.0)
        .build();

    final eval = LottieEvaluator();
    eval.evaluateFrame(words, h, 30.0, slots: slots, mirrorX: true);

    // Expected order (back-to-front):
    // Layer 2 (bottom): Stroke (0), Fill (1)
    // Layer 1 (matted): BeginMatteLayer (2), GradientFill (3), BeginMatteMask (4), Fill (5), EndMatteLayer (6)
    expect(eval.cmdCount, 7);
    expect(eval.cmdOp(0), LottieDrawOp.solidStroke);
    expect(eval.cmdOp(1), LottieDrawOp.solidFill);
    expect(eval.cmdOp(2), LottieDrawOp.matteBegin);
    expect(eval.cmdOp(3), LottieDrawOp.gradFill);
    expect(eval.cmdOp(4), LottieDrawOp.matteMask);
    expect(eval.cmdMatteInverted[4], 0);
    expect(eval.cmdOp(5), LottieDrawOp.solidFill);
    expect(eval.cmdOp(6), LottieDrawOp.matteEnd);

    // Mask layer (cmd 5) must have alpha 255 (parentOp = 1.0 even though layer 1 had 50% opacity!).
    expect((eval.cmdArgb[5] >>> 24) & 0xFF, 255);

    // Dashed stroke (cmd 0): width = 10, dashes = [8, 4], animated offset at frame 30 = 6.0.
    expect(eval.cmdStrokeWidth[0], closeTo(10.0, 1e-3));
    final ds = eval.cmdDashStart[0];
    final de = eval.cmdDashEnd[0];
    expect(de - ds, 2);
    expect(eval.dashFloats[ds], closeTo(8.0, 1e-3));
    expect(eval.dashFloats[ds + 1], closeTo(4.0, 1e-3));
    expect(eval.cmdDashOffset[0], closeTo(6.0, 1e-3));

    // Radial gradient geometry under mirrorX (w=120):
    // Local s=[0,0], e=[50,0], focal=[0,25]; layer pos=[60,60] -> comp s=[60,60], e=[110,60], f=[60,85]
    // Mirrored: s=[60,60], e=[10,60], f=[60,85]
    expect(eval.cmdGradKind[3], NvLottieFormatPolicy.lottieGradientRadial);
    final go = 3 * 6;
    expect(eval.cmdGradPts[go], closeTo(60.0, 1e-3));
    expect(eval.cmdGradPts[go + 1], closeTo(60.0, 1e-3));
    expect(eval.cmdGradPts[go + 2], closeTo(10.0, 1e-3));
    expect(eval.cmdGradPts[go + 3], closeTo(60.0, 1e-3));
    expect(eval.cmdGradPts[go + 4], closeTo(60.0, 1e-3));
    expect(eval.cmdGradPts[go + 5], closeTo(85.0, 1e-3));

    // Keyframed stops at frame 30 with layer 1 opacity 0.5:
    // Stop 0: r=128, g=128, b=0, a=1.0*0.5*255=128
    // Stop 1: a=0.75*0.5*255≈96
    final ss = eval.cmdStopStart[3];
    final se = eval.cmdStopEnd[3];
    expect(se - ss, 2);
    final s0 = eval.gradStopArgb[ss];
    final s1 = eval.gradStopArgb[ss + 1];
    expect(((s0 >>> 16) & 0xFF - 128).abs(), lessThanOrEqualTo(2));
    expect(((s0 >>> 8) & 0xFF - 128).abs(), lessThanOrEqualTo(2));
    expect(((s0 >>> 24) & 0xFF - 128).abs(), lessThanOrEqualTo(2));
    expect(((s1 >>> 24) & 0xFF - 96).abs(), lessThanOrEqualTo(2));

    // RTL mirroring flipped layer 2 rect center from x=30 to x=90.
    var sumX = 0.0;
    var pts = 0;
    for (var k = eval.cmdStart[1]; k < eval.cmdEnd[1]; k++) {
      final kind = eval.pathCmds.kinds[k];
      if (kind == lottieCmdMove || kind == lottieCmdLine) {
        sumX += eval.pathCmds.coords[k * 6];
        pts++;
      }
    }
    expect(sumX / pts, closeTo(90.0, 1e-2));

    // Inverted-alpha matte & odd dash duplication ([8.0] -> [8.0, 8.0]).
    final invWords = buildFullV2AssetWords(
      matteMode: NvLottieFormatPolicy.lottieMatteAlphaInverted,
      oddDash: true,
    );
    final invH = LottieHeader()..parse(invWords);
    eval.evaluateFrame(invWords, invH, 0.0);
    expect(eval.cmdOp(4), LottieDrawOp.matteMask);
    expect(eval.cmdMatteInverted[4], 1);
    final ods = eval.cmdDashStart[0];
    final ode = eval.cmdDashEnd[0];
    expect(ode - ods, 2);
    expect(eval.dashFloats[ods], closeTo(8.0, 1e-3));
    expect(eval.dashFloats[ods + 1], closeTo(8.0, 1e-3));
  });

  test('GradientStroke evaluates radial geometry, stops, and dashes', () {
    final floats = <double>[
      50.0, 50.0, // track 0: pos
      60.0, 60.0, // track 1: size
      0.0, 0.0, // track 2: grad start
      30.0, 0.0, // track 3: grad end
      6.0, // track 4: stroke width
      2.0, // track 5: dash offset
      5.0, // track 6: dash length (odd -> duplicated to [5, 5])
      // gradient 0 static stops (2 * 5 floats)
      0.0, 1.0, 0.0, 0.0, 1.0,
      1.0, 0.0, 1.0, 0.0, 0.5,
    ];
    final words = Uint32List.fromList(<int>[
      NvLottieFormatPolicy.lottieAssetMagic,
      NvLottieFormatPolicy.lottieAssetVersion,
      0x99990001, 0,
      _f32(100.0), _f32(100.0), _f32(60.0), _f32(0.0), _f32(60.0),
      1, 2, 7, 0, 0, floats.length, 1, 0, 0, 1, 1,
      0, 1,
      NvLottieFormatPolicy.lottieLayerShape, _none, _f32(0.0), _f32(60.0), _f32(0.0),
      _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32(1.0), 0, 0, _none,
      NvLottieFormatPolicy.lottieShapeRect, 0, 1, _none, _none, _none, _none, _none, 0, 0, 0, 0,
      NvLottieFormatPolicy.lottieShapeGradientStroke,
      2, 3, _none, 4, 5, _none, _none,
      0, 0, (40 << 8) | (1 << 4) | 1, (1 << 8) | 2, // dash_count=1, radial bit=2
      2, 0, 0, _none,
      2, 2, 0, _none,
      2, 4, 0, _none,
      2, 6, 0, _none,
      1, 8, 0, _none,
      1, 9, 0, _none,
      1, 10, 0, _none,
      2, 11, 0, 0, // gradient 0: 2 static stops at float 11
      NvLottieFormatPolicy.lottieDashLength, 6,
      for (final f in floats) _f32(f),
    ]);
    final h = LottieHeader();
    expect(h.parse(words), isTrue);
    final eval = LottieEvaluator()..evaluateFrame(words, h, 0.0);
    expect(eval.cmdCount, 1);
    expect(eval.cmdOp(0), LottieDrawOp.gradStroke);
    expect(eval.cmdGradKind[0], NvLottieFormatPolicy.lottieGradientRadial);
    expect(eval.cmdStrokeWidth[0], closeTo(6.0, 1e-3));
    expect(eval.cmdDashEnd[0] - eval.cmdDashStart[0], 2);
    expect(eval.dashFloats[eval.cmdDashStart[0]], closeTo(5.0, 1e-3));
    expect(eval.dashFloats[eval.cmdDashStart[0] + 1], closeTo(5.0, 1e-3));
    expect(eval.cmdDashOffset[0], closeTo(2.0, 1e-3));
    expect(eval.cmdStopEnd[0] - eval.cmdStopStart[0], 2);
    expect((eval.gradStopArgb[eval.cmdStopStart[0] + 1] >>> 24) & 0xFF, inInclusiveRange(126, 129));
  });

  test('P0-1: malformed GROUP_START childCount and missing GROUP_END never read out of bounds', () {
    Uint32List buildBadGroupAsset({required int childCount, required int tailKind}) {
      final floats = <double>[50.0, 50.0, 40.0, 40.0, 1.0, 0.0, 0.0];
      return Uint32List.fromList(<int>[
        NvLottieFormatPolicy.lottieAssetMagic,
        NvLottieFormatPolicy.lottieAssetVersion,
        0xBAD00001, 0,
        _f32(100.0), _f32(100.0), _f32(60.0), _f32(0.0), _f32(60.0),
        1, 4, 3, 0, 0, floats.length, 1, 0, 0, 0, 0,
        0, 1,
        NvLottieFormatPolicy.lottieLayerShape, _none, _f32(0.0), _f32(60.0), _f32(0.0),
        _none, _none, _none, _none, _none, 0, 4, 0, 0, _f32(1.0), 0, 0, _none,
        NvLottieFormatPolicy.lottieShapeGroupStart, _none, _none, _none, _none, _none, _none, _none, childCount, 0, 0, 0,
        NvLottieFormatPolicy.lottieShapeRect, 0, 1, _none, _none, _none, _none, _none, 0, 0, 0, 0,
        NvLottieFormatPolicy.lottieShapeFill, 2, _none, _none, _none, _none, _none, _none, 0, 0, 1, 0,
        tailKind, _none, _none, _none, _none, _none, _none, _none, 0, 0, 0, 0,
        2, 0, 0, _none,
        2, 2, 0, _none,
        3, 4, 0, _none,
        for (final f in floats) _f32(f),
      ]);
    }

    final eval = LottieEvaluator();
    for (final words in [
      buildBadGroupAsset(childCount: 99, tailKind: NvLottieFormatPolicy.lottieShapeGroupEnd),
      buildBadGroupAsset(childCount: 0xFFFFFFFF, tailKind: NvLottieFormatPolicy.lottieShapeGroupEnd),
      buildBadGroupAsset(childCount: 3, tailKind: NvLottieFormatPolicy.lottieShapeGroupEnd),
      buildBadGroupAsset(childCount: 2, tailKind: NvLottieFormatPolicy.lottieShapeRect),
    ]) {
      final h = LottieHeader();
      expect(h.parse(words), isTrue);
      eval.evaluateFrame(words, h, 0.0);
      expect(eval.cmdCount, 0);
    }
  });

  test('P1-6: NVLS slot kind mismatches are ignored and only color/vec4 supply alpha', () {
    final words = buildFullV2AssetWords(useDefaultTrackTest: true);
    final h = LottieHeader()..parse(words);
    final eval = LottieEvaluator();

    // Passing scalar for color.primary and color for style.outline.width must be ignored.
    final mismatched = LottieSlotOverridesBuilder()
        .withScalar('color.primary', 0.5)
        .withColor('style.outline.width', 255, 0, 0, 255)
        .build();
    eval.evaluateFrame(words, h, 30.0, slots: mismatched);
    // color.primary falls back to defaultTrack blue (0.1, 0.2, 0.9), alpha 255.
    final argb = eval.cmdArgb[1];
    expect((argb >>> 24) & 0xFF, 255);
    expect((argb >>> 16) & 0xFF, closeTo(0.1 * 255, 1));
    expect((argb >>> 8) & 0xFF, closeTo(0.2 * 255, 1));
    expect(argb & 0xFF, closeTo(0.9 * 255, 1));
    // style.outline.width falls back to 4.0 (not 1.0 from color r channel).
    expect(eval.cmdStrokeWidth[0], closeTo(4.0, 1e-3));

    // Vec4 override on color.primary supplies alpha properly.
    final vec4Color = LottieSlotOverridesBuilder()
        .withVec4('color.primary', 1.0, 0.0, 0.5, 0.5)
        .build();
    eval.evaluateFrame(words, h, 30.0, slots: vec4Color);
    final v4Argb = eval.cmdArgb[1];
    expect(((v4Argb >>> 24) & 0xFF - 128).abs(), lessThanOrEqualTo(2));
    expect((v4Argb >>> 16) & 0xFF, 255);
    expect(v4Argb & 0xFF, inInclusiveRange(126, 129));
  });

  test('P1-7: non-uniform scale clamps post-transform radial gradient focal inside 0.99 * radius', () {
    final floats = <double>[
      60.0, 60.0, // track 0: layer pos
      20.0, 200.0, // track 1: non-uniform scale (0.2x X, 2.0x Y)
      0.0, 0.0, // track 2: rect pos / grad start
      100.0, 100.0, // track 3: rect size
      50.0, 0.0, // track 4: grad end (local radius 50 -> scaled radius 10 along X)
      50.0, // track 5: hl_len = 50%
      90.0, // track 6: hl_angle = 90 deg -> local focal (0, 25) -> scaled (0, 50) > radius 10!
      0.0, 1.0, 0.0, 0.0, 1.0,
      1.0, 0.0, 0.0, 1.0, 1.0,
    ];
    final words = Uint32List.fromList(<int>[
      NvLottieFormatPolicy.lottieAssetMagic,
      NvLottieFormatPolicy.lottieAssetVersion,
      0xF0CA1001, 0,
      _f32(120.0), _f32(120.0), _f32(60.0), _f32(0.0), _f32(60.0),
      1, 2, 7, 0, 0, floats.length, 1, 0, 0, 1, 0,
      0, 1,
      NvLottieFormatPolicy.lottieLayerShape, _none, _f32(0.0), _f32(60.0), _f32(0.0),
      _none, 0, 1, _none, _none, 0, 2, 0, 0, _f32(1.0), 0, 0, _none,
      NvLottieFormatPolicy.lottieShapeRect, 2, 3, _none, _none, _none, _none, _none, 0, 0, 0, 0,
      NvLottieFormatPolicy.lottieShapeGradientFill, 2, 4, _none, 5, 6, _none, _none,
      0, NvLottieFormatPolicy.lottieGradientRadial, 1, 0,
      2, 0, 0, _none,
      2, 2, 0, _none,
      2, 4, 0, _none,
      2, 6, 0, _none,
      2, 8, 0, _none,
      1, 10, 0, _none,
      1, 11, 0, _none,
      2, 12, 0, 0,
      for (final f in floats) _f32(f),
    ]);
    final h = LottieHeader();
    expect(h.parse(words), isTrue);
    final eval = LottieEvaluator()..evaluateFrame(words, h, 0.0);
    expect(eval.cmdCount, 1);
    final sx = eval.cmdGradPts[0], sy = eval.cmdGradPts[1];
    final ex = eval.cmdGradPts[2], ey = eval.cmdGradPts[3];
    final fx = eval.cmdGradPts[4], fy = eval.cmdGradPts[5];
    final rad = ((ex - sx) * (ex - sx) + (ey - sy) * (ey - sy));
    final fDistSq = ((fx - sx) * (fx - sx) + (fy - sy) * (fy - sy));
    expect(rad, closeTo(100.0, 1e-3)); // radius == 10.0
    expect(fDistSq, lessThanOrEqualTo(rad * 0.99 * 0.99 + 1e-4));
    expect(fy - sy, closeTo(9.9, 1e-3));
  });

  test('P1-9: explicit reducedMotionFrame clamps to [inFrame, outFrame], not [segStart, segEnd]', () {
    final words = buildSolidAssetWords(100, 100, 60, 0, 60);
    final h = LottieHeader()..parse(words);
    final pb = LottiePlayback();
    const props = LottieProps(
      playing: true,
      flags: NvLottiePolicy.lottieFlagReducedMotion,
      startFrame: 20.0,
      endFrame: 40.0,
      reducedMotionFrame: 55.0,
    );
    pb.step(props, h, 0.016);
    expect(pb.frame, closeTo(55.0, 1e-4));

    const overProps = LottieProps(
      playing: true,
      flags: NvLottiePolicy.lottieFlagReducedMotion,
      startFrame: 20.0,
      endFrame: 40.0,
      reducedMotionFrame: 999.0,
    );
    pb.step(overProps, h, 0.016);
    expect(pb.frame, closeTo(60.0, 1e-4));
  });
}

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart' show TableReader;

import 'nv_lottie_format_policy.generated.dart';
import 'nv_lottie_policy.generated.dart';
import 'nv_lottie_tables.generated.dart';

/// Decoded `nv.lottie` table row or standalone playback configuration using single-source
/// generated field specs & policy.
final class LottieProps {
  const LottieProps({
    this.assetId = 0,
    this.playing = true,
    this.loopMode = NvLottieLoopMode.loop,
    this.fit = NvLottieFit.contain,
    this.flags = 0,
    this.speed = 1.0,
    this.progress = -1.0,
    this.startFrame = -1.0,
    this.endFrame = -1.0,
    this.reducedMotionFrame = -1.0,
    this.playSeq = 0,
  });

  final int assetId;
  final bool playing;
  final int loopMode;
  final int fit;
  final int flags;
  final double speed;
  final double progress;
  final double startFrame;
  final double endFrame;
  final double reducedMotionFrame;
  final int playSeq;

  bool get isReducedMotion => (flags & NvLottiePolicy.lottieFlagReducedMotion) != 0;
  bool get hasScrub => progress.isFinite && progress >= 0.0;

  factory LottieProps.decode(TableReader table, int row) {
    final speedRaw = table.f32(row, LottieTable.speed);
    final progRaw = table.f32(row, LottieTable.progress);
    final startRaw = table.f32(row, LottieTable.startFrame);
    final endRaw = table.f32(row, LottieTable.endFrame);
    final rmRaw = table.f32(row, LottieTable.reducedMotionFrame);
    return LottieProps(
      assetId: table.resource(row, LottieTable.asset),
      playing: table.boolean(row, LottieTable.playing),
      loopMode: table.enumValue(row, LottieTable.loopMode),
      fit: table.enumValue(row, LottieTable.fit),
      flags: table.u32(row, LottieTable.lottieFlags),
      speed: speedRaw.isFinite ? speedRaw.clamp(-16.0, 16.0) : 1.0,
      progress: progRaw.isFinite ? progRaw : -1.0,
      startFrame: startRaw.isFinite ? startRaw : -1.0,
      endFrame: endRaw.isFinite ? endRaw : -1.0,
      reducedMotionFrame: rmRaw.isFinite ? rmRaw : -1.0,
      playSeq: table.u32(row, LottieTable.playSeq),
    );
  }
}

/// Validated flat `nv.res.lottie` asset: decoded little-endian word slab and header metadata.
final class LottieAsset {
  LottieAsset._(this.words, this.header);

  /// Decodes and validates canonical little-endian `nv.res.lottie` bytes.
  ///
  /// Returns `null` if [bytes] is malformed or fails header validation.
  static LottieAsset? tryDecode(Uint8List bytes) {
    final words = LottieHeader.decodeWords(bytes);
    if (words == null) return null;
    final header = LottieHeader();
    if (!header.parse(words)) return null;
    return LottieAsset._(words, header);
  }

  /// Decodes and validates canonical little-endian `nv.res.lottie` bytes, throwing a
  /// [FormatException] when invalid.
  factory LottieAsset.decode(Uint8List bytes) {
    final asset = tryDecode(bytes);
    if (asset == null) {
      throw const FormatException('Invalid nv.res.lottie asset bytes');
    }
    return asset;
  }

  final Uint32List words;
  final LottieHeader header;

  int get hashLo => header.hashLo;
  int get hashHi => header.hashHi;
  double get width => header.width;
  double get height => header.height;
  double get fps => header.fps;
  double get inFrame => header.inFrame;
  double get outFrame => header.outFrame;
  double get durationSecs =>
      header.fps > 0.0 ? (header.outFrame - header.inFrame) / header.fps : 0.0;
  int get layerCount => header.layerCount;
  int get shapeCount => header.shapeCount;
  int get compCount => header.compCount;
  int get wordCount => words.length;
}

/// Decoded header metadata of a validated flat `nv.res.lottie` word slab.
final class LottieHeader {
  int hashLo = 0;
  int hashHi = 0;
  double width = 0.0;
  double height = 0.0;
  double fps = 60.0;
  double inFrame = 0.0;
  double outFrame = 0.0;
  int layerCount = 0;
  int shapeCount = 0;
  int trackCount = 0;
  int keyframeCount = 0;
  int pathKfCount = 0;
  int floatCount = 0;
  int compCount = 0;
  int offComps = 0;
  int offLayers = 0;
  int offShapes = 0;
  int offTracks = 0;
  int offKeyframes = 0;
  int offPathKfs = 0;
  int offFloats = 0;

  static final ByteData _scratchF32 = ByteData(4);

  static double bitsToF32(int word) {
    _scratchF32.setUint32(0, word & 0xFFFFFFFF, Endian.little);
    return _scratchF32.getFloat32(0, Endian.little);
  }

  static Uint32List? decodeWords(Uint8List bytes) {
    if (bytes.length < NvLottieFormatPolicy.lottieHeaderWords * 4 || (bytes.length & 3) != 0) {
      return null;
    }
    final bd = ByteData.sublistView(bytes);
    final count = bytes.length >>> 2;
    final words = Uint32List(count);
    for (var i = 0; i < count; i++) {
      words[i] = bd.getUint32(i * 4, Endian.little);
    }
    return words;
  }

  bool parse(Uint32List words) {
    if (words.length < NvLottieFormatPolicy.lottieHeaderWords) return false;
    if (words[0] != NvLottieFormatPolicy.lottieAssetMagic ||
        words[1] != NvLottieFormatPolicy.lottieAssetVersion) {
      return false;
    }
    hashLo = words[2];
    hashHi = words[3];
    width = bitsToF32(words[4]);
    height = bitsToF32(words[5]);
    fps = bitsToF32(words[6]);
    inFrame = bitsToF32(words[7]);
    outFrame = bitsToF32(words[8]);
    if (!width.isFinite ||
        !height.isFinite ||
        width <= 0.0 ||
        height <= 0.0 ||
        !fps.isFinite ||
        fps <= 0.0 ||
        !inFrame.isFinite ||
        !outFrame.isFinite ||
        outFrame < inFrame) {
      return false;
    }
    layerCount = words[9];
    shapeCount = words[10];
    trackCount = words[11];
    keyframeCount = words[12];
    pathKfCount = words[13];
    floatCount = words[14];
    compCount = words[15];
    if (compCount <= 0 ||
        layerCount > NvLottieFormatPolicy.lottieMaxLayers ||
        shapeCount > NvLottieFormatPolicy.lottieMaxShapes) {
      return false;
    }
    offComps = NvLottieFormatPolicy.lottieHeaderWords;
    offLayers = offComps + compCount * NvLottieFormatPolicy.lottieCompWords;
    offShapes = offLayers + layerCount * NvLottieFormatPolicy.lottieLayerWords;
    offTracks = offShapes + shapeCount * NvLottieFormatPolicy.lottieShapeWords;
    offKeyframes = offTracks + trackCount * NvLottieFormatPolicy.lottieTrackWords;
    offPathKfs = offKeyframes + keyframeCount * NvLottieFormatPolicy.lottieKeyframeWords;
    offFloats = offPathKfs + pathKfCount * NvLottieFormatPolicy.lottiePathKfWords;
    return offFloats + floatCount == words.length;
  }
}

/// Zero-alloc playback state machine for one `nv.lottie` node.
final class LottiePlayback {
  double frame = 0.0;
  bool active = false;
  bool justCompleted = false;
  double _pingDir = 1.0;
  bool _initialized = false;
  bool _completed = false;
  int _lastPlaySeq = 0;
  int _lastHashLo = 0;
  int _lastHashHi = 0;

  static double _clamp(double v, double lo, double hi) => v < lo ? lo : (v > hi ? hi : v);
  static double posMod(double x, double m) {
    final r = x % m;
    return r < 0.0 ? (r + m) : r;
  }

  bool wantsTick(LottieProps p, LottieHeader h, {bool forceReducedMotion = false}) {
    if (forceReducedMotion || p.isReducedMotion || p.hasScrub || !p.playing || p.speed == 0.0) {
      return false;
    }
    final lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
    final hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
    final s = p.startFrame >= 0.0 ? _clamp(p.startFrame, lo, hi) : lo;
    final e = p.endFrame >= 0.0 ? _clamp(p.endFrame, lo, hi) : hi;
    if ((e - s).abs() <= 1e-4) return false;
    if (p.loopMode == NvLottieLoopMode.once &&
        _initialized &&
        _completed &&
        _lastPlaySeq == p.playSeq &&
        _lastHashLo == h.hashLo &&
        _lastHashHi == h.hashHi) {
      return false;
    }
    return true;
  }

  void step(LottieProps p, LottieHeader h, double dtSec, {bool forceReducedMotion = false}) {
    justCompleted = false;
    final lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
    final hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
    final rs = p.startFrame >= 0.0 ? _clamp(p.startFrame, lo, hi) : lo;
    final re = p.endFrame >= 0.0 ? _clamp(p.endFrame, lo, hi) : hi;
    final segS = rs < re ? rs : re;
    final segE = rs > re ? rs : re;
    final span = segE > segS ? (segE - segS) : 0.0;

    if (!_initialized ||
        _lastHashLo != h.hashLo ||
        _lastHashHi != h.hashHi ||
        _lastPlaySeq != p.playSeq) {
      _initialized = true;
      _lastHashLo = h.hashLo;
      _lastHashHi = h.hashHi;
      _lastPlaySeq = p.playSeq;
      _completed = false;
      _pingDir = 1.0;
      frame = p.speed < 0.0 ? segE : segS;
    }

    if (forceReducedMotion || p.isReducedMotion) {
      frame = p.reducedMotionFrame >= 0.0 ? _clamp(p.reducedMotionFrame, segS, segE) : segS;
      active = false;
      return;
    }

    if (p.hasScrub) {
      frame = segS + _clamp(p.progress, 0.0, 1.0) * span;
      _completed = false;
      active = false;
      return;
    }

    frame = _clamp(frame, segS, segE);
    if (!p.playing || p.speed == 0.0 || span <= 1e-4) {
      active = false;
      return;
    }
    if (p.loopMode == NvLottieLoopMode.once && _completed) {
      active = false;
      return;
    }

    final maxDt = NvLottieFormatPolicy.lottieMaxDtMs * 0.001;
    final dt = (dtSec.isFinite && dtSec > 0.0) ? (dtSec < maxDt ? dtSec : maxDt) : 0.0;
    final dir = p.loopMode == NvLottieLoopMode.pingPong ? _pingDir : 1.0;
    var next = frame + dt * h.fps * p.speed * dir;

    if (p.loopMode == NvLottieLoopMode.once) {
      if (p.speed > 0.0 && next >= segE) {
        next = segE;
        _completed = true;
        justCompleted = true;
      } else if (p.speed < 0.0 && next <= segS) {
        next = segS;
        _completed = true;
        justCompleted = true;
      }
    } else if (p.loopMode == NvLottieLoopMode.loop) {
      _completed = false;
      next = segS + posMod(next - segS, span);
    } else {
      _completed = false;
      final period = span * 2.0;
      var rel = next - segS;
      if (rel > span || rel < 0.0) {
        final phase = posMod(rel, period);
        if (phase > span) {
          rel = period - phase;
          _pingDir = -_pingDir;
        } else {
          rel = phase;
          if (next < segS) _pingDir = -_pingDir;
        }
      }
      next = segS + _clamp(rel, 0.0, span);
    }
    frame = _clamp(next, segS, segE);
    active = !(p.loopMode == NvLottieLoopMode.once && _completed);
  }
}

/// Reader of the lowered stage chain in `nv.res.filter_list` resources (`Visual.filter` /
/// `Visual.backdropFilter`). The color matrices are computed in Rust (`nativeview_tables::filter`);
/// hosts map the three primitive stages ([nvFilterStageBlur], [nvFilterStageMatrix],
/// [nvFilterStageDropShadow]) onto their graphics API and never re-derive a matrix.
library;

import 'dart:typed_data';

import '../generated/nv_abi_const.generated.dart';

/// Zero-copy view over the stages of a validated `nv.res.filter_list` payload.
final class NvFilterStagesView {
  NvFilterStagesView._(this._data, this._offset, this.length, this.materialHint);

  final ByteData _data;
  final int _offset;

  /// Number of stages.
  final int length;

  /// Native blur material hint (`nvBlurMaterial*`).
  final int materialHint;

  bool get isEmpty => length == 0;

  /// Decodes [bytes]; `null` when malformed (alignment, counts, offset, kinds, non-finite values).
  static NvFilterStagesView? tryDecode(Uint8List bytes) {
    if ((bytes.length & 3) != 0 || bytes.length < nvFilterHeaderWords * 4) return null;
    final data = ByteData.sublistView(bytes);
    final words = bytes.length ~/ 4;
    final count = data.getUint32(4, Endian.little);
    final offset = data.getUint32(8, Endian.little);
    final materialHint = data.getUint32(12, Endian.little);
    if (count > nvFilterMaxStages || offset < nvFilterHeaderWords || materialHint > nvBlurMaterialMax || offset + count * nvFilterStageWords != words) {
      return null;
    }
    for (var i = 0; i < count; i++) {
      final at = (offset + i * nvFilterStageWords) * 4;
      final kind = data.getUint32(at, Endian.little);
      if (kind < nvFilterStageBlur || kind > nvFilterStageDirectionalBlur) return null;
      for (var k = 0; k < 20; k++) {
        if (!data.getFloat32(at + 4 + k * 4, Endian.little).isFinite) return null;
      }
    }
    return NvFilterStagesView._(data, offset, count, materialHint);
  }

  int _at(int i) => (_offset + i * nvFilterStageWords) * 4;

  /// `nvFilterStage*` kind of stage [i].
  int kind(int i) => _data.getUint32(_at(i), Endian.little);

  /// Parameter [k] (`0..20`) of stage [i].
  double f(int i, int k) => _data.getFloat32(_at(i) + 4 + k * 4, Endian.little);

  /// Straight drop-shadow color of stage [i] (`r | g << 8 | b << 16 | a << 24`).
  int rgba(int i) => _data.getUint32(_at(i) + 84, Endian.little);

  /// The 4x5 matrix of a matrix stage with the bias column in `0..255` (Flutter's
  /// `ColorFilter.matrix` convention).
  List<double> colorMatrix255(int i) => List<double>.generate(20, (k) => k % 5 == 4 ? f(i, k) * 255.0 : f(i, k));
}

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_native_component_dart/nativeview_native_component_dart.dart';

/// Encodes a `RatingCard` `NvBinValue` props map wrapped in the 4-byte-aligned `FlatResource` wire
/// frame (`[u32 byte_len, payload, 0-pad to 4 B]`).
Uint8List encodeRatingCardPropsWords({
  required String title,
  required int rating,
  int maxRating = 5,
  required bool interactive,
  required String variant,
  required int accentColor,
  required double highlightOpacity,
}) {
  final w = BinWriter();
  final m = w.beginMap(7);
  w
    ..writeMapKey('title')
    ..writeStr(title)
    ..writeMapKey('rating')
    ..writeI64(rating)
    ..writeMapKey('maxRating')
    ..writeI64(maxRating)
    ..writeMapKey('interactive')
    ..writeBool(interactive)
    ..writeMapKey('variant')
    ..writeStr(variant)
    ..writeMapKey('accentColor')
    ..writeI64(accentColor)
    ..writeMapKey('highlightOpacity')
    ..writeF64(highlightOpacity)
    ..end(m);
  return nvNativeComponentEncodePropsWords(w.toBytes());
}

/// Decodes a `RatingCard` `NvBinValue` props map into a canonical summary including `accentColor`
/// and `highlightOpacity`.
String decodeRatingCardSummary(Uint8List bytes) {
  var title = 'RatingCard';
  var rating = 3;
  var maxRating = 5;
  var interactive = true;
  var variant = 'detailed';
  var accentColor = 0xFF0B9EF5;
  var highlightOpacity = 1.0;
  if (bytes.isNotEmpty) {
    final r = BinReader(bytes);
    r.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        switch (r.readMapKey()) {
          case 'title':
            title = r.readStr();
          case 'rating':
            rating = r.readI64();
          case 'maxRating':
            maxRating = r.readI64();
          case 'interactive':
            interactive = r.readBool();
          case 'variant':
            variant = r.readStr();
          case 'accentColor':
            accentColor = r.readI64() & 0xFFFFFFFF;
          case 'highlightOpacity':
            highlightOpacity = r.readF64();
          default:
            r.skipValue();
        }
      }
    });
  }
  final accentHex = accentColor.toRadixString(16).padLeft(8, '0');
  final opacityStr = highlightOpacity.toStringAsFixed(2);
  return '$title [$rating/$maxRating] $variant ${interactive ? 'interactive' : 'readonly'} accent=$accentHex opacity=$opacityStr';
}

/// Encodes a typed `onRate` event payload map.
Uint8List encodeRatingCardRateEvent(int rating, int previousRating, String source) {
  final w = BinWriter();
  final m = w.beginMap(3);
  w
    ..writeMapKey('rating')
    ..writeI64(rating)
    ..writeMapKey('previousRating')
    ..writeI64(previousRating)
    ..writeMapKey('source')
    ..writeStr(source)
    ..end(m);
  return w.toBytes();
}

/// Decodes a typed `onRate` event payload map into `{rating, previousRating, source}`.
Map<String, Object> decodeRatingCardRateEvent(Uint8List bytes) {
  final r = BinReader(bytes);
  final fields = <String, Object>{};
  r.readMapScope((count) {
    for (var i = 0; i < count; i++) {
      final key = r.readMapKey();
      fields[key] = key == 'source' ? r.readStr() : r.readI64();
    }
  });
  return fields;
}

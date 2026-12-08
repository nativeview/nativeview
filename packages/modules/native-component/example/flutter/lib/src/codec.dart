/// `NvBinValue` props and custom event codecs for the shared `RatingCard` spec
/// (`../specs/RatingCardNativeComponent.ts`) and secondary banner node.
///
/// Uses `BinWriter` / `BinReader` from `nativeview_host` and `nvNativeComponentEncodePropsWords`
/// from `nativeview_native_component_dart` so wire framing stays single-sourced.
library;

import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_native_component_dart/nativeview_native_component_dart.dart';

/// Packed engine RGBA word for default Amber (`rgb(245, 158, 11)`).
const int kDefaultAccentRgba = 0xFF0B9EF5;

/// Decoded props for `RatingCard` matching `specs/RatingCardNativeComponent.ts`.
final class RatingCardProps {
  const RatingCardProps({
    this.title = 'RatingCard',
    this.rating = 3,
    this.maxRating = 5,
    this.interactive = true,
    this.variant = 'detailed',
    this.accentColor = kDefaultAccentRgba,
    this.highlightOpacity = 1.0,
  });

  final String title;
  final int rating;
  final int maxRating;
  final bool interactive;
  final String variant;
  final int accentColor;
  final double highlightOpacity;

  bool get isCompact => variant == 'compact';

  @override
  bool operator ==(Object other) =>
      other is RatingCardProps &&
      other.title == title &&
      other.rating == rating &&
      other.maxRating == maxRating &&
      other.interactive == interactive &&
      other.variant == variant &&
      other.accentColor == accentColor &&
      other.highlightOpacity == highlightOpacity;

  @override
  int get hashCode =>
      Object.hash(title, rating, maxRating, interactive, variant, accentColor, highlightOpacity);
}

/// Decoded payload for `RatingCard`'s `onRate` custom event.
final class RatingCardRateEvent {
  const RatingCardRateEvent({
    required this.rating,
    required this.previousRating,
    required this.source,
  });

  final int rating;
  final int previousRating;
  final String source;
}

/// Encodes [props] as an `NvBinValue` map wrapped in the 4-byte-aligned `FlatResource` wire frame.
Uint8List encodeRatingCardPropsWords(RatingCardProps props) {
  final w = BinWriter();
  final m = w.beginMap(7);
  w
    ..writeMapKey('title')
    ..writeStr(props.title)
    ..writeMapKey('rating')
    ..writeI64(props.rating)
    ..writeMapKey('maxRating')
    ..writeI64(props.maxRating)
    ..writeMapKey('interactive')
    ..writeBool(props.interactive)
    ..writeMapKey('variant')
    ..writeStr(props.variant)
    ..writeMapKey('accentColor')
    ..writeI64(props.accentColor)
    ..writeMapKey('highlightOpacity')
    ..writeF64(props.highlightOpacity)
    ..end(m);
  return nvNativeComponentEncodePropsWords(w.toBytes());
}

/// Decodes raw `NvBinValue` map [bytes] handed to a Flutter `NvNativeComponentBuilder` into
/// [RatingCardProps], falling back to spec defaults for omitted fields.
RatingCardProps decodeRatingCardProps(Uint8List bytes) {
  var title = 'RatingCard';
  var rating = 3;
  var maxRating = 5;
  var interactive = true;
  var variant = 'detailed';
  var accentColor = kDefaultAccentRgba;
  var highlightOpacity = 1.0;

  if (bytes.isNotEmpty) {
    final r = BinReader(bytes);
    r.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        switch (r.readMapKey()) {
          case 'title':
            title = r.readStr();
          case 'rating':
            rating = r.readI64().clamp(0, 20);
          case 'maxRating':
            maxRating = r.readI64().clamp(1, 20);
          case 'interactive':
            interactive = r.readBool();
          case 'variant':
            variant = r.readStr();
          case 'accentColor':
            accentColor = r.readI64() & 0xFFFFFFFF;
          case 'highlightOpacity':
            final v = r.readF64();
            if (v.isFinite) {
              highlightOpacity = v.clamp(0.15, 1.0);
            }
          default:
            r.skipValue();
        }
      }
    });
  }

  return RatingCardProps(
    title: title,
    rating: rating.clamp(0, maxRating),
    maxRating: maxRating,
    interactive: interactive,
    variant: variant,
    accentColor: accentColor,
    highlightOpacity: highlightOpacity,
  );
}

/// Encodes a `RatingCard` `onRate` event payload map (`{rating, previousRating, source}`).
Uint8List encodeRatingCardRateEvent({
  required int rating,
  required int previousRating,
  required String source,
}) {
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

/// Decodes a `RatingCard` `onRate` event payload map from [bytes].
RatingCardRateEvent decodeRatingCardRateEvent(Uint8List bytes) {
  var rating = 0;
  var previousRating = 0;
  var source = 'unknown';

  if (bytes.isNotEmpty) {
    final r = BinReader(bytes);
    r.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        switch (r.readMapKey()) {
          case 'rating':
            rating = r.readI64();
          case 'previousRating':
            previousRating = r.readI64();
          case 'source':
            source = r.readStr();
          default:
            r.skipValue();
        }
      }
    });
  }

  return RatingCardRateEvent(
    rating: rating,
    previousRating: previousRating,
    source: source,
  );
}

/// Encodes props for the secondary banner node (`{reason, label}`) in `FlatResource` wire layout.
Uint8List encodeBannerPropsWords({
  required String reason,
  required String label,
}) {
  final w = BinWriter();
  final m = w.beginMap(2);
  w
    ..writeMapKey('reason')
    ..writeStr(reason)
    ..writeMapKey('label')
    ..writeStr(label)
    ..end(m);
  return nvNativeComponentEncodePropsWords(w.toBytes());
}

/// Decodes `{reason, label}` props for the secondary banner node.
({String reason, String label}) decodeBannerProps(Uint8List bytes) {
  var reason = 'fallback-demo';
  var label = 'Banner';
  if (bytes.isNotEmpty) {
    final r = BinReader(bytes);
    r.readMapScope((count) {
      for (var i = 0; i < count; i++) {
        switch (r.readMapKey()) {
          case 'reason':
            reason = r.readStr();
          case 'label':
            label = r.readStr();
          default:
            r.skipValue();
        }
      }
    });
  }
  return (reason: reason, label: label);
}

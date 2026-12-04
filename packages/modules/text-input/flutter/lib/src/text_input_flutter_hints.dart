/// Flutter text-input hint mapping (`TextInputType`, `TextInputAction`, `TextCapitalization`,
/// `autofillHints`), grapheme-safe `maxLength` clamping, and inner-rect padding resolution
/// consuming generated `NveInputKind`, `NveInputMode`, and `NveAutofillHint` constants.
library;

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nve_flutter/nve_flutter.dart' hide NveAutofillHint, NveInputKind, NveInputMode, TextInputTable;
import 'package:nve_text_input_dart/nve_text_input_dart.dart';

/// Shared Flutter text-input hint mappers and geometry helpers (zero hand-copied discriminants).
abstract final class NveTextInputFlutterHints {
  /// Maps all 16 generated [NveAutofillHint] variants to Flutter [AutofillHints] (`null` for
  /// `off` or absent).
  static Iterable<String>? autofillHints(int? autofill) => switch (autofill) {
        null || NveAutofillHint.off => null,
        NveAutofillHint.name => const <String>[AutofillHints.name],
        NveAutofillHint.givenName => const <String>[AutofillHints.givenName],
        NveAutofillHint.familyName => const <String>[AutofillHints.familyName],
        NveAutofillHint.email => const <String>[AutofillHints.email],
        NveAutofillHint.username => const <String>[AutofillHints.username],
        NveAutofillHint.currentPassword => const <String>[AutofillHints.password],
        NveAutofillHint.newPassword => const <String>[AutofillHints.newPassword],
        NveAutofillHint.oneTimeCode => const <String>[AutofillHints.oneTimeCode],
        NveAutofillHint.tel => const <String>[AutofillHints.telephoneNumber],
        NveAutofillHint.streetAddress => const <String>[AutofillHints.streetAddressLine1],
        NveAutofillHint.postalCode => const <String>[AutofillHints.postalCode],
        NveAutofillHint.country => const <String>[AutofillHints.countryName],
        NveAutofillHint.ccNumber => const <String>[AutofillHints.creditCardNumber],
        NveAutofillHint.ccExp => const <String>[AutofillHints.creditCardExpirationDate],
        NveAutofillHint.ccCsc => const <String>[AutofillHints.creditCardSecurityCode],
        _ => null,
      };

  /// Resolves Flutter [TextInputType] from `inputMode` (preferred) with `inputKind` fallback,
  /// `secure`, and `multiline` (masked fields force single-line and return `visiblePassword` for
  /// non-numeric inputs).
  static TextInputType keyboardType({
    required bool secure,
    required bool multiline,
    required int inputKind,
    required int inputMode,
  }) {
    final mode = effectiveInputMode(inputMode, inputKind);
    final masked = isSecureInput(secure, inputKind);
    final effectiveMultiline = multiline && !masked;
    if (masked) {
      if (mode == NveInputMode.numeric || mode == NveInputMode.decimal || mode == NveInputMode.tel) {
        return TextInputType.numberWithOptions(decimal: mode == NveInputMode.decimal);
      }
      return TextInputType.visiblePassword;
    }
    if (effectiveMultiline) {
      return TextInputType.multiline;
    }
    return switch (mode) {
      NveInputMode.email => TextInputType.emailAddress,
      NveInputMode.tel => TextInputType.phone,
      NveInputMode.url => TextInputType.url,
      NveInputMode.numeric => TextInputType.number,
      NveInputMode.decimal => const TextInputType.numberWithOptions(decimal: true),
      _ => TextInputType.text,
    };
  }

  /// Resolves Flutter [TextInputAction] for `secure`, `multiline`, `inputKind`, and `inputMode`
  /// (masked fields suppress `multiline` newline action).
  static TextInputAction inputAction({
    required bool secure,
    required bool multiline,
    required int inputKind,
    required int inputMode,
  }) {
    final effectiveMultiline = multiline && !isSecureInput(secure, inputKind);
    if (effectiveMultiline) return TextInputAction.newline;
    final mode = effectiveInputMode(inputMode, inputKind);
    if (mode == NveInputMode.search || inputKind == NveInputKind.search) {
      return TextInputAction.search;
    }
    return TextInputAction.done;
  }

  /// Resolves Flutter [TextCapitalization] for `inputMode`, `inputKind`, `secure`, and `autofill`.
  static TextCapitalization capitalization({
    required bool secure,
    required int inputKind,
    required int inputMode,
    required int? autofill,
  }) {
    final mode = effectiveInputMode(inputMode, inputKind);
    final masked = isSecureInput(secure, inputKind);
    if (masked) return TextCapitalization.none;
    return switch (autofill) {
      NveAutofillHint.name ||
      NveAutofillHint.givenName ||
      NveAutofillHint.familyName ||
      NveAutofillHint.streetAddress ||
      NveAutofillHint.country =>
        TextCapitalization.words,
      NveAutofillHint.email ||
      NveAutofillHint.username ||
      NveAutofillHint.currentPassword ||
      NveAutofillHint.newPassword ||
      NveAutofillHint.oneTimeCode ||
      NveAutofillHint.tel ||
      NveAutofillHint.postalCode ||
      NveAutofillHint.ccNumber ||
      NveAutofillHint.ccExp ||
      NveAutofillHint.ccCsc =>
        TextCapitalization.none,
      _ => switch (mode) {
          NveInputMode.email ||
          NveInputMode.url ||
          NveInputMode.tel ||
          NveInputMode.numeric ||
          NveInputMode.decimal =>
            TextCapitalization.none,
          _ => TextCapitalization.sentences,
        },
    };
  }

  /// Whether autocorrect is enabled for this input configuration.
  static bool autocorrect({
    required bool secure,
    required int inputKind,
    required int inputMode,
    required int? autofill,
  }) {
    final mode = effectiveInputMode(inputMode, inputKind);
    if (isSecureInput(secure, inputKind)) return false;
    if (mode == NveInputMode.email ||
        mode == NveInputMode.url ||
        mode == NveInputMode.tel ||
        mode == NveInputMode.numeric ||
        mode == NveInputMode.decimal) {
      return false;
    }
    return switch (autofill) {
      NveAutofillHint.email ||
      NveAutofillHint.username ||
      NveAutofillHint.currentPassword ||
      NveAutofillHint.newPassword ||
      NveAutofillHint.oneTimeCode ||
      NveAutofillHint.postalCode ||
      NveAutofillHint.ccNumber ||
      NveAutofillHint.ccExp ||
      NveAutofillHint.ccCsc =>
        false,
      _ => true,
    };
  }

  /// Clamps [text] to at most [maxLength] Unicode grapheme clusters (`maxLength <= 0`: unlimited),
  /// never splitting surrogate pairs or ZWJ emoji sequences.
  static String clampGraphemes(String text, int maxLength) {
    if (maxLength <= 0 || text.length <= maxLength) return text;
    final chars = text.characters;
    if (chars.length <= maxLength) return text;
    return chars.take(maxLength).toString();
  }

  /// Repairs lone UTF-16 surrogates into U+FFFD so `EventBatch.encode` never throws.
  static String wellFormedUtf16(String text) {
    StringBuffer? out;
    final len = text.length;
    for (var i = 0; i < len; i++) {
      final cu = text.codeUnitAt(i);
      if (cu >= 0xD800 && cu <= 0xDBFF) {
        if (i + 1 < len) {
          final next = text.codeUnitAt(i + 1);
          if (next >= 0xDC00 && next <= 0xDFFF) {
            out?.writeCharCode(cu);
            out?.writeCharCode(next);
            i++;
            continue;
          }
        }
        out ??= StringBuffer(text.substring(0, i));
        out.writeCharCode(0xFFFD);
      } else if (cu >= 0xDC00 && cu <= 0xDFFF) {
        out ??= StringBuffer(text.substring(0, i));
        out.writeCharCode(0xFFFD);
      } else {
        out?.writeCharCode(cu);
      }
    }
    return out?.toString() ?? text;
  }

  /// Content insets of a text input: `Layout` point paddings, else vertically centered (matches
  /// the native backends' `compute_text_input_inner_rect`).
  static EdgeInsets innerPadding(NveSceneTree tree, int index, Rect rect, double fontSize) {
    final layout = tree.layout;
    final row = tree.s.rowOf(layout, index);
    double pad(FieldSpec f) {
      if (row < 0) return 0;
      final l = layout!.length(row, f);
      return l.unit == LengthUnit.points ? math.max(0.0, l.value) : 0.0;
    }

    final left = pad(LayoutTable.paddingLeft);
    final right = pad(LayoutTable.paddingRight);
    var top = pad(LayoutTable.paddingTop);
    final bottom = pad(LayoutTable.paddingBottom);
    if (top == 0 && bottom == 0 && rect.height > fontSize * 1.4) {
      top = math.max(0.0, (rect.height - fontSize * 1.35) / 2);
    }
    return EdgeInsets.fromLTRB(left, top, right, bottom);
  }

  /// Content box of a text input inside [rect].
  static Rect innerRect(NveSceneTree tree, int index, Rect rect, double fontSize) {
    final p = innerPadding(tree, index, rect, fontSize);
    return Rect.fromLTWH(
      rect.left + p.left,
      rect.top + p.top,
      math.max(1.0, rect.width - p.left - p.right),
      math.max(1.0, rect.height - p.top - p.bottom),
    );
  }
}

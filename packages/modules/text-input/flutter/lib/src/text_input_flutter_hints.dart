/// Flutter text-input hint mapping (`TextInputType`, `TextInputAction`, `TextCapitalization`,
/// `autofillHints`), grapheme-safe `maxLength` clamping, and inner-rect padding resolution
/// consuming generated `NvInputKind`, `NvInputMode`, and `NvAutofillHint` constants.
library;

import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_text_input_dart/nativeview_text_input_dart.dart';

/// Shared Flutter text-input hint mappers and geometry helpers (zero hand-copied discriminants).
abstract final class NvTextInputFlutterHints {
  /// Maps all 16 generated [NvAutofillHint] variants to Flutter [AutofillHints] (`null` for
  /// `off` or absent).
  static Iterable<String>? autofillHints(int? autofill) => switch (autofill) {
        null || NvAutofillHint.off => null,
        NvAutofillHint.name => const <String>[AutofillHints.name],
        NvAutofillHint.givenName => const <String>[AutofillHints.givenName],
        NvAutofillHint.familyName => const <String>[AutofillHints.familyName],
        NvAutofillHint.email => const <String>[AutofillHints.email],
        NvAutofillHint.username => const <String>[AutofillHints.username],
        NvAutofillHint.currentPassword => const <String>[AutofillHints.password],
        NvAutofillHint.newPassword => const <String>[AutofillHints.newPassword],
        NvAutofillHint.oneTimeCode => const <String>[AutofillHints.oneTimeCode],
        NvAutofillHint.tel => const <String>[AutofillHints.telephoneNumber],
        NvAutofillHint.streetAddress => const <String>[AutofillHints.streetAddressLine1],
        NvAutofillHint.postalCode => const <String>[AutofillHints.postalCode],
        NvAutofillHint.country => const <String>[AutofillHints.countryName],
        NvAutofillHint.ccNumber => const <String>[AutofillHints.creditCardNumber],
        NvAutofillHint.ccExp => const <String>[AutofillHints.creditCardExpirationDate],
        NvAutofillHint.ccCsc => const <String>[AutofillHints.creditCardSecurityCode],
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
      if (mode == NvInputMode.numeric || mode == NvInputMode.decimal || mode == NvInputMode.tel) {
        return TextInputType.numberWithOptions(decimal: mode == NvInputMode.decimal);
      }
      return TextInputType.visiblePassword;
    }
    if (effectiveMultiline) {
      return TextInputType.multiline;
    }
    return switch (mode) {
      NvInputMode.email => TextInputType.emailAddress,
      NvInputMode.tel => TextInputType.phone,
      NvInputMode.url => TextInputType.url,
      NvInputMode.numeric => TextInputType.number,
      NvInputMode.decimal => const TextInputType.numberWithOptions(decimal: true),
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
    if (mode == NvInputMode.search || inputKind == NvInputKind.search) {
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
      NvAutofillHint.name ||
      NvAutofillHint.givenName ||
      NvAutofillHint.familyName ||
      NvAutofillHint.streetAddress ||
      NvAutofillHint.country =>
        TextCapitalization.words,
      NvAutofillHint.email ||
      NvAutofillHint.username ||
      NvAutofillHint.currentPassword ||
      NvAutofillHint.newPassword ||
      NvAutofillHint.oneTimeCode ||
      NvAutofillHint.tel ||
      NvAutofillHint.postalCode ||
      NvAutofillHint.ccNumber ||
      NvAutofillHint.ccExp ||
      NvAutofillHint.ccCsc =>
        TextCapitalization.none,
      _ => switch (mode) {
          NvInputMode.email ||
          NvInputMode.url ||
          NvInputMode.tel ||
          NvInputMode.numeric ||
          NvInputMode.decimal =>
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
    if (mode == NvInputMode.email ||
        mode == NvInputMode.url ||
        mode == NvInputMode.tel ||
        mode == NvInputMode.numeric ||
        mode == NvInputMode.decimal) {
      return false;
    }
    return switch (autofill) {
      NvAutofillHint.email ||
      NvAutofillHint.username ||
      NvAutofillHint.currentPassword ||
      NvAutofillHint.newPassword ||
      NvAutofillHint.oneTimeCode ||
      NvAutofillHint.postalCode ||
      NvAutofillHint.ccNumber ||
      NvAutofillHint.ccExp ||
      NvAutofillHint.ccCsc =>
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
  static EdgeInsets innerPadding(NvSceneTree tree, int index, Rect rect, double fontSize) {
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
  static Rect innerRect(NvSceneTree tree, int index, Rect rect, double fontSize) {
    final p = innerPadding(tree, index, rect, fontSize);
    return Rect.fromLTWH(
      rect.left + p.left,
      rect.top + p.top,
      math.max(1.0, rect.width - p.left - p.right),
      math.max(1.0, rect.height - p.top - p.bottom),
    );
  }
}

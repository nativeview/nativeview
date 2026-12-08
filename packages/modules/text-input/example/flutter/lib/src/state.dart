/// Presets, styled-span generator, and mutable showcase state for the Flutter TextInput showcase.
library;

import 'dart:convert' show utf8;

import 'package:nativeview_text_input_flutter/nativeview_text_input_flutter.dart';

/// Field presets mirroring the Rust Skia/Web and C++ Qt/GTK showcases.
enum FieldPreset {
  plainText('Plain Text'),
  email('Email'),
  password('Password'),
  multiline('Multiline'),
  styledSpans('Styled Spans');

  const FieldPreset(this.label);

  final String label;

  PresetSpec get spec => switch (this) {
        FieldPreset.plainText => const PresetSpec(
            initialValue: 'Ada Lovelace',
            placeholder: 'Enter full name',
            inputKind: NvInputKind.text,
            inputMode: NvInputMode.text,
            autofill: NvAutofillHint.name,
            secure: false,
            multiline: false,
            readOnly: false,
            enableSpans: false,
          ),
        FieldPreset.email => const PresetSpec(
            initialValue: 'ada@nativeview.dev',
            placeholder: 'name@example.com',
            inputKind: NvInputKind.email,
            inputMode: NvInputMode.email,
            autofill: NvAutofillHint.email,
            secure: false,
            multiline: false,
            readOnly: false,
            enableSpans: false,
          ),
        FieldPreset.password => const PresetSpec(
            initialValue: 'hunter2-secret',
            placeholder: 'Enter passphrase',
            inputKind: NvInputKind.password,
            inputMode: NvInputMode.text,
            autofill: NvAutofillHint.currentPassword,
            secure: true,
            // Deliberately true to verify secure inputs force single-line.
            multiline: true,
            readOnly: false,
            enableSpans: false,
          ),
        FieldPreset.multiline => const PresetSpec(
            initialValue:
                'Line 1: NativeView Engine\nLine 2: Zero-VDOM NodeStore\nLine 3: Flutter overlay + canvas parity',
            placeholder: 'Write multiline notes...',
            inputKind: NvInputKind.text,
            inputMode: NvInputMode.text,
            autofill: null,
            secure: false,
            multiline: true,
            readOnly: false,
            enableSpans: false,
          ),
        FieldPreset.styledSpans => const PresetSpec(
            initialValue: 'deploy nv.text_input @urgent old_api',
            placeholder: 'Type deploy, nv.text_input, @urgent, old_api',
            inputKind: NvInputKind.text,
            inputMode: NvInputMode.text,
            autofill: null,
            secure: false,
            multiline: false,
            readOnly: false,
            enableSpans: true,
          ),
      };
}

/// Immutable preset specification.
final class PresetSpec {
  const PresetSpec({
    required this.initialValue,
    required this.placeholder,
    required this.inputKind,
    required this.inputMode,
    required this.autofill,
    required this.secure,
    required this.multiline,
    required this.readOnly,
    required this.enableSpans,
  });

  final String initialValue;
  final String placeholder;
  final int inputKind;
  final int inputMode;
  final int? autofill;
  final bool secure;
  final bool multiline;
  final bool readOnly;
  final bool enableSpans;
}

/// Computes canonical UTF-8 byte spans highlighting showcase keywords inside [text].
List<NvTextInputSpan> buildShowcaseSpans(String text) {
  final raw = <NvTextInputSpan>[];

  void addToken(
    String token, {
    int colorRgba = 0,
    int backgroundRgba = 0,
    int fontWeight = 0,
    int flags = 0,
  }) {
    final u16Index = text.indexOf(token);
    if (u16Index < 0) return;
    final startByte = utf8.encode(text.substring(0, u16Index)).length;
    final endByte = startByte + utf8.encode(token).length;
    raw.add(
      NvTextInputSpan(
        startByte: startByte,
        endByte: endByte,
        colorRgba: colorRgba,
        backgroundRgba: backgroundRgba,
        fontWeight: fontWeight,
        flags: flags,
      ),
    );
  }

  addToken(
    'deploy',
    colorRgba: packTextInputSpanRgba(14, 116, 144),
    fontWeight: 700,
  );
  addToken(
    'nv.text_input',
    colorRgba: packTextInputSpanRgba(250, 204, 21),
    backgroundRgba: packTextInputSpanRgba(30, 41, 59),
    flags: nvTextInputSpanFlagMonospace,
  );
  addToken(
    '@urgent',
    colorRgba: packTextInputSpanRgba(225, 29, 72),
    flags: nvTextInputSpanFlagItalic | nvTextInputSpanFlagUnderline,
  );
  addToken(
    'old_api',
    colorRgba: packTextInputSpanRgba(100, 116, 139),
    flags: nvTextInputSpanFlagStrikethrough,
  );

  if (raw.isEmpty && text.isNotEmpty) {
    final firstSpace = text.indexOf(RegExp(r'\s'));
    final token = firstSpace < 0 ? text : text.substring(0, firstSpace);
    if (token.isNotEmpty) {
      raw.add(
        NvTextInputSpan(
          startByte: 0,
          endByte: utf8.encode(token).length,
          colorRgba: packTextInputSpanRgba(14, 116, 144),
          backgroundRgba: packTextInputSpanRgba(224, 242, 254),
          fontWeight: 700,
          flags: nvTextInputSpanFlagUnderline,
        ),
      );
    }
  }

  raw.sort((a, b) {
    final cmp = a.startByte.compareTo(b.startByte);
    return cmp != 0 ? cmp : a.endByte.compareTo(b.endByte);
  });
  final out = <NvTextInputSpan>[];
  var prevEnd = 0;
  for (final s in raw) {
    if (s.startByte < s.endByte && (out.isEmpty || s.startByte >= prevEnd)) {
      out.add(s);
      prevEnd = s.endByte;
    }
  }
  return out;
}

/// Live showcase state mirrored into `nv.text_input` scene frames.
final class TextInputShowcaseState {
  TextInputShowcaseState() {
    applyPreset(FieldPreset.plainText);
  }

  FieldPreset preset = FieldPreset.plainText;
  String value = '';
  String placeholder = '';
  int inputKind = NvInputKind.text;
  int inputMode = NvInputMode.text;
  int? autofill;
  bool secure = false;
  bool multiline = false;
  bool readOnly = false;
  bool enableSpans = false;
  int valueGen = 1;
  int changeCount = 0;
  int submitCount = 0;
  String lastSubmitted = '';

  bool get effectiveSecure => secure || inputKind == NvInputKind.password;
  bool get effectiveMultiline => multiline && !effectiveSecure;

  String get effectiveModeLabel {
    if (effectiveSecure) return 'password (single-line)';
    return effectiveMultiline ? 'multiline' : 'single-line';
  }

  void applyPreset(FieldPreset next) {
    preset = next;
    final s = next.spec;
    value = s.initialValue;
    placeholder = s.placeholder;
    inputKind = s.inputKind;
    inputMode = s.inputMode;
    autofill = s.autofill;
    secure = s.secure;
    multiline = s.multiline;
    readOnly = s.readOnly;
    enableSpans = s.enableSpans;
    valueGen++;
  }

  void resetValue() {
    value = preset.spec.initialValue;
    valueGen++;
  }

  void clearValue() {
    value = '';
    valueGen++;
  }
}

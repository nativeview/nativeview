part of '../runtime/session.dart';

extension RuntimeSessionParagraphMeasurer on RuntimeSession {
  static final Uint8List _emptyBytes = Uint8List(0);
  static final Uint32List _emptyWords = Uint32List(0);

  /// Installs a host paragraph [measure]r (and optional per-run glyph [hitTest]er) that runtime
  /// layout calls synchronously on this isolate for every text paragraph, or restores the
  /// built-in heuristic with `null`.
  ///
  /// The runtime swaps the measurer before the previous `NativeCallable`s close; a failed swap
  /// closes the new ones and keeps any previous registration intact. Exceptions thrown inside a
  /// callback are caught at the FFI boundary (`0 x 0` / no hit).
  void setParagraphMeasurer(NvParagraphMeasurer? measure, {NvParagraphHitTester? hitTest}) {
    if (measure == null && hitTest != null) {
      throw ArgumentError.value(hitTest, 'hitTest', 'requires a measure callback');
    }
    final handle = _live;
    final nextMeasure = measure == null
        ? null
        : ffi.NativeCallable<NvRuntimeMeasureParagraphNative>.isolateLocal(
            (
              ffi.Pointer<ffi.Void> _,
              ffi.Pointer<NvTextParagraphView> view,
              double maxWidth,
              ffi.Pointer<ffi.Float> outWidth,
              ffi.Pointer<ffi.Float> outHeight,
            ) =>
                _invokeParagraphMeasurer(measure, view, maxWidth, outWidth, outHeight),
          );
    final nextHitTest = hitTest == null
        ? null
        : ffi.NativeCallable<NvRuntimeHitTestParagraphNative>.isolateLocal(
            (
              ffi.Pointer<ffi.Void> _,
              ffi.Pointer<NvTextParagraphView> view,
              double boxWidth,
              double localX,
              double localY,
            ) =>
                _invokeParagraphHitTester(hitTest, view, boxWidth, localX, localY),
            exceptionalReturn: 0,
          );
    try {
      api.check(
        api.setParagraphMeasurer(
          handle,
          nextMeasure?.nativeFunction ?? ffi.nullptr,
          nextHitTest?.nativeFunction ?? ffi.nullptr,
          ffi.nullptr,
        ),
        'set_paragraph_measurer',
      );
    } on Object {
      nextMeasure?.close();
      nextHitTest?.close();
      rethrow;
    }
    _closeParagraphMeasurer();
    _paragraphMeasure = nextMeasure;
    _paragraphHitTest = nextHitTest;
  }

  void _closeParagraphMeasurer() {
    _paragraphMeasure?.close();
    _paragraphMeasure = null;
    _paragraphHitTest?.close();
    _paragraphHitTest = null;
  }

  static NvMeasuredParagraph? _paragraph(ffi.Pointer<NvTextParagraphView> view) {
    if (view == ffi.nullptr) return null;
    final v = view.ref;
    final runCount = v.runs == ffi.nullptr ? 0 : v.runCount;
    final runWords = runCount == 0 ? _emptyWords : v.runs.cast<ffi.Uint32>().asTypedList(runCount * textRunWords);
    final runFloats = Float32List.sublistView(runWords);
    return NvMeasuredParagraph(
      text: v.text.ptr == ffi.nullptr || v.text.len == 0 ? _emptyBytes : v.text.ptr.asTypedList(v.text.len),
      fontFamilies: v.fontFamiliesSlab.ptr == ffi.nullptr || v.fontFamiliesSlab.len == 0
          ? _emptyBytes
          : v.fontFamiliesSlab.ptr.asTypedList(v.fontFamiliesSlab.len),
      runs: List<TextRun>.generate(runCount, (i) => TextRun.decode(runWords, runFloats, i * textRunWords),
          growable: false),
      fontSettings: v.fontSettings == ffi.nullptr || v.fontSettingCount == 0
          ? _emptyWords
          : v.fontSettings.cast<ffi.Uint32>().asTypedList(v.fontSettingCount * 2),
      maxLines: v.maxLines,
      textAlign: v.textAlign,
      whiteSpace: v.whiteSpace,
      wordBreak: v.wordBreak,
      overflowWrap: v.overflowWrap,
      baseDirection: v.baseDirection,
      flags: v.flags,
    );
  }

  static void _invokeParagraphMeasurer(
    NvParagraphMeasurer measure,
    ffi.Pointer<NvTextParagraphView> view,
    double maxWidth,
    ffi.Pointer<ffi.Float> outWidth,
    ffi.Pointer<ffi.Float> outHeight,
  ) {
    if (outWidth == ffi.nullptr || outHeight == ffi.nullptr) return;
    outWidth.value = 0.0;
    outHeight.value = 0.0;
    try {
      final paragraph = _paragraph(view);
      if (paragraph == null) return;
      final size = measure(paragraph, maxWidth.isNaN ? double.infinity : maxWidth);
      if (size == null || !size.width.isFinite || !size.height.isFinite) return;
      outWidth.value = NvLeafMeasureInput.clampNonNeg(size.width);
      outHeight.value = NvLeafMeasureInput.clampNonNeg(size.height);
    } on Object {
      // A throwing measurer reports an empty box (the FFI boundary must not unwind).
    }
  }

  static int _invokeParagraphHitTester(
    NvParagraphHitTester hitTest,
    ffi.Pointer<NvTextParagraphView> view,
    double boxWidth,
    double localX,
    double localY,
  ) {
    try {
      final paragraph = _paragraph(view);
      return paragraph == null ? 0 : hitTest(paragraph, boxWidth, localX, localY) & 0xFFFFFFFF;
    } on Object {
      return 0;
    }
  }
}

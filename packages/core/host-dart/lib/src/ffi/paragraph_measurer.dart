part of '../runtime/session.dart';

extension RuntimeSessionParagraphMeasurer on RuntimeSession {
  static final Uint8List _emptyBytes = Uint8List(0);
  static final Uint32List _emptyWords = Uint32List(0);

  void _installPlaceholderMeasurerSlot(
    NvRuntimeHandle handle,
    ffi.Pointer<ffi.NativeFunction<NvRuntimeLayoutParagraphPlaceholdersNative>> fnPtr,
  ) {
    final rawFn = api.vtable.ref.setParagraphPlaceholderMeasurer;
    if (rawFn == ffi.nullptr) return;
    final call = rawFn.asFunction<NvRuntimeSetParagraphPlaceholderMeasurerDart>();
    call(handle, fnPtr, ffi.nullptr);
  }

  /// Installs a host paragraph [measure]r (and optional per-run glyph [hitTest]er and native
  /// [layoutPlaceholders] provider) that runtime layout calls synchronously on this isolate for
  /// every text paragraph, or restores the built-in heuristic with `null`.
  void setParagraphMeasurer(
    NvParagraphMeasurer? measure, {
    NvParagraphHitTester? hitTest,
    NvParagraphPlaceholderLayout? layoutPlaceholders,
  }) {
    if (measure == null && (hitTest != null || layoutPlaceholders != null)) {
      throw ArgumentError.value(hitTest ?? layoutPlaceholders, 'hitTest', 'requires a measure callback');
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
    final nextPlaceholders = layoutPlaceholders == null
        ? null
        : ffi.NativeCallable<NvRuntimeLayoutParagraphPlaceholdersNative>.isolateLocal(
            (
              ffi.Pointer<ffi.Void> _,
              ffi.Pointer<NvTextParagraphView> view,
              double maxWidth,
              ffi.Pointer<NvPlaceholderLayout> outPlaces,
              int outCap,
              ffi.Pointer<ffi.Uint32> outCount,
              ffi.Pointer<ffi.Float> outWidth,
              ffi.Pointer<ffi.Float> outHeight,
            ) =>
                _invokeParagraphPlaceholderLayout(
                    layoutPlaceholders, view, maxWidth, outPlaces, outCap, outCount, outWidth, outHeight),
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
      _installPlaceholderMeasurerSlot(handle, nextPlaceholders?.nativeFunction ?? ffi.nullptr);
    } on Object {
      nextMeasure?.close();
      nextHitTest?.close();
      nextPlaceholders?.close();
      rethrow;
    }
    _closeParagraphMeasurer();
    _paragraphMeasure = nextMeasure;
    _paragraphHitTest = nextHitTest;
    _paragraphPlaceholders = nextPlaceholders;
  }

  void _closeParagraphMeasurer() {
    _paragraphMeasure?.close();
    _paragraphMeasure = null;
    _paragraphHitTest?.close();
    _paragraphHitTest = null;
    _paragraphPlaceholders?.close();
    _paragraphPlaceholders = null;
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

  static void _invokeParagraphPlaceholderLayout(
    NvParagraphPlaceholderLayout layoutPlaceholders,
    ffi.Pointer<NvTextParagraphView> view,
    double maxWidth,
    ffi.Pointer<NvPlaceholderLayout> outPlaces,
    int outCap,
    ffi.Pointer<ffi.Uint32> outCount,
    ffi.Pointer<ffi.Float> outWidth,
    ffi.Pointer<ffi.Float> outHeight,
  ) {
    if (outCount != ffi.nullptr) outCount.value = 0;
    if (outWidth != ffi.nullptr) outWidth.value = 0.0;
    if (outHeight != ffi.nullptr) outHeight.value = 0.0;
    try {
      final paragraph = _paragraph(view);
      if (paragraph == null) return;
      final result = layoutPlaceholders(paragraph, maxWidth.isNaN ? double.infinity : maxWidth);
      if (result == null) return;
      final (size, boxes) = result;
      if (outWidth != ffi.nullptr) outWidth.value = NvLeafMeasureInput.clampNonNeg(size.width);
      if (outHeight != ffi.nullptr) outHeight.value = NvLeafMeasureInput.clampNonNeg(size.height);
      if (outPlaces == ffi.nullptr || outCap <= 0) return;
      final n = boxes.length < outCap ? boxes.length : outCap;
      for (var i = 0; i < n; i++) {
        final b = boxes[i];
        final slot = outPlaces[i];
        slot.nodeId = b.nodeId & 0xFFFFFFFF;
        slot.x = b.x.isFinite ? b.x : 0.0;
        slot.y = b.y.isFinite ? b.y : 0.0;
        slot.width = NvLeafMeasureInput.clampNonNeg(b.width);
        slot.height = NvLeafMeasureInput.clampNonNeg(b.height);
      }
      if (outCount != ffi.nullptr) outCount.value = n;
    } on Object {
      // Never unwind across FFI.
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

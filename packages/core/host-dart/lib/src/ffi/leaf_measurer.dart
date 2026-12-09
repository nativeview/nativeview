part of '../runtime/session.dart';

extension RuntimeSessionLeafMeasurer on RuntimeSession {
  static final Uint32List _emptyLeafWords = Uint32List(0);
  static final Uint8List _emptyLeafSlab = Uint8List(0);

  /// Registers an intrinsic leaf-measurement callback for nodes carrying [tableKey] (`ABI v19`).
  ///
  /// The runtime swaps hooks before any previous `NativeCallable` is closed; a failed swap closes
  /// the new callable and keeps any previous registration intact. Exceptions thrown inside
  /// [measurer] are caught at the FFI boundary and treated as deferral (`0`).
  void setLeafMeasurer(Key64 tableKey, NvLeafMeasurer measurer) {
    final handle = _live;
    final next = ffi.NativeCallable<NvRuntimeMeasureLeafNative>.isolateLocal(
      (
        ffi.Pointer<ffi.Void> _,
        ffi.Pointer<abi.NvLeafMeasureInput> inputPtr,
        ffi.Pointer<ffi.Float> outWidth,
        ffi.Pointer<ffi.Float> outHeight,
      ) =>
          _invokeLeafMeasurer(measurer, inputPtr, outWidth, outHeight),
      exceptionalReturn: 0,
    );
    try {
      api.check(
        api.setLeafMeasurer(handle, tableKey.toSignedInt(), next.nativeFunction, ffi.nullptr),
        'set_leaf_measurer',
      );
    } on Object {
      next.close();
      rethrow;
    }
    _leafMeasurers.remove(tableKey)?.close();
    _leafMeasurers[tableKey] = next;
  }

  /// Clears any registered leaf measurer for [tableKey]. Closes the previous `NativeCallable`
  /// only after the runtime accepted the clear.
  void clearLeafMeasurer(Key64 tableKey) {
    final handle = _live;
    api.check(
      api.setLeafMeasurer(handle, tableKey.toSignedInt(), ffi.nullptr, ffi.nullptr),
      'set_leaf_measurer(NULL)',
    );
    _leafMeasurers.remove(tableKey)?.close();
  }

  /// Clears every registered leaf measurer on this session.
  void clearAllLeafMeasurers() {
    if (_handle.address == 0 || _leafMeasurers.isEmpty) return;
    for (final key in _leafMeasurers.keys.toList()) {
      final status = api.setLeafMeasurer(_handle, key.toSignedInt(), ffi.nullptr, ffi.nullptr);
      if (status == NvRuntimeStatus.ok.code) {
        _leafMeasurers.remove(key)?.close();
      }
    }
  }

  int _invokeLeafMeasurer(
    NvLeafMeasurer measurer,
    ffi.Pointer<abi.NvLeafMeasureInput> inputPtr,
    ffi.Pointer<ffi.Float> outWidth,
    ffi.Pointer<ffi.Float> outHeight,
  ) {
    if (inputPtr == ffi.nullptr || outWidth == ffi.nullptr || outHeight == ffi.nullptr) {
      return 0;
    }
    try {
      final raw = inputPtr.ref;
      final rowWords = (raw.rowWords == ffi.nullptr || raw.rowWordCount == 0)
          ? _emptyLeafWords
          : raw.rowWords.asTypedList(raw.rowWordCount);
      final textSlab = (raw.textSlab.ptr == ffi.nullptr || raw.textSlab.len == 0)
          ? _emptyLeafSlab
          : raw.textSlab.ptr.asTypedList(raw.textSlab.len);
      final input = NvLeafMeasureInput(
        nodeId: raw.nodeId,
        flags: raw.flags,
        knownWidth: raw.knownWidth,
        knownHeight: raw.knownHeight,
        availWidth: raw.availWidth,
        availHeight: raw.availHeight,
        availWidthKind: raw.availWidthKind,
        availHeightKind: raw.availHeightKind,
        paddingX: raw.paddingX,
        paddingY: raw.paddingY,
        borderWidth: raw.borderWidth,
        aspectRatio: raw.aspectRatio,
        fontSize: raw.fontSize,
        fontWeight: raw.fontWeight,
        rowWords: rowWords,
        textSlab: textSlab,
      );
      final rawMeasureText = raw.measureText;
      final measureTextCtx = raw.measureTextCtx;
      NvRuntimeMeasureLeafTextDart? measureTextFn;
      var active = true;

      NvLeafMeasureSize measureText(
        String text, {
        required double fontSize,
        int fontWeight = 400,
        double maxWidth = double.infinity,
      }) {
        if (!active || rawMeasureText == ffi.nullptr || text.isEmpty) return NvLeafMeasureSize.zero;
        final fn = measureTextFn ??= rawMeasureText.asFunction<NvRuntimeMeasureLeafTextDart>();
        final len = utf8EncodedLength(text);
        final buf = len == 0 ? ffi.nullptr : _leafTextBuf.reserve(len);
        if (len > 0) encodeUtf8Into(text, buf.asTypedList(len), 0);
        final slice = _leafTextSlice.ref
          ..ptr = buf
          ..len = len;
        _leafTextOut[0] = 0.0;
        _leafTextOut[1] = 0.0;
        fn(measureTextCtx, slice, fontSize, fontWeight, maxWidth, _leafTextOut, _leafTextOut + 1);
        return NvLeafMeasureSize(
          NvLeafMeasureInput.clampNonNeg(_leafTextOut[0]),
          NvLeafMeasureInput.clampNonNeg(_leafTextOut[1]),
        );
      }

      final NvLeafMeasureSize? size;
      try {
        size = measurer(input, measureText);
      } finally {
        active = false;
      }
      if (size == null || !size.width.isFinite || !size.height.isFinite) return 0;
      outWidth.value = NvLeafMeasureInput.clampNonNeg(size.width);
      outHeight.value = NvLeafMeasureInput.clampNonNeg(size.height);
      return 1;
    } on Object {
      return 0;
    }
  }
}

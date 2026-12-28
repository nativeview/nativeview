// VM-only (imports `dart:ffi`): the generated `ffi.Struct`s have exactly the generated sizes of the
// running data model (64-bit, or ILP32 with 8-byte u64 fields such as Windows IA32 / ARM32).
import 'dart:ffi' as ffi;

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_host/ffi.dart';

import 'check.dart';

void runFfi(Check c) {
  final abi = ffi.Abi.current();
  if (abi == ffi.Abi.linuxIA32 || abi == ffi.Abi.androidIA32) {
    // i386 System V is C-only (see `nvAbiRecordSizes`): Dart cannot over-align `NvEvent`.
    c.skip('ffi.sizeOf skipped on $abi (i386 System V is C-only)');
    return;
  }
  final model = ffi.sizeOf<ffi.Pointer<ffi.Void>>() == 8 ? 0 : 1;
  final measured = <String, int>{
    'NvBufferSlice': ffi.sizeOf<NvBufferSlice>(),
    'NvStrSlice': ffi.sizeOf<NvStrSlice>(),
    'NvValueArray': ffi.sizeOf<NvValueArray>(),
    'NvValueMap': ffi.sizeOf<NvValueMap>(),
    'NvValueData': ffi.sizeOf<NvValueData>(),
    'NvValue': ffi.sizeOf<NvValue>(),
    'NvMapEntry': ffi.sizeOf<NvMapEntry>(),
    'RawEventBytes': ffi.sizeOf<RawEventBytes>(),
    'NvEvent': ffi.sizeOf<NvEvent>(),
    'NvEventBatch': ffi.sizeOf<NvEventBatch>(),
    'NvPointerExt': ffi.sizeOf<NvPointerExt>(),
    'NvPointerSample': ffi.sizeOf<NvPointerSample>(),
    'NvPointerCaptureRequest': ffi.sizeOf<NvPointerCaptureRequest>(),
    'NvPanExt': ffi.sizeOf<NvPanExt>(),
    'NvSizeConstraints': ffi.sizeOf<NvSizeConstraints>(),
    'NvIntrinsicSize': ffi.sizeOf<NvIntrinsicSize>(),
    'NvHostCallbacks': ffi.sizeOf<NvHostCallbacks>(),
    'NvOwnedBuf': ffi.sizeOf<NvOwnedBuf>(),
    'NvTableView': ffi.sizeOf<NvTableView>(),
    'NvSurfaceToken': ffi.sizeOf<NvSurfaceToken>(),
    'NvDirectOpsHeader': ffi.sizeOf<NvDirectOpsHeader>(),
    'NvDirectEventSink': ffi.sizeOf<NvDirectEventSink>(),
    'NvDirectHostEnv': ffi.sizeOf<NvDirectHostEnv>(),
    'NvFramePlane': ffi.sizeOf<NvFramePlane>(),
    'NvMappedPlane': ffi.sizeOf<NvMappedPlane>(),
    'NvVideoFrame': ffi.sizeOf<NvVideoFrame>(),
    'NvMemoryTrimReport': ffi.sizeOf<NvMemoryTrimReport>(),
    'NvGestureTouch': ffi.sizeOf<NvGestureTouch>(),
    'NvDisplayCutoutRect': ffi.sizeOf<NvDisplayCutoutRect>(),
    'NvDisplayCutoutReport': ffi.sizeOf<NvDisplayCutoutReport>(),
    'NvKeyboardInsets': ffi.sizeOf<NvKeyboardInsets>(),
    'NvSafeAreaInsets': ffi.sizeOf<NvSafeAreaInsets>(),
    'NvDisplayCornerRadii': ffi.sizeOf<NvDisplayCornerRadii>(),
  };
  // A record added to the ABI must be measured here too.
  c.eq(measured.length, nvAbiRecordSizes.length, 'every ABI record is measured');
  c.that(measured.keys.toSet().containsAll(nvAbiRecordSizes.keys), 'measured names match the generated records');
  for (final MapEntry(:key, :value) in measured.entries) {
    c.eq(value, nvAbiRecordSizes[key]?[model], '$key ffi.sizeOf (model $model)');
  }
}

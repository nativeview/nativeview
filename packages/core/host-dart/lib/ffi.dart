/// Native-only `dart:ffi` structs, Direct-FFI helpers, bump arena, and `NvValueTree` builder
/// for the NV C ABI. Import [nativeview_host.dart] for everything that also runs on Dart-web.
library;

export 'src/runtime/event_batch.dart';
export 'src/generated/nv_abi_ffi.generated.dart';
export 'src/generated/nv_runtime_abi.generated.dart'
    hide NvLeafMeasureInput, NvRuntimeLayoutParagraphPlaceholdersNative;
export 'src/ffi/default_runtime_transport.dart';
export 'src/ffi/hybrid.dart' hide checkedNativeBytes;
export 'src/ffi/local_event_sink.dart';
export 'src/ffi/native_heap.dart';
export 'src/runtime/api.dart';
export 'src/runtime/router_transport.dart';
export 'src/runtime/session.dart';
export 'src/ffi/value_tree.dart';

/// Encoding of the `NV_EVENT_WINDOW_HOST_ENVIRONMENT` push every host sends on `NV_SERVICE_WINDOW`:
/// which toolkit it renders with (`nvHostToolkit*`) and which node tables it realizes (the
/// `tableKey` of every registered module leaf). Controls with a native leaf choose it only when the
/// host declares that leaf's table; the runtime replays the latest report to every app it
/// attaches, so hosts send it after registering their leaves and again whenever the set changes.
/// Byte-identical to Rust `nativeview_abi::encode_host_environment` and the C++
/// `nv::host::encode_host_environment`.
library;

import 'dart:typed_data';

import '../codec/key64.dart';
import '../generated/nv_abi_const.generated.dart';

/// The little-endian `NV_EVENT_WINDOW_HOST_ENVIRONMENT` payload for [toolkit] (`nvHostToolkit*`)
/// and [tableKeys], in order; keys past `nvHostEnvironmentMaxTables` are dropped.
Uint8List encodeHostEnvironment(int toolkit, List<Key64> tableKeys) {
  final count = tableKeys.length < nvHostEnvironmentMaxTables ? tableKeys.length : nvHostEnvironmentMaxTables;
  final out = Uint8List(nvHostEnvironmentHeaderBytes + count * 8);
  write32LE(out, 0, toolkit);
  write32LE(out, 4, count);
  for (var i = 0; i < count; i++) {
    tableKeys[i].writeLE(out, nvHostEnvironmentHeaderBytes + i * 8);
  }
  return out;
}

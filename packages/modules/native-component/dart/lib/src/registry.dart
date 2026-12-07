import 'dart:convert' show utf8;
import 'dart:typed_data';

import 'nv_native_component_policy.generated.dart';

/// Text every host shows (and logs once per name) for a component no factory is registered for.
String nvNativeComponentPlaceholderLabel(String name) => 'Unregistered native component: $name';

/// Name → factory map of one host leaf (`F`: that leaf's factory type, e.g. a Flutter widget
/// builder). Register before or after the host starts; nodes built afterwards use it. Names longer
/// than [NvNativeComponentPolicy.nativeComponentMaxNameBytes] (UTF-8) never resolve, so they render
/// the placeholder.
final class NvNativeComponentRegistry<F extends Object> {
  final Map<String, F> _factories = <String, F>{};

  /// Registers (or replaces) the factory of [name].
  void register(String name, F factory) => _factories[name] = factory;

  /// Removes the factory of [name].
  void unregister(String name) => _factories.remove(name);

  /// The factory of [name], or `null` when unregistered or over the name cap.
  F? find(String name) {
    if (name.length > NvNativeComponentPolicy.nativeComponentMaxNameBytes ||
        utf8.encode(name).length > NvNativeComponentPolicy.nativeComponentMaxNameBytes) {
      return null;
    }
    return _factories[name];
  }
}

/// Unwraps a `NativeComponentProps` `FlatResource` payload (`[u32 byte_len, payload, 0-pad to 4 B]`)
/// into a freshly copied `NvBinValue` byte buffer, or empty props when absent, malformed, or over
/// [NvNativeComponentPolicy.nativeComponentMaxPropsBytes]. Copies, because published payloads are
/// only valid while their frame is held.
Uint8List nvNativeComponentProps(Uint8List? payload) {
  if (payload == null || payload.length < 4 || (payload.length & 3) != 0) {
    return Uint8List(0);
  }
  final len = ByteData.sublistView(payload).getUint32(0, Endian.little);
  if (len == 0 || len > NvNativeComponentPolicy.nativeComponentMaxPropsBytes) {
    return Uint8List(0);
  }
  final padded = (len + 3) & ~3;
  if (payload.length != 4 + padded) {
    return Uint8List(0);
  }
  for (var i = 4 + len; i < payload.length; i++) {
    if (payload[i] != 0) {
      return Uint8List(0);
    }
  }
  return Uint8List.fromList(Uint8List.sublistView(payload, 4, 4 + len));
}

/// Wraps raw `NvBinValue` props bytes into the 4-byte-aligned `FlatResource` wire layout
/// (`[u32 byte_len, payload, 0-pad to 4 B]`) matching Rust `NativeComponentProps::write_words`.
Uint8List nvNativeComponentEncodePropsWords(Uint8List raw) {
  if (raw.length > NvNativeComponentPolicy.nativeComponentMaxPropsBytes) {
    return Uint8List(0);
  }
  final padded = (raw.length + 3) & ~3;
  final out = Uint8List(4 + padded);
  ByteData.sublistView(out).setUint32(0, raw.length, Endian.little);
  out.setRange(4, 4 + raw.length, raw);
  return out;
}

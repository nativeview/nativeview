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

/// A copy of the props resource [payload] (`NvBinValue` map bytes), or empty props when absent or
/// over [NvNativeComponentPolicy.nativeComponentMaxPropsBytes]. Copies, because published payloads
/// are only valid while their frame is held.
Uint8List nvNativeComponentProps(Uint8List? payload) {
  if (payload == null || payload.isEmpty || payload.length > NvNativeComponentPolicy.nativeComponentMaxPropsBytes) {
    return Uint8List(0);
  }
  return Uint8List.fromList(payload);
}

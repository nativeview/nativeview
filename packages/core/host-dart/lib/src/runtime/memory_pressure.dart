/// One memory-pressure trim policy for bounded host-side caches (decoded images, shader
/// outputs): keep half the capacity under `moderate`, a quarter under `background`, and nothing
/// under `critical`, so every cache answers one OS signal identically.
library;

import '../generated/nv_abi_const.generated.dart';

extension NvMemoryPressureTrim on NvMemoryPressureLevel {
  /// Entries a cache of [capacity] retains at this level.
  int retainedOf(int capacity) => switch (this) {
        NvMemoryPressureLevel.moderate => capacity ~/ 2,
        NvMemoryPressureLevel.background => capacity ~/ 4,
        NvMemoryPressureLevel.critical => 0,
      };

  /// Trims a cache of [capacity]: [clear] at `critical` (also drops failure and in-flight state),
  /// otherwise [evictDownTo] the [retainedOf] count, oldest first. Repeated trims are idempotent.
  void trim(int capacity, {required void Function() clear, required void Function(int target) evictDownTo}) {
    if (this == NvMemoryPressureLevel.critical) {
      clear();
    } else {
      evictDownTo(retainedOf(capacity));
    }
  }
}

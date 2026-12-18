/// Deferred disposal of GPU-backed `dart:ui` objects (images, fragment shaders) that the frame
/// currently being rasterized may still reference.
library;

import 'dart:async' show scheduleMicrotask;

import 'package:flutter/scheduler.dart' show SchedulerBinding;

/// Runs [dispose] after the current frame finishes (a post-frame callback), falling back to a
/// microtask in headless `dart:ui` tests that run without a [SchedulerBinding].
void nvDisposeAfterFrame(void Function() dispose) {
  try {
    SchedulerBinding.instance.addPostFrameCallback((_) => dispose());
    return;
  } catch (_) {
    // Headless `dart:ui` tests run without `SchedulerBinding`.
  }
  scheduleMicrotask(dispose);
}

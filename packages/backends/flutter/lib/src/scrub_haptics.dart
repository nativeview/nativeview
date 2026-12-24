/// The haptics of a press-drag-release over a menu, native or drawn from scene nodes.
library;

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Performs what core asks for in the `NV_POINTER_OUTCOME_*` bits of a dispatched sample.
void performScrubHaptics(int outcome) {
  if (outcome & nvPointerOutcomeHapticSelection != 0) unawaited(HapticFeedback.selectionClick());
  if (outcome & nvPointerOutcomeHapticImpact != 0) unawaited(HapticFeedback.lightImpact());
}

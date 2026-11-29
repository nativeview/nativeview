// macOS `NSHapticFeedbackManager` performer used by `nve::haptics_qt::QtHapticsHost`.
#import <AppKit/AppKit.h>

namespace nve::haptics_qt::detail {

bool perform_macos_haptic_pattern(int pattern_id) noexcept {
  @autoreleasepool {
    id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
    if (performer == nil) return false;
    NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternGeneric;
    switch (pattern_id) {
      case 1: pattern = NSHapticFeedbackPatternAlignment; break;
      case 2: pattern = NSHapticFeedbackPatternLevelChange; break;
      case 0:
      default: pattern = NSHapticFeedbackPatternGeneric; break;
    }
    [performer performFeedbackPattern:pattern
                      performanceTime:NSHapticFeedbackPerformanceTimeDefault];
    return true;
  }
}

}  // namespace nve::haptics_qt::detail

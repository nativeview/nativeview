// macOS `NSHapticFeedbackManager` performer used by `nve::haptics_qt::QtHapticsHost`.
#import <AppKit/AppKit.h>

#include <nve/host/apple_objc.hpp>

namespace nve::haptics_qt::detail {

bool perform_macos_haptic_pattern(int pattern_id) noexcept {
  @try {
    NSHapticFeedbackPattern pattern = NSHapticFeedbackPatternGeneric;
    switch (pattern_id) {
      case 1: pattern = NSHapticFeedbackPatternAlignment; break;
      case 2: pattern = NSHapticFeedbackPatternLevelChange; break;
      case 0:
      default: pattern = NSHapticFeedbackPatternGeneric; break;
    }
    // `NO` when the system has no performer (only observable synchronously on the main thread).
    BOOL (^perform)(void) = ^BOOL {
      @try {
        @autoreleasepool {
          id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
          if (performer == nil) return NO;
          [performer performFeedbackPattern:pattern performanceTime:NSHapticFeedbackPerformanceTimeDefault];
          return YES;
        }
      } @catch (NSException*) {
        return NO;
      }
    };
    if ([NSThread isMainThread]) return perform() == YES;
    nve::host::apple::run_on_main_async(^{
      (void)perform();
    });
    return true;
  } @catch (NSException*) {
    return false;
  }
}

}  // namespace nve::haptics_qt::detail

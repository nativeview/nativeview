// macOS `NSHapticFeedbackManager` performer used by `nve::haptics_qt::QtHapticsHost`.
#import <AppKit/AppKit.h>
#import <dispatch/dispatch.h>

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
    __block BOOL performed = NO;
    dispatch_block_t perform = ^{
      @try {
        @autoreleasepool {
          id<NSHapticFeedbackPerformer> performer = [NSHapticFeedbackManager defaultPerformer];
          if (performer == nil) return;
          [performer performFeedbackPattern:pattern performanceTime:NSHapticFeedbackPerformanceTimeDefault];
          performed = YES;
        }
      } @catch (NSException*) {
        performed = NO;
      }
    };
    if ([NSThread isMainThread]) {
      perform();
      return performed == YES;
    }
    dispatch_async(dispatch_get_main_queue(), perform);
    return true;
  } @catch (NSException*) {
    return false;
  }
}

}  // namespace nve::haptics_qt::detail

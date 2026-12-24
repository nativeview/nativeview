// Waiting on the main run loop in the macOS host suites.
#pragma once

#import <Foundation/Foundation.h>

namespace macos_test {

/// Longest wait for something the window server drives. Only a real failure waits this long: a
/// 0.2 s window animation was measured at 2.1 s on a loaded machine.
inline constexpr NSTimeInterval kWindowServerPatience = 30.0;

/// Runs the main run loop until `done` returns true (then returns at once) or `cap` seconds passed.
template <class Done>
[[nodiscard]] bool run_loop_until(Done &&done, NSTimeInterval cap = kWindowServerPatience) {
  NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:cap];
  while (!done()) {
    if (deadline.timeIntervalSinceNow <= 0.0) return false;
    [[NSRunLoop mainRunLoop] runMode:NSDefaultRunLoopMode
                          beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.005]];
  }
  return true;
}

/// Runs the main run loop for `seconds`: proves that something does not happen.
inline void run_loop_for(NSTimeInterval seconds) {
  (void)run_loop_until([] { return false; }, seconds);
}

}  // namespace macos_test

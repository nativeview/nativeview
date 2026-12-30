#pragma once

#import <nv/apple/support.h>

#if !TARGET_OS_OSX && !TARGET_OS_TV

NS_ASSUME_NONNULL_BEGIN

/// Keeps the field that people type in above the keyboard. It scrolls what the field is in, gives a scroll view that the
/// keyboard covers the room to scroll that far, and takes both back when the keyboard closes.
@interface NvAppleKeyboardReveal : NSObject

/// The keyboard covers the last `height` points of `view`, `0` if there is none. With `resizes`, the surface ends above it, so
/// it covers nothing.
- (void)revealInView:(UIView *)view keyboardHeight:(float)height resizes:(BOOL)resizes duration:(double)seconds;

/// The same again without an animation, if the keyboard, the field or the size of `view` has changed since.
- (void)updateInView:(UIView *)view keyboardHeight:(float)height resizes:(BOOL)resizes;

/// Takes everything back at once, for a view that is used again.
- (void)reset;

@end

NS_ASSUME_NONNULL_END

#endif

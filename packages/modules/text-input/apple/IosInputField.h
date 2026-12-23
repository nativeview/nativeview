#pragma once

#import <nv/apple/support.h>

#if !TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Single-line `nv.text_input` UIKit field: text, placeholder and editing lay out in the node's
/// CSS content box (border + padding), vertically centered there as a web `<input>` centers them.
@interface NvIosTextField : UITextField <NvContentBoxView>
@end

/// Multiline `nv.text_input` UIKit text view: text and placeholder start at the CSS content box's top-left.
/// Uses UIKit's `setAttributedPlaceholder:` by default (`NV_APPLE_USE_PRIVATE_TEXTVIEW_PLACEHOLDER=1`,
/// runtime opt-out via `NvIosTextView.nvUsePrivatePlaceholderApi = NO`) and falls back cleanly to
/// zero-subview `drawRect:` placeholder rendering when opted out or unavailable.
@interface NvIosTextView : UITextView <NvContentBoxView>
@property (class, nonatomic, assign) BOOL nvUsePrivatePlaceholderApi;
@property (nonatomic, readonly) BOOL nvUsingPrivatePlaceholderApi;
- (void)setNvPlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color;
- (void)updateNvPlaceholderVisibility;
@end

NS_ASSUME_NONNULL_END

#endif

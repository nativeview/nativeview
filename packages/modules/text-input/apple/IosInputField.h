#pragma once

#import <nv/apple/support.h>

#if !TARGET_OS_OSX

@class NvAppleComponentHost;

NS_ASSUME_NONNULL_BEGIN

/// Single-line `nv.text_input` UIKit field: text, placeholder and editing lay out in the node's
/// CSS content box (border + padding), vertically centered there as a web `<input>` centers them.
@interface NvIosTextField : UITextField <NvContentBoxView>
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvKeyHost;
@end

/// Multiline `nv.text_input` UIKit text view: text and placeholder start at the CSS content box's top-left.
/// Uses UIKit's `setAttributedPlaceholder:` when `NV_ALLOW_PRIVATE_APIS` is enabled (default), and
/// falls back cleanly to zero-subview `drawRect:` placeholder rendering when disabled
/// (`-DNV_ALLOW_PRIVATE_APIS=0` or `NV_ALLOW_PRIVATE_APIS=0`) or unavailable.
@interface NvIosTextView : UITextView <NvContentBoxView>
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvKeyHost;
@property (nonatomic, readonly) BOOL nvUsingPrivatePlaceholderApi;
- (void)setNvPlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color;
- (void)updateNvPlaceholderVisibility;
@end

NS_ASSUME_NONNULL_END

#endif

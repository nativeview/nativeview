#pragma once

#import <nv/apple/support.h>

#if !TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Single-line `nv.text_input` UIKit field: text, placeholder and editing lay out in the node's
/// CSS content box (border + padding), vertically centered there as a web `<input>` centers them.
@interface NvIosTextField : UITextField <NvContentBoxView>
@end

/// Multiline `nv.text_input` UIKit text view: text and placeholder start at the CSS content box's top-left.
@interface NvIosTextView : UITextView <NvContentBoxView>
@property (nonatomic, readonly) UILabel *nvPlaceholderLabel;
- (void)setNvPlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color;
- (void)updateNvPlaceholderVisibility;
@end

NS_ASSUME_NONNULL_END

#endif

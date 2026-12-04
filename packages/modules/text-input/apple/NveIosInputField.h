#pragma once

#import "NveAppleSupport.h"

#if !TARGET_OS_OSX

NS_ASSUME_NONNULL_BEGIN

/// Single-line `nve.text_input` UIKit field: text, placeholder and editing lay out in the node's
/// CSS content box (border + padding), vertically centered there as a web `<input>` centers them.
@interface NveIosTextField : UITextField <NveContentBoxView>
@end

/// Multiline `nve.text_input` UIKit text view: text and placeholder start at the CSS content box's top-left.
@interface NveIosTextView : UITextView <NveContentBoxView>
@property (nonatomic, readonly) UILabel *nvePlaceholderLabel;
- (void)setNvePlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color;
- (void)updateNvePlaceholderVisibility;
@end

NS_ASSUME_NONNULL_END

#endif

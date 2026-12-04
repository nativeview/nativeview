#import "NvIosInputField.h"

#if !TARGET_OS_OSX

@implementation NvIosTextField {
  CGRect _nvContentBox;  // relative to the bounds; empty: the whole bounds
}

- (void)setNvContentBox:(CGRect)contentBox {
  if (CGRectEqualToRect(_nvContentBox, contentBox)) return;
  _nvContentBox = contentBox;
  [self setNeedsLayout];
  [self setNeedsDisplay];
}

- (CGRect)nvTextRectForBounds:(CGRect)bounds {
  return CGRectIsEmpty(_nvContentBox) ? bounds : CGRectOffset(_nvContentBox, bounds.origin.x, bounds.origin.y);
}

- (CGRect)textRectForBounds:(CGRect)bounds { return [self nvTextRectForBounds:bounds]; }
- (CGRect)placeholderRectForBounds:(CGRect)bounds { return [self nvTextRectForBounds:bounds]; }
- (CGRect)editingRectForBounds:(CGRect)bounds { return [self nvTextRectForBounds:bounds]; }

@end

@implementation NvIosTextView {
  NSLayoutConstraint *_placeholderTop;
  NSLayoutConstraint *_placeholderLeading;
  NSLayoutConstraint *_placeholderTrailing;
}

- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;  // CSS text starts at the content edge
    _nvPlaceholderLabel = [[UILabel alloc] initWithFrame:CGRectZero];
    _nvPlaceholderLabel.numberOfLines = 0;
    _nvPlaceholderLabel.userInteractionEnabled = NO;
    _nvPlaceholderLabel.translatesAutoresizingMaskIntoConstraints = NO;
    [self addSubview:_nvPlaceholderLabel];
    _placeholderTop = [_nvPlaceholderLabel.topAnchor constraintEqualToAnchor:self.topAnchor];
    _placeholderLeading = [_nvPlaceholderLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor];
    _placeholderTrailing =
        [_nvPlaceholderLabel.trailingAnchor constraintLessThanOrEqualToAnchor:self.frameLayoutGuide.trailingAnchor];
    [NSLayoutConstraint activateConstraints:@[ _placeholderTop, _placeholderLeading, _placeholderTrailing ]];
  }
  return self;
}

- (void)setNvContentBox:(CGRect)contentBox {
  const CGSize size = self.bounds.size;
  const UIEdgeInsets insets = CGRectIsEmpty(contentBox)
                                  ? UIEdgeInsetsZero
                                  : UIEdgeInsetsMake(CGRectGetMinY(contentBox), CGRectGetMinX(contentBox),
                                                     size.height - CGRectGetMaxY(contentBox),
                                                     size.width - CGRectGetMaxX(contentBox));
  if (UIEdgeInsetsEqualToEdgeInsets(self.textContainerInset, insets)) return;
  self.textContainerInset = insets;
  _placeholderTop.constant = insets.top;
  _placeholderLeading.constant = insets.left;
  _placeholderTrailing.constant = -insets.right;
}

- (void)setNvPlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color {
  _nvPlaceholderLabel.text = placeholder;
  _nvPlaceholderLabel.font = font;
  _nvPlaceholderLabel.textColor = [color colorWithAlphaComponent:0.45];
  [self updateNvPlaceholderVisibility];
}

- (void)updateNvPlaceholderVisibility {
  _nvPlaceholderLabel.hidden = (self.text.length > 0u) || (_nvPlaceholderLabel.text.length == 0u);
}

@end

#endif

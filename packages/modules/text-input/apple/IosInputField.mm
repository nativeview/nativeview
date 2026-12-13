#import "IosInputField.h"

#if !TARGET_OS_OSX

@implementation NvIosTextField {
  UIEdgeInsets _nvContentInsets;
}

- (void)setNvContentBox:(CGRect)contentBox {
  const CGSize size = self.bounds.size;
  const UIEdgeInsets insets = CGRectIsEmpty(contentBox)
                                  ? UIEdgeInsetsZero
                                  : UIEdgeInsetsMake(
                                        MAX(0.0, CGRectGetMinY(contentBox)),
                                        MAX(0.0, CGRectGetMinX(contentBox)),
                                        MAX(0.0, size.height - CGRectGetMaxY(contentBox)),
                                        MAX(0.0, size.width - CGRectGetMaxX(contentBox)));
  if (UIEdgeInsetsEqualToEdgeInsets(_nvContentInsets, insets)) return;
  _nvContentInsets = insets;
  [self setNeedsLayout];
  [self setNeedsDisplay];
}

- (CGRect)nvTextRectForBounds:(CGRect)bounds {
  if (UIEdgeInsetsEqualToEdgeInsets(_nvContentInsets, UIEdgeInsetsZero)) return bounds;
  const CGFloat left = MIN(_nvContentInsets.left, bounds.size.width);
  const CGFloat top = MIN(_nvContentInsets.top, bounds.size.height);
  const CGFloat width = MAX(0.0, bounds.size.width - _nvContentInsets.left - _nvContentInsets.right);
  const CGFloat height = MAX(0.0, bounds.size.height - _nvContentInsets.top - _nvContentInsets.bottom);
  return CGRectMake(bounds.origin.x + left, bounds.origin.y + top, width, height);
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

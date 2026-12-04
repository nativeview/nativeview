#import "NveIosInputField.h"

#if !TARGET_OS_OSX

@implementation NveIosTextField {
  CGRect _nveContentBox;  // relative to the bounds; empty: the whole bounds
}

- (void)setNveContentBox:(CGRect)contentBox {
  if (CGRectEqualToRect(_nveContentBox, contentBox)) return;
  _nveContentBox = contentBox;
  [self setNeedsLayout];
  [self setNeedsDisplay];
}

- (CGRect)nveTextRectForBounds:(CGRect)bounds {
  return CGRectIsEmpty(_nveContentBox) ? bounds : CGRectOffset(_nveContentBox, bounds.origin.x, bounds.origin.y);
}

- (CGRect)textRectForBounds:(CGRect)bounds { return [self nveTextRectForBounds:bounds]; }
- (CGRect)placeholderRectForBounds:(CGRect)bounds { return [self nveTextRectForBounds:bounds]; }
- (CGRect)editingRectForBounds:(CGRect)bounds { return [self nveTextRectForBounds:bounds]; }

@end

@implementation NveIosTextView {
  NSLayoutConstraint *_placeholderTop;
  NSLayoutConstraint *_placeholderLeading;
  NSLayoutConstraint *_placeholderTrailing;
}

- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;  // CSS text starts at the content edge
    _nvePlaceholderLabel = [[UILabel alloc] initWithFrame:CGRectZero];
    _nvePlaceholderLabel.numberOfLines = 0;
    _nvePlaceholderLabel.userInteractionEnabled = NO;
    _nvePlaceholderLabel.translatesAutoresizingMaskIntoConstraints = NO;
    [self addSubview:_nvePlaceholderLabel];
    _placeholderTop = [_nvePlaceholderLabel.topAnchor constraintEqualToAnchor:self.topAnchor];
    _placeholderLeading = [_nvePlaceholderLabel.leadingAnchor constraintEqualToAnchor:self.leadingAnchor];
    _placeholderTrailing =
        [_nvePlaceholderLabel.trailingAnchor constraintLessThanOrEqualToAnchor:self.frameLayoutGuide.trailingAnchor];
    [NSLayoutConstraint activateConstraints:@[ _placeholderTop, _placeholderLeading, _placeholderTrailing ]];
  }
  return self;
}

- (void)setNveContentBox:(CGRect)contentBox {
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

- (void)setNvePlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color {
  _nvePlaceholderLabel.text = placeholder;
  _nvePlaceholderLabel.font = font;
  _nvePlaceholderLabel.textColor = [color colorWithAlphaComponent:0.45];
  [self updateNvePlaceholderVisibility];
}

- (void)updateNvePlaceholderVisibility {
  _nvePlaceholderLabel.hidden = (self.text.length > 0u) || (_nvePlaceholderLabel.text.length == 0u);
}

@end

#endif

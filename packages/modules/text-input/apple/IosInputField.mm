#import "IosInputField.h"

#if !TARGET_OS_OSX
#import <objc/message.h>

#ifndef NV_APPLE_USE_PRIVATE_TEXTVIEW_PLACEHOLDER
#define NV_APPLE_USE_PRIVATE_TEXTVIEW_PLACEHOLDER 1
#endif

static BOOL gNvUsePrivatePlaceholderApi = (NV_APPLE_USE_PRIVATE_TEXTVIEW_PLACEHOLDER != 0) ? YES : NO;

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
  NSAttributedString *_nvPlaceholderAttr;
  BOOL _usingPrivatePlaceholder;
}

+ (BOOL)nvUsePrivatePlaceholderApi { return gNvUsePrivatePlaceholderApi; }
+ (void)setNvUsePrivatePlaceholderApi:(BOOL)enabled { gNvUsePrivatePlaceholderApi = enabled; }
- (BOOL)nvUsingPrivatePlaceholderApi { return _usingPrivatePlaceholder; }

- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;  // CSS text starts at the content edge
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
  if (!_usingPrivatePlaceholder) [self setNeedsDisplay];
}

- (void)setNvPlaceholder:(nullable NSString *)placeholder font:(UIFont *)font color:(UIColor *)color {
  NSAttributedString *attr = nil;
  if (placeholder != nil && placeholder.length > 0u) {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = self.textAlignment;
    attr = [[NSAttributedString alloc]
        initWithString:placeholder
            attributes:@{
              NSFontAttributeName: font,
              NSForegroundColorAttributeName: color,
              NSParagraphStyleAttributeName: ps,
            }];
  }
#if NV_APPLE_USE_PRIVATE_TEXTVIEW_PLACEHOLDER
  SEL privSel = NSSelectorFromString(@"setAttributedPlaceholder:");
  if (gNvUsePrivatePlaceholderApi && [self respondsToSelector:privSel]) {
    _usingPrivatePlaceholder = YES;
    _nvPlaceholderAttr = nil;
    ((void (*)(id, SEL, NSAttributedString *_Nullable))objc_msgSend)(self, privSel, attr);
    [self setNeedsDisplay];
    return;
  }
  if (_usingPrivatePlaceholder && [self respondsToSelector:privSel]) {
    ((void (*)(id, SEL, NSAttributedString *_Nullable))objc_msgSend)(self, privSel, nil);
  }
#endif
  _usingPrivatePlaceholder = NO;
  if ((_nvPlaceholderAttr == nil && attr == nil) ||
      (_nvPlaceholderAttr != nil && attr != nil && [_nvPlaceholderAttr isEqualToAttributedString:attr])) {
    return;
  }
  _nvPlaceholderAttr = attr;
  [self setNeedsDisplay];
}

- (void)updateNvPlaceholderVisibility {
  if (!_usingPrivatePlaceholder) [self setNeedsDisplay];
}

- (void)drawRect:(CGRect)rect {
  [super drawRect:rect];
  if (_usingPrivatePlaceholder || _nvPlaceholderAttr.length == 0u || self.text.length > 0u ||
      self.attributedText.length > 0u) {
    return;
  }
  const UIEdgeInsets ins = self.textContainerInset;
  const CGFloat pad = self.textContainer.lineFragmentPadding;
  const CGRect box = UIEdgeInsetsInsetRect(
      self.bounds, UIEdgeInsetsMake(ins.top, ins.left + pad, ins.bottom, ins.right + pad));
  if (box.size.width > 0.0 && box.size.height > 0.0) {
    [_nvPlaceholderAttr drawWithRect:box
                             options:NSStringDrawingUsesLineFragmentOrigin | NSStringDrawingUsesFontLeading
                             context:nil];
  }
}

@end

#endif

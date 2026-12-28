#import "IosInputField.h"

#if !TARGET_OS_OSX
#import <nv/apple/component_host.h>
#import <objc/message.h>
#include <nv/generated/nv_scene_facts.generated.hpp>
#include <nv/host/private_api.h>

namespace {

/// Dispatches hardware `UIPress` keys to the runtime ahead of UIKit editing actions; returns
/// `YES` when the app called `prevent_default()` (`NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT`).
BOOL nv_ios_press_prevented(NvAppleComponentHost *host, UIPress *press, BOOL down) {
  if (host == nil || press.key == nil) return NO;
  UIKey *uk = press.key;
  NSString *key = nil;
  NSString *code = nil;
  switch (uk.keyCode) {
    case UIKeyboardHIDUsageKeyboardTab: key = @"Tab"; code = @"Tab"; break;
    case UIKeyboardHIDUsageKeyboardReturnOrEnter:
    case UIKeyboardHIDUsageKeypadEnter: key = @"Enter"; code = @"Enter"; break;
    case UIKeyboardHIDUsageKeyboardEscape: {
      static NSString *const kCloseEscape =
          [[NSString alloc] initWithBytes:nv::host::CLOSE_KEY_ESCAPE.data()
                                   length:nv::host::CLOSE_KEY_ESCAPE.size()
                                 encoding:NSUTF8StringEncoding];
      key = kCloseEscape;
      code = kCloseEscape;
      break;
    }
    case UIKeyboardHIDUsageKeyboardDeleteOrBackspace: key = @"Backspace"; code = @"Backspace"; break;
    case UIKeyboardHIDUsageKeyboardDeleteForward: key = @"Delete"; code = @"Delete"; break;
    case UIKeyboardHIDUsageKeyboardLeftArrow: key = @"ArrowLeft"; code = @"ArrowLeft"; break;
    case UIKeyboardHIDUsageKeyboardRightArrow: key = @"ArrowRight"; code = @"ArrowRight"; break;
    case UIKeyboardHIDUsageKeyboardUpArrow: key = @"ArrowUp"; code = @"ArrowUp"; break;
    case UIKeyboardHIDUsageKeyboardDownArrow: key = @"ArrowDown"; code = @"ArrowDown"; break;
    case UIKeyboardHIDUsageKeyboardHome: key = @"Home"; code = @"Home"; break;
    case UIKeyboardHIDUsageKeyboardEnd: key = @"End"; code = @"End"; break;
    default: {
      const BOOL hasCmdCtrlAlt =
          (uk.modifierFlags & (UIKeyModifierCommand | UIKeyModifierControl | UIKeyModifierAlternate)) != 0;
      NSString *cand = (!hasCmdCtrlAlt && uk.characters.length > 0u) ? uk.characters : uk.charactersIgnoringModifiers;
      if (cand.length > 0u) key = cand;
      break;
    }
  }
  if (key == nil) return NO;
  uint32_t flags = NV_EVENT_FLAG_IN_TEXT_INPUT;
  if ((uk.modifierFlags & UIKeyModifierShift) != 0) flags |= NV_EVENT_FLAG_MOD_SHIFT;
  if ((uk.modifierFlags & UIKeyModifierControl) != 0) flags |= NV_EVENT_FLAG_MOD_CTRL;
  if ((uk.modifierFlags & UIKeyModifierAlternate) != 0) flags |= NV_EVENT_FLAG_MOD_ALT;
  if ((uk.modifierFlags & UIKeyModifierCommand) != 0) flags |= NV_EVENT_FLAG_MOD_META;
  const uint32_t disp =
      [host forwardKeyWithDisposition:key code:code keyCode:static_cast<uint32_t>(uk.keyCode) flags:flags down:down];
  if (uk.keyCode == UIKeyboardHIDUsageKeyboardEscape) {
    // Escape was already routed through the single runtime close-request path; consume whenever
    // non-pass-through on DOWN (and always suppress UP re-dispatch to parent ViewBase).
    return (!down || (disp & NV_INPUT_DISPOSITION_MASK) != NV_INPUT_DISPOSITION_PASS_THROUGH) ? YES : NO;
  }
  return down && (disp & NV_INPUT_DISPOSITION_MASK) == NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT ? YES : NO;
}

NSSet<UIPress *> * _Nullable nv_ios_filter_presses(
    id<UITextInput> field, NvAppleComponentHost * _Nullable host, NSSet<UIPress *> *presses, BOOL down) {
  if (field.markedTextRange == nil && host != nil) {
    NSMutableSet<UIPress *> *remaining = nil;
    for (UIPress *p in presses) {
      if (nv_ios_press_prevented(host, p, down)) {
        if (remaining == nil) remaining = [presses mutableCopy];
        [remaining removeObject:p];
      }
    }
    if (remaining != nil) return remaining.count > 0u ? remaining : nil;
  }
  return presses;
}

}  // namespace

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

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (auto *fwd = nv_ios_filter_presses(self, _nvKeyHost, presses, YES)) [super pressesBegan:fwd withEvent:event];
}

- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (auto *fwd = nv_ios_filter_presses(self, _nvKeyHost, presses, NO)) [super pressesEnded:fwd withEvent:event];
}

- (void)paste:(nullable id)sender {
  if (_nvKeyHost != nil && [_nvKeyHost forwardPasteFromPasteboardWithFlags:0u]) return;
  [super paste:sender];
}

@end

@implementation NvIosTextView {
  NSAttributedString *_nvPlaceholderAttr;
  BOOL _usingPrivatePlaceholder;
}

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
#if NV_ALLOW_PRIVATE_APIS
  SEL privSel = NSSelectorFromString(@"setAttributedPlaceholder:");
  if (nv_private_apis_allowed() && [self respondsToSelector:privSel]) {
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

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (auto *fwd = nv_ios_filter_presses(self, _nvKeyHost, presses, YES)) [super pressesBegan:fwd withEvent:event];
}

- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (auto *fwd = nv_ios_filter_presses(self, _nvKeyHost, presses, NO)) [super pressesEnded:fwd withEvent:event];
}

- (void)paste:(nullable id)sender {
  if (_nvKeyHost != nil && [_nvKeyHost forwardPasteFromPasteboardWithFlags:0u]) return;
  [super paste:sender];
}

@end

#endif

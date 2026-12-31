#import "KeyboardHolder.h"

#if !TARGET_OS_OSX

@implementation NvAppleKeyboardHolder {
  UIView *_heldInputView;
  UIView *_heldAccessoryView;
}

@synthesize keyboardType = _keyboardType;
@synthesize keyboardAppearance = _keyboardAppearance;
@synthesize returnKeyType = _returnKeyType;
@synthesize autocorrectionType = _autocorrectionType;
@synthesize spellCheckingType = _spellCheckingType;
@synthesize autocapitalizationType = _autocapitalizationType;
@synthesize secureTextEntry = _secureTextEntry;

- (instancetype)init {
  if ((self = [super initWithFrame:CGRectZero])) {
    self.userInteractionEnabled = NO;
    self.accessibilityElementsHidden = YES;
  }
  return self;
}

- (BOOL)isHolding { return self.isFirstResponder; }
- (BOOL)canBecomeFirstResponder { return YES; }
- (UIView *)inputView { return _heldInputView; }
- (UIView *)inputAccessoryView { return _heldAccessoryView; }

- (BOOL)hasText { return NO; }
- (void)insertText:(NSString *)text { (void)text; }
- (void)deleteBackward {}

- (void)takeKeyboardFrom:(UIView *)field {
  UIWindow *window = field.window;
  const BOOL isText = [field isKindOfClass:[UITextField class]] || [field isKindOfClass:[UITextView class]];
  if (window == nil || !isText || !field.isFirstResponder) return;
  // The same keyboard, so that UIKit has nothing to change yet.
  id<UITextInputTraits> traits = (id<UITextInputTraits>)field;
  _keyboardType = traits.keyboardType;
  _keyboardAppearance = traits.keyboardAppearance;
  _returnKeyType = traits.returnKeyType;
  _autocorrectionType = traits.autocorrectionType;
  _spellCheckingType = traits.spellCheckingType;
  _autocapitalizationType = traits.autocapitalizationType;
  _secureTextEntry = traits.isSecureTextEntry;
  _heldInputView = field.inputView;
  _heldAccessoryView = field.inputAccessoryView;
  self.successor = nil;
  [window addSubview:self];
  if (![self becomeFirstResponder]) [self letGo];
}

- (void)letGo {
  UIView *next = self.successor;
  self.successor = nil;
  if (self.isHolding && !(next.window != nil && [next becomeFirstResponder])) [self resignFirstResponder];
  [self removeFromSuperview];
  _heldInputView = nil;
  _heldAccessoryView = nil;
}

@end

#endif

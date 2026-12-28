#import "ViewBaseInternal.h"
#import "HostInternal.h"

#include <nv/generated/nv_scene_facts.generated.hpp>

/// The generated close-request key `Escape` ([INV:close-request-single-path]: never spelled here).
static NSString *NvEscapeKey() {
  static NSString *const key = nv::host::apple::nsstring_from_utf8_or_empty(nv::host::CLOSE_KEY_ESCAPE);
  return key;
}

/// W3C physical `KeyboardEvent.code` of the Escape key: the physical key, not the close-request
/// key value of `NvEscapeKey` (both are spelled `Escape`).
static NSString *NvEscapeCode() {
  static NSString *const code = @"Escape";
  return code;
}

#if TARGET_OS_OSX
static constexpr unsigned short kEscapeKeyCode = 53u;  // kVK_Escape

/// W3C `KeyboardEvent.code` of a macOS virtual key code (`kVK_*`, layout independent: the
/// physical key of a US layout), `nil` outside the table.
NSString *NvAppleW3cCode(unsigned short keyCode) {
  static NSString *const kCodes[128] = {
      @"KeyA", @"KeyS", @"KeyD", @"KeyF", @"KeyH", @"KeyG", @"KeyZ", @"KeyX", @"KeyC", @"KeyV",
      @"IntlBackslash", @"KeyB", @"KeyQ", @"KeyW", @"KeyE", @"KeyR", @"KeyY", @"KeyT", @"Digit1",
      @"Digit2", @"Digit3", @"Digit4", @"Digit6", @"Digit5", @"Equal", @"Digit9", @"Digit7",
      @"Minus", @"Digit8", @"Digit0", @"BracketRight", @"KeyO", @"KeyU", @"BracketLeft", @"KeyI",
      @"KeyP", @"Enter", @"KeyL", @"KeyJ", @"Quote", @"KeyK", @"Semicolon", @"Backslash", @"Comma",
      @"Slash", @"KeyN", @"KeyM", @"Period", @"Tab", @"Space", @"Backquote", @"Backspace", nil,
      nil /* kEscapeKeyCode: NvEscapeCode() */, @"MetaRight", @"MetaLeft", @"ShiftLeft",
      @"CapsLock", @"AltLeft", @"ControlLeft",
      @"ShiftRight", @"AltRight", @"ControlRight", @"Fn", @"F17", @"NumpadDecimal", nil,
      @"NumpadMultiply", nil, @"NumpadAdd", nil, @"NumLock", nil, nil, nil, @"NumpadDivide",
      @"NumpadEnter", nil, @"NumpadSubtract", @"F18", @"F19", @"NumpadEqual", @"Numpad0",
      @"Numpad1", @"Numpad2", @"Numpad3", @"Numpad4", @"Numpad5", @"Numpad6", @"Numpad7", @"F20",
      @"Numpad8", @"Numpad9", @"IntlYen", @"IntlRo", @"NumpadComma", @"F5", @"F6", @"F7", @"F3",
      @"F8", @"F9", @"Lang2", @"F11", @"Lang1", @"F13", @"F16", @"F14", nil, @"F10", @"ContextMenu",
      @"F12", nil, @"F15", @"Help", @"Home", @"PageUp", @"Delete", @"F4", @"End", @"F2", @"PageDown",
      @"F1", @"ArrowLeft", @"ArrowRight", @"ArrowDown", @"ArrowUp", nil};
  if (keyCode == kEscapeKeyCode) return NvEscapeCode();
  return keyCode < 128u ? kCodes[keyCode] : nil;
}

/// W3C `KeyboardEvent.key` of `event`: the named key of a non-printing key, else the typed text
/// (modifiers applied, like the browser), else `Unidentified`.
static NSString *NvW3cKey(NSEvent *event) {
  switch (event.keyCode) {
    case 36u:
    case 76u: return @"Enter";
    case 48u: return @"Tab";
    case 51u: return @"Backspace";
    case kEscapeKeyCode: return NvEscapeKey();
    case 117u: return @"Delete";
    case 115u: return @"Home";
    case 119u: return @"End";
    case 116u: return @"PageUp";
    case 121u: return @"PageDown";
    case 123u: return @"ArrowLeft";
    case 124u: return @"ArrowRight";
    case 125u: return @"ArrowDown";
    case 126u: return @"ArrowUp";
    default: break;
  }
  NSString *const code = NvAppleW3cCode(event.keyCode);
  if ([code hasPrefix:@"F"] && code.length <= 3u) return code;  // F1..F20
  auto is_printable = [](NSString *s) -> BOOL {
    if (s.length == 0u) return NO;
    const unichar ch = [s characterAtIndex:0];
    return ch >= 0x20u && !(ch >= 0xF700u && ch <= 0xF8FFu);
  };
  NSString *const text = event.characters;
  if (is_printable(text)) return text;
  // Control-chorded keys (e.g. Ctrl+K -> 0x0B) fall back to charactersIgnoringModifiers.
  NSString *const raw = event.charactersIgnoringModifiers;
  return is_printable(raw) ? raw : @"Unidentified";
}

static uint32_t NvKeyFlags(NSEvent *event) {
  const bool repeat = event.type == NSEventTypeKeyDown && event.ARepeat;
  return nv::apple::modifier_flags(event.modifierFlags) | (repeat ? NV_EVENT_FLAG_MOD_REPEAT : 0u);
}

static BOOL NvIsFieldEditorEditingShortcut(NSEvent *event, BOOL editable) {
  const NSEventModifierFlags mods = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
  if (!editable) {
    if ((mods & NSEventModifierFlagCommand) == 0u || (mods & NSEventModifierFlagOption) != 0u) {
      return NO;
    }
    switch (event.keyCode) {
      case 115u: case 119u: case 123u: case 124u: case 125u: case 126u:
        return YES;
      default:
        break;
    }
    NSString *const key = event.charactersIgnoringModifiers.lowercaseString;
    return [key isEqualToString:@"c"] || [key isEqualToString:@"a"];
  }
  if ((mods & NSEventModifierFlagControl) != 0u) return YES;
  if ((mods & NSEventModifierFlagCommand) == 0u || (mods & NSEventModifierFlagOption) != 0u) {
    return NO;
  }
  switch (event.keyCode) {
    case 36u: case 51u: case 76u: case 115u: case 117u: case 119u:
    case 123u: case 124u: case 125u: case 126u:
      return YES;
    default:
      break;
  }
  NSString *const key = event.charactersIgnoringModifiers.lowercaseString;
  return [key isEqualToString:@"c"] || [key isEqualToString:@"v"] || [key isEqualToString:@"x"] ||
         [key isEqualToString:@"a"] || [key isEqualToString:@"z"];
}
#endif

@implementation NvAppleComponentViewBase (Keyboard)

#if TARGET_OS_OSX
- (BOOL)_nvForwardKey:(NSEvent *)event down:(BOOL)down {
  return [_nvHost forwardKey:NvW3cKey(event)
                        code:NvAppleW3cCode(event.keyCode)
                     keyCode:event.keyCode
                       flags:NvKeyFlags(event)
                        down:down];
}

- (BOOL)_nvMatchLastKeyDown:(NSEvent *)event {
  if (!_nvHasLastKeyDown) return NO;
  return (_nvLastKeyDownEvent != nil && event == _nvLastKeyDownEvent) ||
         (event.timestamp > 0.0 && event.timestamp == _nvLastKeyDownTimestamp &&
          event.keyCode == _nvLastKeyDownKeyCode);
}

- (BOOL)_nvForwardKeyDownOnce:(NSEvent *)event alreadyHandled:(BOOL *)alreadyHandled {
  BOOL interceptedConsumed = NO;
  if ([_nvHost wasKeyDownAlreadyDispatched:event consumed:&interceptedConsumed]) {
    if (alreadyHandled != nullptr) *alreadyHandled = YES;
    return interceptedConsumed;
  }
  if ([self _nvMatchLastKeyDown:event]) {
    if (alreadyHandled != nullptr) *alreadyHandled = YES;
    return _nvLastKeyDownConsumed;
  }
  if (alreadyHandled != nullptr) *alreadyHandled = NO;
  const BOOL consumed = [self _nvForwardKey:event down:YES];
  _nvHasLastKeyDown = YES;
  _nvLastKeyDownEvent = event;
  _nvLastKeyDownTimestamp = event.timestamp;
  _nvLastKeyDownKeyCode = event.keyCode;
  _nvLastKeyDownConsumed = consumed;
  return consumed;
}

/// Every key reaching the surface (the focused node view or the root up the responder chain) is
/// forwarded to the runtime as a plain key to the focused node, then keeps its AppKit meaning.
/// Escape (the runtime closes the topmost escapable overlay) is consumed iff an open overlay owned
/// the close request at its first DOWN; otherwise it cancels like AppKit's `cancelOperation:`.
- (void)keyDown:(NSEvent *)event {
  BOOL alreadyHandled = NO;
  const BOOL consumed = [self _nvForwardKeyDownOnce:event alreadyHandled:&alreadyHandled];
  if (alreadyHandled) {
    if (!consumed) [super keyDown:event];
    return;
  }
  if (event.keyCode != kEscapeKeyCode) {
    if (!consumed) [super keyDown:event];
  } else if (!consumed) {
    if (self.onUnconsumedEscape != nil) {
      self.onUnconsumedEscape();
    } else {
      [self.nextResponder tryToPerform:@selector(cancelOperation:) with:self];
    }
  }
}

/// Forwards Cmd/Ctrl key equivalents to the runtime even outside text fields, returning YES iff
/// the runtime consumed the shortcut; skips Escape (handled by `keyDown:` / `cancelOperation:`),
/// preserves NSText field-editor editing & navigation chords, and deduplicates `keyDown:` re-entry.
- (BOOL)performKeyEquivalent:(NSEvent *)event {
  if (event.type == NSEventTypeKeyDown && event.keyCode != kEscapeKeyCode) {
    const NSEventModifierFlags mods = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    if ((mods & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0u) {
      NSResponder *const fr = self.window.firstResponder;
      if ([fr isKindOfClass:[NSText class]] &&
          NvIsFieldEditorEditingShortcut(event, ((NSText *)fr).isEditable)) {
        return [super performKeyEquivalent:event];
      }
      if ([self _nvForwardKeyDownOnce:event alreadyHandled:nullptr]) return YES;
    }
  }
  return [super performKeyEquivalent:event];
}

- (void)keyUp:(NSEvent *)event {
  if (![self _nvForwardKey:event down:NO] || event.keyCode != kEscapeKeyCode) [super keyUp:event];
}

/// `cancelOperation:` without an Escape key event (Cmd-. or a responder-chain action): one whole press.
- (void)cancelOperation:(id)sender {
  if (![_nvHost forwardCloseKeyPress:NvEscapeKey()]) {
    if (self.onUnconsumedEscape != nil) {
      self.onUnconsumedEscape();
    } else {
      [self.nextResponder tryToPerform:@selector(cancelOperation:) with:sender];
    }
  }
}
#else
/// Hardware Escape & Tab: Escape DOWN/UP routes to the runtime close-request path; Tab / Shift+Tab
/// traverses focus through `FocusTraversalPolicy` and traps inside an open modal.
- (BOOL)_nvHandleHardwarePresses:(NSSet<UIPress *> *)presses down:(BOOL)down {
  if (@available(iOS 13.4, *)) {
    for (UIPress *press in presses) {
      UIKey *key = press.key;
      if (key == nil) continue;
      if (key.keyCode == UIKeyboardHIDUsageKeyboardEscape) {
        if ([_nvHost isNativeTextInputFocused]) return NO;  // already owned by NvIosTextField / NvIosTextView
        return [_nvHost forwardKey:NvEscapeKey() code:NvEscapeCode() keyCode:0u flags:0u down:down];
      }
      if (down && key.keyCode == UIKeyboardHIDUsageKeyboardTab) {
        if ([_nvHost hasOpenModalOverlay]) return NO;  // handled once via `keyCommands` modal trap
        const UIKeyModifierFlags blocked = UIKeyModifierCommand | UIKeyModifierControl | UIKeyModifierAlternate;
        if ((key.modifierFlags & blocked) == 0) {
          return [_nvHost handleTabKeyReverse:(key.modifierFlags & UIKeyModifierShift) != 0];
        }
      }
    }
  }
  return NO;
}

- (NSArray<UIKeyCommand *> *)keyCommands {
  NSMutableArray<UIKeyCommand *> *cmds = [NSMutableArray arrayWithArray:[super keyCommands] ?: @[]];
  if ([_nvHost hasOpenModalOverlay]) {
    UIKeyCommand *tab = [UIKeyCommand keyCommandWithInput:@"\t"
                                            modifierFlags:0
                                                   action:@selector(_nvHandleTabKeyCommand:)];
    UIKeyCommand *shiftTab = [UIKeyCommand keyCommandWithInput:@"\t"
                                                 modifierFlags:UIKeyModifierShift
                                                        action:@selector(_nvHandleShiftTabKeyCommand:)];
    if (@available(iOS 15.0, *)) {
      tab.wantsPriorityOverSystemBehavior = YES;
      shiftTab.wantsPriorityOverSystemBehavior = YES;
    }
    [cmds addObject:tab];
    [cmds addObject:shiftTab];
  }
  if (_nvHost != nil && ![_nvHost isNativeTextInputFocused]) {
    UIKeyCommand *pasteCmd = [UIKeyCommand keyCommandWithInput:@"v"
                                                 modifierFlags:UIKeyModifierCommand
                                                        action:@selector(_nvHandlePasteKeyCommand:)];
    if (@available(iOS 15.0, *)) pasteCmd.wantsPriorityOverSystemBehavior = YES;
    [cmds addObject:pasteCmd];
  }
  return cmds;
}

- (void)_nvHandlePasteKeyCommand:(UIKeyCommand *)sender {
  (void)sender;
  if (_nvHost == nil || [_nvHost isNativeTextInputFocused]) return;
  const uint32_t disp = [_nvHost forwardKeyWithDisposition:@"v" code:@"KeyV" keyCode:0u flags:NV_EVENT_FLAG_MOD_META down:YES];
  if ((disp & NV_INPUT_DISPOSITION_MASK) == NV_INPUT_DISPOSITION_CONSUMED_PREVENT_DEFAULT) return;
  (void)[_nvHost forwardPasteFromPasteboardWithFlags:NV_EVENT_FLAG_MOD_META];
}

- (void)_nvHandleTabKeyCommand:(UIKeyCommand *)sender {
  (void)sender;
  (void)[_nvHost handleTabKeyReverse:NO];
}

- (void)_nvHandleShiftTabKeyCommand:(UIKeyCommand *)sender {
  (void)sender;
  (void)[_nvHost handleTabKeyReverse:YES];
}

- (void)pressesBegan:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvHandleHardwarePresses:presses down:YES]) [super pressesBegan:presses withEvent:event];
}

- (void)pressesEnded:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvHandleHardwarePresses:presses down:NO]) [super pressesEnded:presses withEvent:event];
}

- (void)pressesCancelled:(NSSet<UIPress *> *)presses withEvent:(UIPressesEvent *)event {
  if (![self _nvHandleHardwarePresses:presses down:NO]) [super pressesCancelled:presses withEvent:event];
}
#endif

@end

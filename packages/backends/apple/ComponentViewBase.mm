#import <nv/apple/component_view_base.h>
#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>

#include <nv/generated/nv_scene_facts.generated.hpp>

#include <cmath>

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

BOOL nv::apple::notify_responder_focus(BOOL ok, NvAppleComponentHost *host, uint32_t nodeId, BOOL focused) {
  if (ok && nodeId != 0u && host != nil && !host.isReconciling) {
    [host dispatchFocusOnNodeId:nodeId focused:focused];
  }
  return ok;
}

@implementation NvAppleNodePressRecognizer
@end

@implementation NvAppleContainerView
#if TARGET_OS_OSX
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent *)event { (void)event; return YES; }
- (BOOL)acceptsFirstResponder { return self.nvFocusable; }
- (BOOL)canBecomeKeyView { return self.nvFocusable && !self.isHiddenOrHasHiddenAncestor; }
- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}
- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}
- (NSView *)hitTest:(NSPoint)point {
  NSView *superview = self.superview;
  if (self.hidden || superview == nil) return nil;
  const BOOL inside = NSPointInRect(point, self.frame);  // both in the superview's coordinates
  if (!inside && nv::apple::clips_overflow(self)) return nil;
  const NSPoint local = [self convertPoint:point fromView:superview];
  if (!nv::apple::clip_path_contains_point(self.layer, local, self.bounds.size)) return nil;
  for (NSView *sub in self.subviews.reverseObjectEnumerator) {
    if (NSView *hit = [sub hitTest:local]) return hit;
  }
  return (inside && !self.nvVisibilityHidden && !self.nvPointerEventsNone) ? self : nil;
}
#else
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  if (!self.userInteractionEnabled || self.hidden) return nil;
  const BOOL inside = [self pointInside:point withEvent:event];
  if (!inside && nv::apple::clips_overflow(self)) return nil;
  if (!nv::apple::clip_path_contains_point(self.layer, point, self.bounds.size)) return nil;
  for (UIView *sub in self.subviews.reverseObjectEnumerator) {
    if (UIView *hit = [sub hitTest:[self convertPoint:point toView:sub] withEvent:event]) return hit;
  }
  return (inside && !self.nvVisibilityHidden && !self.nvPointerEventsNone) ? self : nil;
}

/// Hardware-keyboard / tvOS focus engine and programmatic non-text focus restoration.
- (BOOL)canBecomeFocused {
  return self.nvFocusable;
}

- (BOOL)canBecomeFirstResponder {
  return self.nvFocusable;
}

- (void)didUpdateFocusInContext:(UIFocusUpdateContext *)context
       withAnimationCoordinator:(UIFocusAnimationCoordinator *)coordinator {
  [super didUpdateFocusInContext:context withAnimationCoordinator:coordinator];
  if (context.nextFocusedView == self && context.previouslyFocusedView != self) {
    (void)nv::apple::notify_responder_focus(YES, self.nvFocusHost, self.nvNodeId, YES);
  } else if (context.previouslyFocusedView == self && context.nextFocusedView != self) {
    (void)nv::apple::notify_responder_focus(YES, self.nvFocusHost, self.nvNodeId, NO);
  }
}
#endif
@end

@implementation NvAppleComponentViewBase {
  NvAppleComponentHost *_nvHost;
#if TARGET_OS_OSX
  __weak NSEvent *_nvLastKeyDownEvent;
  NSTimeInterval _nvLastKeyDownTimestamp;
  unsigned short _nvLastKeyDownKeyCode;
  BOOL _nvHasLastKeyDown;
  BOOL _nvLastKeyDownConsumed;
#endif
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
#if TARGET_OS_OSX
    self.wantsLayer = YES;
#else
    if (@available(iOS 17.0, *)) {
      [self registerForTraitChanges:@[ [UITraitDisplayScale class] ]
                         withAction:@selector(_nvDisplayScaleDidChange)];
      [self registerForTraitChanges:@[ [UITraitPreferredContentSizeCategory class] ]
                         withAction:@selector(_nvContentSizeCategoryDidChange)];
    }
#endif
    _nvHost = [[NvAppleComponentHost alloc] initWithAdapter:self errorDomain:[self nvErrorDomain]];
    if (NvGetInterfaceFn iface = [self defaultNvGetInterface]) {
      (void)[_nvHost attachInterface:iface surfaceId:_nvHost.surfaceId];
    }
  }
  return self;
}

- (NvAppleComponentHost *)nvHost { return _nvHost; }
- (NSString *)nvErrorDomain { return @"io.github.nativeview.apple"; }
- (CGSize)nvDefaultSurfaceSize { return CGSizeMake(320.0, 240.0); }
- (nullable NvGetInterfaceFn)defaultNvGetInterface { return nullptr; }

- (CGFloat)nvCurrentDisplayScale {
#if TARGET_OS_OSX
  if (self.window != nil && self.window.backingScaleFactor > 0.0) return self.window.backingScaleFactor;
  if (NSScreen.mainScreen.backingScaleFactor > 0.0) return NSScreen.mainScreen.backingScaleFactor;
  return 2.0;
#else
  const CGFloat scale = self.traitCollection.displayScale;
  return scale > 0.0 ? scale : 2.0;
#endif
}

- (void)propagateBoundsToNvHost {
  CGSize size = self.bounds.size;
  if (size.width <= 0.0 || size.height <= 0.0) size = [self nvDefaultSurfaceSize];
  [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>([self nvCurrentDisplayScale])];
}

#if TARGET_OS_OSX
- (void)setFrameSize:(NSSize)newSize {
  [super setFrameSize:newSize];
  [self propagateBoundsToNvHost];
}

- (void)viewDidChangeBackingProperties {
  [super viewDidChangeBackingProperties];
  const CGFloat scale = [self nvCurrentDisplayScale];
  if (self.layer != nil) self.layer.contentsScale = scale;
  [self propagateBoundsToNvHost];
}

- (void)viewDidMoveToWindow {
  [super viewDidMoveToWindow];
  if (self.window != nil) {
    const CGFloat scale = [self nvCurrentDisplayScale];
    if (self.layer != nil) self.layer.contentsScale = scale;
    [self propagateBoundsToNvHost];
  }
}

static constexpr unsigned short kEscapeKeyCode = 53u;  // kVK_Escape

/// W3C `KeyboardEvent.code` of a macOS virtual key code (`kVK_*`, layout independent: the
/// physical key of a US layout), `nil` outside the table.
static NSString *NvW3cCode(unsigned short keyCode) {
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
  NSString *const code = NvW3cCode(event.keyCode);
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
  const NSEventModifierFlags m = event.modifierFlags;
  uint32_t flags = 0u;
  if ((m & NSEventModifierFlagCommand) != 0u) flags |= NV_EVENT_FLAG_MOD_META;
  if ((m & NSEventModifierFlagControl) != 0u) flags |= NV_EVENT_FLAG_MOD_CTRL;
  if ((m & NSEventModifierFlagShift) != 0u) flags |= NV_EVENT_FLAG_MOD_SHIFT;
  if ((m & NSEventModifierFlagOption) != 0u) flags |= NV_EVENT_FLAG_MOD_ALT;
  if (event.type == NSEventTypeKeyDown && event.ARepeat) flags |= NV_EVENT_FLAG_MOD_REPEAT;
  return flags;
}

- (BOOL)_nvForwardKey:(NSEvent *)event down:(BOOL)down {
  return [_nvHost forwardKey:NvW3cKey(event)
                        code:NvW3cCode(event.keyCode)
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

static BOOL NvIsFieldEditorEditingShortcut(NSEvent *event) {
  const NSEventModifierFlags mods = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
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

/// Forwards Cmd/Ctrl key equivalents to the runtime even outside text fields, returning YES iff
/// the runtime consumed the shortcut; skips Escape (handled by `keyDown:` / `cancelOperation:`),
/// preserves NSText field-editor editing & navigation chords, and deduplicates `keyDown:` re-entry.
- (BOOL)performKeyEquivalent:(NSEvent *)event {
  if (event.type == NSEventTypeKeyDown && event.keyCode != kEscapeKeyCode) {
    const NSEventModifierFlags mods = event.modifierFlags & NSEventModifierFlagDeviceIndependentFlagsMask;
    if ((mods & (NSEventModifierFlagCommand | NSEventModifierFlagControl)) != 0u) {
      NSResponder *const fr = self.window.firstResponder;
      if ([fr isKindOfClass:[NSText class]] && NvIsFieldEditorEditingShortcut(event)) {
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
- (void)_nvDisplayScaleDidChange {
  const CGFloat scale = [self nvCurrentDisplayScale];
  self.contentScaleFactor = scale;
  [self propagateBoundsToNvHost];
}

- (void)_nvContentSizeCategoryDidChange {
  [_nvHost invalidateForDynamicTypeChange];
}

#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Wdeprecated-declarations"
- (void)traitCollectionDidChange:(nullable UITraitCollection *)previousTraitCollection {
  [super traitCollectionDidChange:previousTraitCollection];
  if (@available(iOS 17.0, *)) return;
  if (previousTraitCollection == nil) return;
  if (previousTraitCollection.displayScale != self.traitCollection.displayScale) [self _nvDisplayScaleDidChange];
  if (![previousTraitCollection.preferredContentSizeCategory
          isEqualToString:self.traitCollection.preferredContentSizeCategory]) {
    [self _nvContentSizeCategoryDidChange];
  }
}
#pragma clang diagnostic pop

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) {
    [self _nvDisplayScaleDidChange];
  }
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [self propagateBoundsToNvHost];
}

/// Hardware Escape & Tab: Escape DOWN/UP routes to the runtime close-request path; Tab / Shift+Tab
/// traverses focus through `FocusTraversalPolicy` and traps inside an open modal.
- (BOOL)_nvHandleHardwarePresses:(NSSet<UIPress *> *)presses down:(BOOL)down {
  if (@available(iOS 13.4, *)) {
    for (UIPress *press in presses) {
      UIKey *key = press.key;
      if (key == nil) continue;
      if (key.keyCode == UIKeyboardHIDUsageKeyboardEscape) {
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
  return cmds;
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

- (uint32_t)nvSurfaceId { return _nvHost.surfaceId; }
- (uint32_t)nvNodeCount { return _nvHost.nodeCount; }
- (uint32_t)nvLastReconciledDirtyCount { return _nvHost.lastReconciledDirtyCount; }
- (uint32_t)nvLastReconciledRemovedCount { return _nvHost.lastReconciledRemovedCount; }
- (BOOL)isPaired { return _nvHost.isPaired; }
- (BOOL)isPairedConnected { return _nvHost.isPairedConnected; }
- (BOOL)hasReplayedFrame0 { return _nvHost.hasReplayedFrame0; }

- (BOOL)attachNvInterface:(NvGetInterfaceFn)getInterface surfaceId:(uint32_t)surfaceId {
  [self propagateBoundsToNvHost];
  return [_nvHost attachInterface:getInterface surfaceId:surfaceId];
}

- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId {
  return [self attachNvSymbol:symbol surfaceId:surfaceId error:nil];
}

- (BOOL)attachNvSymbol:(NSString *)symbol surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost attachSymbol:symbol surfaceId:surfaceId error:error];
}

- (BOOL)loadNvDylibAtPath:(NSString *)dylibPath surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [NSError errorWithDomain:[self nvErrorDomain] code:3 userInfo:@{NSLocalizedDescriptionKey : @"libnv_runtime is not linked"}];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost loadDylibAtPath:dylibPath surfaceId:surfaceId error:error];
}

- (BOOL)reloadNvDylibAtPath:(NSString *)dylibPath error:(NSError **)error {
  return [_nvHost reloadDylibAtPath:dylibPath error:error];
}

- (BOOL)connectPairedEndpoint:(NSString *)uri token:(NSString *)token surfaceId:(uint32_t)surfaceId error:(NSError **)error {
  [self propagateBoundsToNvHost];
  return [_nvHost connectPairedEndpoint:uri token:token surfaceId:surfaceId error:error];
}

- (void)disconnectPaired { [_nvHost disconnectPaired]; }

- (void)teardownNvSession {
  self.onNvEvent = nil;
  self.onNvEventBytes = nil;
  self.onNvIntrinsicSizeInvalidated = nil;
  self.onUnconsumedEscape = nil;
  [_nvHost teardownSession];
}

- (NSError *)_nvMissingRuntimeError {
  return [NSError errorWithDomain:[self nvErrorDomain]
                             code:static_cast<NSInteger>(NV_RUNTIME_UNSUPPORTED)
                         userInfo:@{
                           NSLocalizedDescriptionKey : @"libnv_runtime is not linked",
                           NvAppleRuntimeStatusErrorKey : @(static_cast<NSInteger>(NV_RUNTIME_UNSUPPORTED)),
                         }];
}

- (BOOL)saveFrame0ToPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  return [_nvHost saveFrame0ToPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromPath:(NSString *)path appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost bootFrame0FromPath:path appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)bootFrame0FromBytes:(NSData *)envelope appBuildId:(uint64_t)appBuildId envHash:(uint64_t)envHash error:(NSError **)error {
  if (_nvHost == nil) {
    if (error) *error = [self _nvMissingRuntimeError];
    return NO;
  }
  [self propagateBoundsToNvHost];
  return [_nvHost bootFrame0FromBytes:envelope appBuildId:appBuildId envHash:envHash error:error];
}

- (BOOL)applyPropsDictionary:(NSDictionary<NSString *, id> *)props { return [_nvHost applyPropsDictionary:props]; }
- (BOOL)applyNvPropsBytes:(NSData *)nvBinMapBytes { return [_nvHost applyPropsBytes:nvBinMapBytes]; }

- (void)dispatchNvCustomEvent:(NSString *)eventName payloadBytes:(nullable NSData *)payloadBytes {
  [_nvHost dispatchCustomEvent:eventName payloadBytes:payloadBytes onNodeId:0u flags:NV_EVENT_FLAG_NO_BUBBLE];
}

- (BOOL)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight outSize:(CGSize *)outSize {
  if (_nvHost == nil || outSize == nullptr) return NO;
  return [_nvHost measureSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:outSize];
}

- (CGSize)measureNvSurfaceWithMaxWidth:(CGFloat)maxWidth maxHeight:(CGFloat)maxHeight {
  CGSize out = CGSizeZero;
  if ([self measureNvSurfaceWithMaxWidth:maxWidth maxHeight:maxHeight outSize:&out]) return out;
#if TARGET_OS_OSX
  return NSMakeSize(NSViewNoIntrinsicMetric, NSViewNoIntrinsicMetric);
#else
  return CGSizeMake(UIViewNoIntrinsicMetric, UIViewNoIntrinsicMetric);
#endif
}

- (void)renderNvFrame { [_nvHost renderFrame]; }
- (void)drainNvEmittedEvents { [_nvHost drainEmittedEvents]; }

- (void)simulatePressOnNodeId:(uint32_t)nodeId atPoint:(CGPoint)point {
  [_nvHost dispatchPressOnNodeId:nodeId x:static_cast<float>(point.x) y:static_cast<float>(point.y)];
}

- (nullable NvAppleBasePlatformView *)nativeViewForNodeId:(uint32_t)nodeId { return [_nvHost nativeViewForNodeId:nodeId]; }

- (void)registerTablePlugin:(std::shared_ptr<nv::apple::ComponentPlugin>)plugin {
  [_nvHost registerTablePlugin:std::move(plugin)];
}

- (void)handleNvEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  if (self.onNvEvent) self.onNvEvent(eventName, payload);
}

- (void)handleNvEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  if (self.onNvEventBytes) self.onNvEventBytes(eventName, payloadBytes);
}

#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
- (void)updateLayoutMetrics:(const facebook::react::LayoutMetrics &)layoutMetrics
           oldLayoutMetrics:(const facebook::react::LayoutMetrics &)oldLayoutMetrics {
  [super updateLayoutMetrics:layoutMetrics oldLayoutMetrics:oldLayoutMetrics];
  const auto &size = layoutMetrics.frame.size;
  [_nvHost updateSurfaceWidth:static_cast<float>(size.width)
                        height:static_cast<float>(size.height)
                   scaleFactor:static_cast<float>(layoutMetrics.pointScaleFactor)];
}

- (void)prepareForRecycle {
  [super prepareForRecycle];
  [_nvHost clearNativeNodeViews];
}
#endif

#pragma mark - NvAppleComponentViewAdapter (shared)

- (NvPlatformView *)nvHostRootView { return self; }

- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [self handleNvEvent:eventName payload:payload];
}

- (void)nvEmitEvent:(NSString *)eventName payloadBytes:(NSData *)payloadBytes {
  [self handleNvEvent:eventName payloadBytes:payloadBytes];
}

- (BOOL)nvWantsEventPayloadDictionary {
  if (self.onNvEvent != nil) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payload:)] !=
         [NvAppleComponentViewBase instanceMethodForSelector:@selector(handleNvEvent:payload:)];
}

- (BOOL)nvWantsEventPayloadBytes {
  if (self.onNvEventBytes != nil) return YES;
  return [self methodForSelector:@selector(handleNvEvent:payloadBytes:)] !=
         [NvAppleComponentViewBase instanceMethodForSelector:@selector(handleNvEvent:payloadBytes:)];
}

- (void)nvIntrinsicSizeDidInvalidate {
  [self invalidateIntrinsicContentSize];
  if (self.onNvIntrinsicSizeInvalidated != nil) {
    self.onNvIntrinsicSizeInvalidated();
  }
}

- (NvPlatformView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  (void)node;
  return [[NvPlatformView alloc] initWithFrame:CGRectZero];
}

- (void)nvUpdateNativeView:(NvPlatformView *)view forNode:(const nv::apple::NodeView &)node {
#if TARGET_OS_OSX
  view.wantsLayer = YES;
#endif
  view.hidden = node.style.display_none ? YES : NO;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    NvAppleContainerView *c = (NvAppleContainerView *)view;
    c.nvVisibilityHidden = !node.style.visible;
    c.nvPointerEventsNone = node.style.pointer_events_none;
  }
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size);
  nv::apple::apply_node_accessibility(view, node.kind, node.semantics);
}

@end
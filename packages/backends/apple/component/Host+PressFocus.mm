#import "HostInternal.h"
#import <nv/apple/component_view_base.h>

// A press outside of what people edit ends the edit, as in a browser. `nv::host::FocusPress` finds the press and
// `nv::host::press_focus_target` where the focus goes ([INV:press-focus-conformance]). AppKit keeps the focus where it is
// when people click an empty place, and UIKit always does.
//
// On a phone, the app may answer the press of a finger with another field: a cell of a table becomes its editor. The keyboard
// then stays where it is (`NvAppleKeyboardHolder`).

namespace {

BOOL is_inside(NvPlatformView *_Nullable view, NvPlatformView *_Nullable ancestor) {
  if (view == nil || ancestor == nil) return NO;
#if TARGET_OS_OSX
  return [view isDescendantOf:ancestor];
#else
  return [view isDescendantOfView:ancestor];
#endif
}

/// Whether the OS itself gives `owner` the focus for a press that hit `view`. A field that gets it from UIKit takes over the
/// keyboard of the last one.
BOOL takes_focus_itself(NvPlatformView *_Nullable view, NvPlatformView *owner) {
  if (!is_inside(view, owner)) return NO;
#if TARGET_OS_OSX
  return view.acceptsFirstResponder;
#else
  for (UIView *v = view; v != owner.superview; v = v.superview) {
    if ([v isKindOfClass:[UITextField class]]) {
      UITextField *field = (UITextField *)v;
      if (!field.enabled) return NO;
      return ![field.delegate respondsToSelector:@selector(textFieldShouldBeginEditing:)] ||
             [field.delegate textFieldShouldBeginEditing:field];
    }
    if ([v isKindOfClass:[UITextView class]]) return ((UITextView *)v).editable;
  }
  return NO;
#endif
}

}  // namespace

@implementation NvAppleComponentHost (PressFocus)

- (uint32_t)_dispatchFocusPress:(const nv::host::FocusPress::Sample &)sample
                         inView:(nullable NvPlatformView *)view
                           send:(uint32_t (^_Nullable)(void))send {
  uint32_t outcome = 0u;
  const uint32_t answer = nv::host::dispatch_focus_press(
      _focusPress, sample, _session, nullptr, [self] { return [self _focusedNodeId]; },
      [&](uint32_t node) {
        // Nothing to end. AppKit gives the focus to what people click, and UIKit to a field.
        if ([self _focusedNodeId] == 0u) return;
        if (send == nil) [self _holdLayoutForThisTurn];
        [self _movePressFocusToNodeId:node inView:view isPassedOn:(outcome & NV_POINTER_OUTCOME_CLAIMED) == 0u];
      },
      [&] {
        if (send != nil && !_tornDown) outcome = send();
        return outcome;
      });
#if !TARGET_OS_OSX
  if (send != nil) [self _letKeyboardGo];
#endif
  return answer;
}

- (void)_noteNativePointerKind:(NvInteractionEvent)kind
                         point:(CGPoint)point
                        inView:(nullable NvPlatformView *)view
                     pointerId:(uint32_t)pointerId
                   pointerType:(uint8_t)pointerType
                   timestampUs:(uint64_t)timestampUs {
  if (_tornDown || !_appAttached || _reconciling) return;
  const nv::host::FocusPress::Sample sample{static_cast<uint8_t>(kind), pointerId, pointerType, 0u,
                                            static_cast<float>(point.x), static_cast<float>(point.y), timestampUs};
  (void)[self _dispatchFocusPress:sample inView:view send:nil];
}

/// The OS gives the event to the native control after this. The app answers the blur, and lists scroll back with the keyboard,
/// once the control has seen that the finger is on it.
- (void)_holdLayoutForThisTurn {
  if (_isLayoutHeld) return;
  _isLayoutHeld = YES;
  [self _deferToNextTurn:^(NvAppleComponentHost *host) {
    host->_isLayoutHeld = NO;
#if !TARGET_OS_OSX
    [host _letKeyboardGo];
#endif
  }];
}

#if !TARGET_OS_OSX
/// Ends the edit of `field`, and the keyboard stays until `_letKeyboardGo`.
- (void)_holdKeyboardOfField:(UIView *)field {
  if (_keyboardHolder == nil) _keyboardHolder = [[NvAppleKeyboardHolder alloc] init];
  const BOOL wasHeld = _isLayoutHeld;
  _isLayoutHeld = YES;  // A field that the app opens in answer to the blur takes the keyboard from the holder.
  [_keyboardHolder takeKeyboardFrom:field];
  _isLayoutHeld = wasHeld;
  if (_keyboardHolder.isHolding) [self renderFrame];
}

/// Shows what the app has answered to the press. If no field is being edited then, the keyboard goes.
- (void)_letKeyboardGo {
  if (_keyboardHolder.superview == nil) return;
  [self renderFrame];
  const BOOL wasReconciling = _reconciling;
  if (_keyboardHolder.successor != nil) _reconciling = YES;  // The app knows of this focus already.
  [_keyboardHolder letGo];
  _reconciling = wasReconciling;
}

- (BOOL)_makeFirstResponder:(UIView *)view {
  if (!view.canBecomeFirstResponder) return NO;
  if (!_keyboardHolder.isHolding) return [view becomeFirstResponder];
  if (view.window == nil) return NO;
  _keyboardHolder.successor = view;
  return YES;
}
#endif

/// Moves the focus to `nodeId` (0: nowhere) for a press that hit `view`. `isPassedOn`: the OS handles the press as well.
- (void)_movePressFocusToNodeId:(uint32_t)nodeId inView:(nullable NvPlatformView *)view isPassedOn:(BOOL)isPassedOn {
  const uint32_t current = [self _focusedNodeId];
  if (_reconciling || _tornDown) return;
  // The clear button of a field and the handles of its selection are the field, also where they reach out of it.
  if ([_reconciler isPluginNodeId:current] && is_inside(view, [_reconciler nativeViewForNodeId:current])) return;
  NvPlatformView *owner = [_reconciler nativeViewForNodeId:nodeId];
  if (isPassedOn && owner != nil && takes_focus_itself(view, owner)) {
#if !TARGET_OS_OSX
    // The field tells the app that it has the focus. What had it without a responder does not know.
    if ([_reconciler focusedPluginNodeId] == 0u) {
      [self _clearVirtualFocus];
      [self _setTrackedFocusNodeId:0u];
    }
#endif
    return;
  }
#if !TARGET_OS_OSX
  [self _holdKeyboardOfField:[_reconciler nativeViewForNodeId:current]];
#endif
  // VoiceOver stays where people have pressed, so this does not go through `_focusView:`.
  if (nodeId != 0u && (owner != nil ? [self _giveFocusToView:owner] : [self _focusVirtualNodeId:nodeId])) return;
  (void)[self _giveFocusToView:nil];
}

@end

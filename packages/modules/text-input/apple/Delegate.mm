#import "Delegate.h"

@implementation NvAppleTextInputDelegate {
  std::weak_ptr<nv::text_input::apple::TextInputPluginState> _state;
  uint32_t _nodeId;
#if TARGET_OS_OSX
  __weak NSTextField *_observedField;
  __weak NSTextView *_observedEditor;
  __weak NSUndoManager *_observedHistory;
  bool _endingEditing;
  std::optional<NSUInteger> _unmarkedLength;
#endif
}

- (instancetype)initWithState:(std::weak_ptr<nv::text_input::apple::TextInputPluginState>)state
                       nodeId:(uint32_t)nodeId {
  if ((self = [super init])) {
    _state = std::move(state);
    _nodeId = nodeId;
  }
  return self;
}

- (void)dealloc {
#if TARGET_OS_OSX
  [self _stopObservingFieldEditor];
#endif
}

- (void)invalidate {
#if TARGET_OS_OSX
  [self _stopObservingFieldEditor];
#endif
  _state.reset();
  _nodeId = 0u;
}

- (void)notifyFocus:(BOOL)focused {
  if (const auto st = _state.lock(); st && _nodeId != 0u) st->handle_focus(_nodeId, focused);
}

#if TARGET_OS_OSX

- (void)_stopObservingFieldEditor {
  NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
  [center removeObserver:self name:NSTextViewDidChangeSelectionNotification object:_observedEditor];
  [center removeObserver:self name:NSUndoManagerDidUndoChangeNotification object:_observedHistory];
  [center removeObserver:self name:NSUndoManagerDidRedoChangeNotification object:_observedHistory];
  _unmarkedLength.reset();
  _observedHistory = nil;
  _observedEditor = nil;
  _observedField = nil;
}

- (void)nvInputFieldDidAttachEditor:(NSTextField *)field {
  NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
  if (editor == nil || _nodeId == 0u || _endingEditing) return;
  NSUndoManager *history = editor.undoManager;
  const bool attached = editor == _observedEditor && field == _observedField;
  if (attached && history == _observedHistory) return;
  [self _stopObservingFieldEditor];
  _observedField = field;
  _observedEditor = editor;
  _observedHistory = history;
  NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
  [center addObserver:self selector:@selector(_selectionChanged:)
                 name:NSTextViewDidChangeSelectionNotification object:editor];
  if (history != nil) {
    [center addObserver:self selector:@selector(_historyChanged:)
                   name:NSUndoManagerDidUndoChangeNotification object:history];
    [center addObserver:self selector:@selector(_historyChanged:)
                   name:NSUndoManagerDidRedoChangeNotification object:history];
  }
  if (!attached) {
    if (const auto st = _state.lock()) st->handle_editor_attached(_nodeId, field);
  }
}

- (void)controlTextDidBeginEditing:(NSNotification *)note {
  // A field editor may acquire its undo manager only on the first mutation.
  [self nvInputFieldDidAttachEditor:note.object];
}

- (void)controlTextDidEndEditing:(NSNotification *)note {
  if (note.object != _observedField) return;
  // AppKit confirms marked text while it tears down the editor. Resolve that
  // composition after the cell takes its text back, ignoring transient edits.
  _endingEditing = true;
  [self _stopObservingFieldEditor];
}

- (void)nvInputFieldDidDetachEditor:(NSTextField *)field {
  if (_observedField != nil && field != _observedField) return;
  [self _stopObservingFieldEditor];
  _endingEditing = false;
  [self notifyFocus:NO];
}

- (void)_editField:(NSTextField *)field editor:(NSTextView *)editor {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  if (_endingEditing) {
    // The final confirmation on blur belongs to the user unless a deferred
    // app reset will replace it as soon as the editor detaches.
    const auto node = st->nodes.find(_nodeId);
    if (node == st->nodes.end() || node->second.controlled.has_pending_publish()) return;
  }
  NSString *text = nv::text_input::apple::read_text_input_value(field);
  const NSRange range = editor.markedRange;
  const BOOL marked = editor.hasMarkedText || range.length > 0;
  NSString *preedit = nil;
  std::optional<nv::text_input::TextSelection> selection;
  if (marked) {
    // TextKit first signals the new string with the *previous* marked range,
    // then signals the corrected range. Text outside the preedit stays put.
    if (range.length == 0) {
      if (st->is_composing(_nodeId)) {
        // On cancellation hasMarkedText clears after the last notification.
        __weak NvAppleTextInputDelegate *weakSelf = self;
        __weak NSTextView *weakEditor = editor;
        dispatch_async(dispatch_get_main_queue(), ^{
          [weakSelf _finishCancelledPreedit:weakEditor];
        });
      }
      return;
    }
    const NSUInteger length = editor.string.length;
    if (range.location > length || range.length > length - range.location) return;
    if (editor == _observedEditor) {
      const NSUInteger outside = length - range.length;
      if (st->is_composing(_nodeId) && _unmarkedLength && *_unmarkedLength != outside) return;
      _unmarkedLength = outside;
    }
    preedit = [editor.string substringWithRange:range];
  } else {
    _unmarkedLength.reset();
    if (editor != nil) {
      selection = nv::text_input::apple::utf8_selection_from_nsrange(text.UTF8String ?: "", editor.selectedRange);
    }
  }
  st->handle_edit(_nodeId, text, marked, preedit, selection);
}

- (void)_finishCancelledPreedit:(NSTextView *)editor {
  NSTextField *field = _observedField;
  if (editor == nil || editor != _observedEditor || field.currentEditor != editor || editor.hasMarkedText) return;
  if (const auto st = _state.lock(); st && st->is_composing(_nodeId)) [self _editField:field editor:editor];
}

- (void)_historyChanged:(NSNotification *)note {
  NSTextView *editor = _observedEditor;
  NSTextField *field = _observedField;
  if (editor == nil || field.currentEditor != editor || note.object != editor.undoManager) return;
  [self _editField:field editor:editor];
}

- (void)_selectionChanged:(NSNotification *)note {
  NSTextView *editor = _observedEditor;
  NSTextField *field = _observedField;
  if (editor == nil || field.currentEditor != editor || note.object != editor) return;
  const auto st = _state.lock();
  if (!st) return;
  if (editor.hasMarkedText || editor.markedRange.length > 0 || st->is_composing(_nodeId)) {
    [self _editField:field editor:editor];
    return;
  }
  const std::string_view text = editor.string.UTF8String ?: "";
  const auto selection = nv::text_input::apple::utf8_selection_from_nsrange(text, editor.selectedRange);
  st->handle_selection_change(_nodeId, text, selection, NO);
}

- (void)controlTextDidChange:(NSNotification *)note {
  if (![note.object isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = note.object;
  id editor = note.userInfo[@"NSFieldEditor"] ?: field.currentEditor;
  [self _editField:field editor:[editor isKindOfClass:[NSTextView class]] ? editor : nil];
}

- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)commandSelector {
  if (commandSelector != @selector(insertNewline:) || ![control isKindOfClass:[NSTextField class]] || _nodeId == 0u) {
    return NO;
  }
  NSTextField *field = (NSTextField *)control;
  if (!field.usesSingleLineMode || !field.editable || !field.enabled) return NO;
  const auto st = _state.lock();
  if (!st) return NO;
  const BOOL hasMarked = textView != nil && (textView.hasMarkedText || textView.markedRange.length > 0);
  NSString *fieldText = nv::text_input::apple::read_text_input_value(field);
  std::optional<nv::text_input::TextSelection> sel;
  if (textView != nil && !hasMarked) {
    const std::string utf8 = fieldText.UTF8String ?: "";
    sel = nv::text_input::apple::utf8_selection_from_nsrange(utf8, textView.selectedRange);
  }
  return st->handle_submit(_nodeId, fieldText, hasMarked, sel);
}

#else

- (BOOL)_shouldAllowEditForInput:(UIView<UITextInput> *)input
                     currentText:(nullable NSString *)currentText
                           range:(NSRange)range
                     replacement:(NSString *)replacement {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u || st->is_read_only_or_disabled(_nodeId)) return NO;
  return nv::text_input::apple::should_allow_text_input_replacement(
      currentText, range, replacement, st->max_length_of(_nodeId), input.markedTextRange != nil);
}

- (BOOL)textFieldShouldBeginEditing:(UITextField *)textField {
  (void)textField;
  const auto st = _state.lock();
  return st && _nodeId != 0u && !st->is_read_only_or_disabled(_nodeId);
}

- (BOOL)textField:(UITextField *)textField
    shouldChangeCharactersInRange:(NSRange)range
                replacementString:(NSString *)string {
  return [self _shouldAllowEditForInput:textField currentText:textField.text range:range replacement:string];
}

- (void)handleTextFieldChanged:(UITextField *)field {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  UITextRange *marked = field.markedTextRange;
  NSString *markedText = marked != nil ? [field textInRange:marked] : nil;
  NSString *curText = field.text ?: @"";
  std::optional<nv::text_input::TextSelection> sel;
  if (marked == nil) {
    const std::string utf8 = curText.UTF8String ?: "";
    sel = nv::text_input::apple::read_text_input_selection(field, utf8);
  }
  st->handle_edit(_nodeId, curText, marked != nil, markedText, sel);
}

/// Shared `UITextField` / `UITextView` begin-editing: focus, then any selection queued while unfocused.
- (void)_didBeginEditingInput:(UIView<UITextInput> *)input {
  [self notifyFocus:YES];
  if (const auto st = _state.lock(); st && _nodeId != 0u) {
    st->apply_pending_selection_if_needed(_nodeId, input, input.markedTextRange != nil);
  }
}

- (void)textFieldDidBeginEditing:(UITextField *)textField {
  [self _didBeginEditingInput:textField];
}

- (void)textFieldDidEndEditing:(UITextField *)textField {
  (void)textField;
  [self notifyFocus:NO];
}

- (void)_handleSelectionChangeForInput:(UIView<UITextInput> *)input
                           currentText:(nullable NSString *)text
                           onComposing:(void (^)(void))onComposing {
  if (_nodeId == 0u) return;
  const auto st = _state.lock();
  if (!st) return;
  if (input.markedTextRange != nil) {
    st->emit_selection_rect(_nodeId, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
    return;
  }
  if (st->is_composing(_nodeId)) {
    onComposing();
    return;
  }
  NSString *curText = text ?: @"";
  const std::string_view utf8 = curText.UTF8String ?: "";
  const auto sel = nv::text_input::apple::read_text_input_selection(input, utf8);
  st->handle_selection_change(_nodeId, utf8, sel, NO);
}

- (void)textFieldDidChangeSelection:(UITextField *)textField {
  [self _handleSelectionChangeForInput:textField
                           currentText:textField.text
                           onComposing:^{ [self handleTextFieldChanged:textField]; }];
}

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return NO;
  const BOOL hasMarked = textField.markedTextRange != nil;
  NSString *curText = textField.text ?: @"";
  std::optional<nv::text_input::TextSelection> sel;
  if (!hasMarked) {
    const std::string utf8 = curText.UTF8String ?: "";
    sel = nv::text_input::apple::read_text_input_selection(textField, utf8);
  }
  return st->handle_submit(_nodeId, curText, hasMarked, sel);
}

- (BOOL)textView:(UITextView *)textView shouldChangeTextInRange:(NSRange)range replacementText:(NSString *)text {
  return [self _shouldAllowEditForInput:textView currentText:textView.text range:range replacement:text];
}

- (void)textViewDidBeginEditing:(UITextView *)textView {
  [self _didBeginEditingInput:textView];
}

- (void)textViewDidEndEditing:(UITextView *)textView {
  (void)textView;
  [self notifyFocus:NO];
}

- (void)textViewDidChangeSelection:(UITextView *)textView {
  [self _handleSelectionChangeForInput:textView
                           currentText:textView.text
                           onComposing:^{ [self textViewDidChange:textView]; }];
}

- (void)scrollViewDidScroll:(UIScrollView *)scrollView {
  (void)scrollView;
  if (const auto st = _state.lock(); st && _nodeId != 0u) {
    st->emit_selection_rect(_nodeId, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }
}

- (void)textViewDidChange:(UITextView *)textView {
  if ([textView isKindOfClass:[NvIosTextView class]]) {
    [(NvIosTextView *)textView updateNvPlaceholderVisibility];
  }
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  UITextRange *marked = textView.markedTextRange;
  NSString *markedText = marked != nil ? [textView textInRange:marked] : nil;
  NSString *curText = textView.text ?: @"";
  std::optional<nv::text_input::TextSelection> sel;
  if (marked == nil) {
    const std::string utf8 = curText.UTF8String ?: "";
    sel = nv::text_input::apple::read_text_input_selection(textView, utf8);
  }
  st->handle_edit(_nodeId, curText, marked != nil, markedText, sel);
}

#endif

@end

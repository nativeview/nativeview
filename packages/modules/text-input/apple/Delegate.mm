#import "Delegate.h"

#include <utility>

@implementation NvAppleTextInputDelegate {
  std::weak_ptr<nv::text_input::apple::TextInputPluginState> _state;
  uint32_t _nodeId;
#if TARGET_OS_OSX
  __weak NSTextField *_observedField;
  __weak NSTextView *_observedEditor;
  __weak NSUndoManager *_observedHistory;
  bool _endingEditing, _checkingReplacement;
  std::optional<NSRange> _editedRange;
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

- (void)dealloc { [self invalidate]; }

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

static NSNotificationName const historyNotifications[] = {
    NSUndoManagerDidUndoChangeNotification, NSUndoManagerDidRedoChangeNotification, NSUndoManagerDidOpenUndoGroupNotification};

- (void)_stopObservingFieldEditor {
  // AppKit registers the control delegate with the same center. Only remove our own observers.
  NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
  [center removeObserver:self name:NSTextViewDidChangeSelectionNotification object:_observedEditor];
  for (auto name : historyNotifications) [center removeObserver:self name:name object:_observedHistory];
  [center removeObserver:self name:NSTextStorageWillProcessEditingNotification object:_observedEditor.textStorage];
  if (_observedEditor.textStorage.delegate == self) _observedEditor.textStorage.delegate = nil;
  _editedRange.reset();
  _observedHistory = nil;
  _observedEditor = nil;
  _observedField = nil;
}

- (void)nvInputFieldDidAttachEditor:(NSTextField *)field {
  NSTextView *editor = [field.currentEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)field.currentEditor : nil;
  // A disabled control can lose the window's editor without textDidEndEditing:.
  if (!editor && field == _observedField) [self nvInputFieldDidDetachEditor:field];
  if (!editor || !_nodeId || _endingEditing) return;
  NSUndoManager *history = editor.undoManager;
  const bool attached = editor == _observedEditor && field == _observedField;
  if (attached && history == _observedHistory) return;
  [self _stopObservingFieldEditor];
  _observedField = field;
  _observedEditor = editor;
  _observedHistory = history;
  id owner = editor.textStorage.delegate;
  if (!owner || [owner isKindOfClass:NvAppleTextInputDelegate.class]) editor.textStorage.delegate = self;
  NSNotificationCenter *center = NSNotificationCenter.defaultCenter;
  [center addObserver:self selector:@selector(_editorChanged:) name:NSTextViewDidChangeSelectionNotification object:editor];
  [center addObserver:self selector:@selector(_storageEdited:) name:NSTextStorageWillProcessEditingNotification object:editor.textStorage];
  if (history) for (auto name : historyNotifications) {
    [center addObserver:self selector:@selector(_editorChanged:) name:name object:history];
  }
  if (const auto st = _state.lock(); st && !attached) st->handle_editor_attached(_nodeId, field);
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
  // Tab can select this same field again inside -[NSTextField textDidEndEditing:].
  if (field.currentEditor != nil) [self nvInputFieldDidAttachEditor:field];
  else [self notifyFocus:NO];
}

// TextKit also writes marked text directly and can commit it via unmarkText.
// Normalize inside that edit, before selection callbacks and NSCell's own rewrite.
- (void)textStorage:(NSTextStorage *)storage willProcessEditing:(NSTextStorageEditActions)mask
              range:(NSRange)range changeInLength:(NSInteger)delta {
  if (!(mask & NSTextStorageEditedCharacters) || !_observedField.usesSingleLineMode || _observedField.currentEditor != _observedEditor) return;
  NSCharacterSet *breaks = NSCharacterSet.newlineCharacterSet;
  for (NSUInteger i = range.location; i < NSMaxRange(range); ++i)
    if ([breaks characterIsMember:[storage.string characterAtIndex:i]])
      [storage replaceCharactersInRange:NSMakeRange(i, 1) withString:@" "];
}

- (void)_storageEdited:(NSNotification *)note {
  NSTextStorage *storage = note.object;
  if (storage.editedMask & NSTextStorageEditedCharacters) _editedRange = storage.editedRange;
}

- (void)_editField:(NSTextField *)field editor:(NSTextView *)editor {
  const auto st = _state.lock();
  if (!st || _nodeId == 0u) return;
  if (_endingEditing) {
    // The final confirmation on blur belongs to the user unless a deferred
    // app reset will replace it as soon as the editor detaches.
    const auto node = st->nodes.find(_nodeId);
    if (node == st->nodes.end() || node->second.controlled.has_pending_publish()) return;
    node->second.preedit_history = nil;  // Undo group observation has already ended.
  }
  NSString *text = nv::text_input::apple::read_text_input_value(field);
  const NSRange range = editor.markedRange;
  const BOOL marked = editor.hasMarkedText || range.length > 0;
  NSString *preedit = nil;
  std::optional<nv::text_input::TextSelection> selection;
  if (marked) {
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
    // Attributes can enlarge the edited range. Only a mark already being
    // updated can temporarily point at the old text during replacement.
    if (st->is_composing(_nodeId) && _editedRange && !NSEqualRanges(range, *_editedRange)) return;
    preedit = [editor.string substringWithRange:range];
  } else if (editor) {
    selection = nv::text_input::apple::utf8_selection_from_nsrange(text.UTF8String ?: "", editor.selectedRange);
  }
  st->handle_edit(_nodeId, text, marked, preedit, selection, std::exchange(_editedRange, std::nullopt));
  // The cell may already have copied the preedit before the final clamp.
  if (_endingEditing && !marked && editor && field.currentEditor == editor) [field validateEditing];
}

- (void)_finishCancelledPreedit:(NSTextView *)editor {
  NSTextField *field = _observedField;
  if (editor == nil || editor != _observedEditor || field.currentEditor != editor || editor.hasMarkedText) return;
  if (const auto st = _state.lock(); st && st->is_composing(_nodeId)) [self _editField:field editor:editor];
}

- (void)_editorChanged:(NSNotification *)note {
  NSTextView *editor = _observedEditor;
  NSTextField *field = _observedField;
  if (!editor || field.currentEditor != editor) return;
  const bool history = note.object != editor;
  const auto st = _state.lock();
  if (!st || (history && note.object != editor.undoManager)) return;
  // Once another undo group opens, the mark no longer owns the top of the stack.
  if (history && [note.name isEqualToString:NSUndoManagerDidOpenUndoGroupNotification]) {
    if (auto *node = st->editable_node(_nodeId); node && node->composing) node->preedit_history = nil;
    return;
  }
  // A commit can move the selection before NSCell has finished processing
  // its replacement. Only the text notification may mutate that edit.
  if (history || editor.hasMarkedText || editor.markedRange.length > 0) {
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

- (BOOL)textView:(NSTextView *)editor shouldChangeTextInRange:(NSRange)range replacementString:(NSString *)text {
  const auto st = _state.lock();
  auto *node = st ? st->editable_node(_nodeId) : nullptr;
  if (!node || _checkingReplacement) return node != nullptr;
  // insertText: re-enters this delegate and can synchronously tear down the node.
  _checkingReplacement = true;
  @try { return node->should_change(editor, range, text); }
  @finally { _checkingReplacement = false; }
}

- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)commandSelector {
  if (commandSelector != @selector(insertNewline:) || ![control isKindOfClass:NSTextField.class] || !_nodeId) return NO;
  NSTextField *field = (NSTextField *)control;
  const auto st = _state.lock();
  if (!st || !field.editable || !field.enabled || textView.hasMarkedText || textView.markedRange.length) return NO;
  if (!field.usesSingleLineMode) {
    if (!textView.editable) return NO;
    [textView insertNewlineIgnoringFieldEditor:nil];
    return YES;
  }
  NSString *text = nv::text_input::apple::read_text_input_value(field);
  const auto selection = nv::text_input::apple::read_text_input_selection(textView, text.UTF8String ?: "");
  return st->handle_submit(_nodeId, text, NO, selection);
}

#else

- (BOOL)_shouldAllowEditForInput:(UIView<UITextInput> *)input
                     currentText:(nullable NSString *)currentText
                           range:(NSRange)range
                     replacement:(NSString *)replacement {
  const auto st = _state.lock();
  const auto *node = st ? st->editable_node(_nodeId) : nullptr;
  if (node && node->max_length && (input.undoManager.isUndoing || input.undoManager.isRedoing)) return YES;
  return node && nv::text_input::apple::should_allow_text_input_replacement(
      currentText, range, replacement, node->max_length, input.markedTextRange != nil);
}

- (BOOL)textFieldShouldBeginEditing:(UITextField *)textField {
  (void)textField;
  const auto st = _state.lock();
  return st && st->editable_node(_nodeId);
}

- (BOOL)textField:(UITextField *)textField
    shouldChangeCharactersInRange:(NSRange)range
                replacementString:(NSString *)string {
  return [self _shouldAllowEditForInput:textField currentText:textField.text range:range replacement:string];
}

- (void)_inputChanged:(UIView<UITextInput> *)input {
  if ([input isKindOfClass:NvIosTextView.class]) [(NvIosTextView *)input updateNvPlaceholderVisibility];
  const auto st = _state.lock();
  if (!st || !_nodeId) return;
  UITextRange *marked = input.markedTextRange;
  NSString *text = nv::text_input::apple::read_text_input_value(input);
  const auto selection = marked ? std::nullopt
                                : nv::text_input::apple::read_text_input_selection(input, text.UTF8String ?: "");
  st->handle_edit(_nodeId, text, marked != nil, marked ? [input textInRange:marked] : nil, selection);
}

- (void)handleTextFieldChanged:(UITextField *)field { [self _inputChanged:field]; }

/// Shared `UITextField` / `UITextView` begin-editing: focus, then any selection queued while unfocused.
- (void)_didBeginEditingInput:(UIView<UITextInput> *)input {
  [self notifyFocus:YES];
  if (const auto st = _state.lock(); st && _nodeId != 0u) {
    st->apply_pending_selection_if_needed(_nodeId, input, input.markedTextRange != nil);
  }
}

- (void)textFieldDidBeginEditing:(UITextField *)textField { [self _didBeginEditingInput:textField]; }

- (void)textFieldDidEndEditing:(__unused UITextField *)textField { [self notifyFocus:NO]; }

- (void)_selectionChanged:(UIView<UITextInput> *)input {
  const auto st = _state.lock();
  if (!st || !_nodeId) return;
  if (input.markedTextRange) {
    st->emit_selection_rect(_nodeId, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  } else if (st->is_composing(_nodeId)) {
    [self _inputChanged:input];
  } else {
    NSString *text = nv::text_input::apple::read_text_input_value(input);
    const std::string_view utf8 = text.UTF8String ?: "";
    st->handle_selection_change(_nodeId, utf8, nv::text_input::apple::read_text_input_selection(input, utf8), NO);
  }
}

- (void)textFieldDidChangeSelection:(UITextField *)textField { [self _selectionChanged:textField]; }

- (BOOL)textFieldShouldReturn:(UITextField *)textField {
  const auto st = _state.lock();
  if (!st || !_nodeId || textField.markedTextRange) return NO;
  NSString *text = textField.text ?: @"";
  const auto sel = nv::text_input::apple::read_text_input_selection(textField, text.UTF8String ?: "");
  return st->handle_submit(_nodeId, text, NO, sel);
}

- (BOOL)textView:(UITextView *)textView shouldChangeTextInRange:(NSRange)range replacementText:(NSString *)text {
  return [self _shouldAllowEditForInput:textView currentText:textView.text range:range replacement:text];
}

- (void)textViewDidBeginEditing:(UITextView *)textView { [self _didBeginEditingInput:textView]; }

- (void)textViewDidEndEditing:(__unused UITextView *)textView { [self notifyFocus:NO]; }

- (void)textViewDidChangeSelection:(UITextView *)textView { [self _selectionChanged:textView]; }

- (void)scrollViewDidScroll:(UIScrollView *)scrollView {
  (void)scrollView;
  if (const auto st = _state.lock(); st && _nodeId != 0u) {
    st->emit_selection_rect(_nodeId, nv::text_input::kRectQueryLive, nv::text_input::kRectQueryLive, 0u);
  }
}

- (void)textViewDidChange:(UITextView *)textView { [self _inputChanged:textView]; }

#endif

@end

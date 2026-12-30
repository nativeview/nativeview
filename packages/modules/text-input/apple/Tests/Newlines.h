#pragma once

#import "FieldEditor.h"

@interface RefusingBlurWindow : NSWindow
@property(nonatomic) BOOL refuseBlur;
@property(nonatomic) BOOL refused;
@end

@implementation RefusingBlurWindow
- (BOOL)makeFirstResponder:(NSResponder *)responder {
  if (self.refuseBlur && !responder) {
    self.refused = YES;
    return NO;
  }
  return [super makeFirstResponder:responder];
}
@end

// An input method and a highlighter can contribute to one TextKit edit.
// The invalidated span then includes attributes outside the marked text.
@interface WholeFieldStyler : NSObject <NSTextStorageDelegate>
@property(nonatomic) BOOL expanded;
@property(nonatomic) NSUInteger edits;
@end

@implementation WholeFieldStyler
- (void)textStorage:(NSTextStorage *)storage willProcessEditing:(NSTextStorageEditActions)mask
              range:(NSRange)range changeInLength:(NSInteger)delta {
  if (mask & NSTextStorageEditedCharacters) {
    ++self.edits;
    [storage addAttribute:NSForegroundColorAttributeName value:NSColor.labelColor range:NSMakeRange(0, storage.length)];
  }
}
- (void)textStorage:(NSTextStorage *)storage didProcessEditing:(NSTextStorageEditActions)mask
              range:(NSRange)range changeInLength:(NSInteger)delta {
  if (mask & NSTextStorageEditedCharacters) self.expanded = NSEqualRanges(range, NSMakeRange(0, 5));
}
@end

namespace {

void check_rejected_commit_after_handoff(NSTextView *editor) {
  [editor setMarkedText:@"ま" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "ま");
  [editor insertText:@"間\n" replacementRange:NSMakeRange(NSNotFound, 0)];
  drain_editor_callbacks();
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  finish_edit_event();
  CHECK([editor.string isEqualToString:@"1234"] && SelectionTestApp::value == "1234");
  CHECK(!editor.undoManager.canUndo && !editor.undoManager.canRedo);
  [editor deleteBackward:nil];
  check_editor_history(editor, @"1234", @"123");
}

void test_disabled_field_releases_shared_editor(bool via_app, bool styled) {
  enum class Next { Multiline, Host, SingleLine };
  for (auto next : {Next::Multiline, Next::Host, Next::SingleLine}) @autoreleasepool {
    const bool single = next == Next::SingleLine;
    reset_app(single ? "1234" : "Body");
    SelectionTestApp::multiline = !single;
    SelectionTestApp::max_length = single ? 4 : 0;
    SelectionTestApp::previous_disabled = false;
    LiveInput live(139u);
    NSTextField *previous = (NSTextField *)[live.view nativeViewForNodeId:SelectionTestApp::kPrevious];
    CHECK(previous.usesSingleLineMode != live.field.usesSingleLineMode);
    CHECK([live.window makeFirstResponder:previous]);
    NSTextView *shared = (NSTextView *)previous.currentEditor;
    CHECK(shared != nil && live.window.firstResponder == shared);
    WholeFieldStyler *styler = styled ? [WholeFieldStyler new] : nil;
    if (styler) shared.textStorage.delegate = styler;
    if (via_app) {
      SelectionTestApp::previous_disabled = true;
      live.rerender();
    } else {
      // The window can also abort editing before the surface has another frame.
      previous.enabled = NO;
    }
    CHECK(!previous.enabled && previous.currentEditor == nil);

    NSTextField *field = live.field;
    if (next == Next::Host) {
      field = [[NSTextField alloc] initWithFrame:live.view.bounds];
      field.usesSingleLineMode = NO;
      field.cell.wraps = YES;
      field.cell.scrollable = NO;
      field.stringValue = @"Body";
      [live.view addSubview:field];
    }
    CHECK([live.window makeFirstResponder:field]);
    NSTextView *editor = (NSTextView *)field.currentEditor;
    CHECK(editor == shared && live.window.firstResponder == editor);
    CHECK(editor.textStorage.delegate == styler);
    editor.selectedRange = NSMakeRange(4, 0);
    SelectionTestApp::batches.clear();
    if (single) {
      check_rejected_commit_after_handoff(editor);
      continue;
    }
    if (next == Next::Host) [editor insertNewlineIgnoringFieldEditor:nil];
    else live.key(@"\r", kVK_Return);
    live.key(@"x", kVK_ANSI_X);
    CHECK([editor.string isEqualToString:@"Body\nx"]);
    [editor selectAll:nil];
    paste(editor, @"l1\nl2\r\nl3");
    CHECK([editor.string isEqualToString:@"l1\nl2\r\nl3"]);
    if (next == Next::Host) CHECK(SelectionTestApp::batches.empty());
    else CHECK(SelectionTestApp::value == "l1\nl2\r\nl3");
    CHECK([live.window makeFirstResponder:nil]);
    CHECK([field.stringValue isEqualToString:@"l1\nl2\r\nl3"]);
    CHECK([live.window makeFirstResponder:field]);
    CHECK([field.currentEditor.string isEqualToString:@"l1\nl2\r\nl3"]);
  }
}

// AppKit can abort the first edit and lend the editor to another control
// before the surface has another frame. The first field can then regain focus.
void test_reenabled_field_reclaims_the_editor(bool styled) {
  reset_app("1234");
  SelectionTestApp::max_length = 4;
  SelectionTestApp::previous_disabled = false;
  LiveInput live(140u);
  NSTextView *shared = live.focus();
  WholeFieldStyler *styler = styled ? [WholeFieldStyler new] : nil;
  if (styler) shared.textStorage.delegate = styler;
  live.field.enabled = NO;
  NSTextField *other = (NSTextField *)[live.view nativeViewForNodeId:SelectionTestApp::kPrevious];
  CHECK([live.window makeFirstResponder:other] && other.currentEditor == shared);
  CHECK([live.window makeFirstResponder:nil]);
  live.field.enabled = YES;
  CHECK(live.focus() == shared);
  shared.selectedRange = NSMakeRange(4, 0);
  SelectionTestApp::batches.clear();
  check_rejected_commit_after_handoff(shared);
  CHECK(shared.textStorage.delegate == styler);
}

void test_backspace_during_rejected_commit() {
  reset_app("1234");
  SelectionTestApp::max_length = 4;
  LiveInput live(134u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(4, 0);
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"ま" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "ま");
  [editor insertText:@"間" replacementRange:NSMakeRange(NSNotFound, 0)];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  CHECK([editor.string isEqualToString:@"1234"] && !editor.hasMarkedText);
  @try {
    [editor deleteBackward:nil];
  } @catch (NSException *exception) {
    std::fprintf(stderr, "Backspace threw %s: %s\n", exception.name.UTF8String, exception.reason.UTF8String);
    ++::g_failures;
    return;
  }
  expect_edit("123", 3);
  check_editor_history(editor, @"1234", @"123");
}

void test_newline_history() {
  const auto replay = [](NSString *before, NSUInteger caret, NSString *input, uint32_t limit,
                         NSString *kept, bool multiline = false) {
    reset_app(before.UTF8String);
    SelectionTestApp::max_length = limit;
    SelectionTestApp::multiline = multiline;
    LiveInput live(135u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(caret, 0);
    SelectionTestApp::batches.clear();
    paste(editor, input);
    NSString *expected = [before stringByReplacingCharactersInRange:NSMakeRange(caret, 0) withString:kept];
    CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(caret + kept.length, 0)));
    expect_edit(expected.UTF8String, caret + kept.length);
    check_editor_history(editor, before, expected);
  };
  replay(@"12", 2, @"3\n45", 4, @"3 ");
  replay(@"", 0, @"a\r\nb", 2, @"a ");
  replay(@"", 0, @"a\r\nb", 3, @"a  ");
  replay(@"abc", 3, @"\r\n", 4, @" ");
  replay(@"", 0, @"\r\n\r\n\u2028\u2029\u0085\v\f\t", 0, @"         \t");
  replay(@"", 0, @"A Street\r\nFloor 2\r\nLondon\r\nUK", 40, @"A Street  Floor 2  London  UK");
  replay(@"", 0, @"one\ntwo\r\nthree", 0, @"one\ntwo\r\nthree", true);
  replay(@"ab", 1, @"\r\nx\n", 4, @"\r\nx", true);

  NSArray<NSString *> *breaks = @[@"\r", @"\n", @"\r\n", @"\u2028", @"\u2029"];
  std::mt19937 rng(135);
  const auto failures = ::g_failures;
  for (unsigned i = 0; i < 50; ++i) @autoreleasepool {
    NSMutableString *input = [NSMutableString string];
    NSMutableString *expected = [NSMutableString string];
    for (unsigned j = 0; j < 5; ++j) {
      NSString *lineBreak = breaks[rng() % breaks.count];
      [input appendString:lineBreak];
      [expected appendString:lineBreak.length == 2 ? @"  " : @" "];
      [input appendString:@"x"];
      [expected appendString:@"x"];
    }
    uint32_t limit = i % 2 ? 3 + rng() % 9 : 0;
    if (limit) [expected deleteCharactersInRange:NSMakeRange(limit - 2, expected.length - (limit - 2))];
    replay(@"ab", i % 3, input, limit, expected);
  }
  std::printf("Single-line paste/undo/redo: 50 cases, %d failures\n", ::g_failures - failures);
}

// An independent reference for ASCII: a CRLF has one unit of cost and no caret stop inside it.
void test_multiline_crlf_boundaries() {
  reset_app("abc\ndef");
  SelectionTestApp::max_length = 7;
  SelectionTestApp::multiline = true;
  LiveInput live(136u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(3, 0);
  [editor insertText:@"\r\n" replacementRange:NSMakeRange(NSNotFound, 0)];
  CHECK([editor.string isEqualToString:@"abc\ndef"] && SelectionTestApp::value == "abc\ndef");
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(3, 0)));
  CHECK(!editor.undoManager.canUndo);

  std::mt19937 rng(136);
  unsigned failures = 0;
  for (int i = 0; i < 1500; ++i) @autoreleasepool {
    const std::string left(rng() % 6, 'a');
    const std::string right = i % 2 ? "\nb" : "b";
    const std::string before = left + right;
    std::string input;
    for (int j = 0; j < 8; ++j) input += std::array{"x", "\r", "\n", "\r\n"}[rng() % 4];
    input += "tail";
    const uint32_t extra = rng() % 8;
    size_t kept = 0;
    for (unsigned count = 0; count < extra; ++count) {
      kept += input.compare(kept, 2, "\r\n") == 0 ? 2 : 1;
    }
    while (kept && input[kept - 1] == '\r' && right.front() == '\n') --kept;
    const auto expected = left + input.substr(0, kept) + right;
    nv::text_input::apple::TextInputPluginState state;
    auto &node = state.nodes[7u];
    node.last_committed = before;
    node.max_length = before.size() + extra;
    const uint32_t start = left.size(), end = start + input.size();
    node.last_selection = nv::text_input::TextSelection{start, start};
    NSString *proposed = [NSString stringWithUTF8String:(left + input + right).c_str()];
    state.handle_edit(7u, proposed, NO, nil, nv::text_input::TextSelection{end, end}, NSMakeRange(start, input.size()));
    const uint32_t caret = start + kept;
    if (node.last_committed != expected || node.last_selection != nv::text_input::TextSelection{caret, caret}) {
      if (!failures) std::fprintf(stderr, "CRLF case %d: %s limit %u, kept %zu instead of %zu\n", i,
                                 proposed.debugDescription.UTF8String, node.max_length,
                                 node.last_committed.size() - before.size(), kept);
      ++failures;
    }
  }
  std::printf("Multiline CRLF: %u/1500 mismatches\n", failures);
  CHECK(failures == 0);
}

void test_disable_cancels_the_mark_but_normal_blur_commits() {
  enum class Lock { Disabled, RefusedBlur, ReadOnly };
  for (bool multiline : {false, true}) {
    for (uint32_t limit : {0u, 7u}) {
      for (auto mode : {Lock::Disabled, Lock::RefusedBlur, Lock::ReadOnly}) @autoreleasepool {
        const bool refuse = mode == Lock::RefusedBlur;
        const bool read_only = mode == Lock::ReadOnly;
        reset_app("First ");
        SelectionTestApp::multiline = multiline;
        SelectionTestApp::disabled = false;
        SelectionTestApp::max_length = limit;
        LiveInput live(143u, RefusingBlurWindow.class);
        RefusingBlurWindow *window = (RefusingBlurWindow *)live.window;
        NSTextView *editor = live.focus();
        editor.selectedRange = NSMakeRange(6, 0);
        SelectionTestApp::batches.clear();
        [editor setMarkedText:@"日本" selectedRange:NSMakeRange(2, 0) replacementRange:editor.selectedRange];
        expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "日本");
        CHECK(SelectionTestApp::value == "First " && editor.hasMarkedText);

        window.refuseBlur = refuse;
        SelectionTestApp::disabled = !read_only;
        SelectionTestApp::read_only = read_only;
        live.rerender();
        window.refuseBlur = NO;
        drain_editor_callbacks();
        CHECK(window.refused == refuse);
        CHECK(live.field.enabled == read_only && !live.field.editable);
        if (read_only) CHECK(live.field.selectable && !live.field.currentEditor.editable);
        else CHECK(live.field.currentEditor == nil);
        expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
        CHECK([live.field.stringValue isEqualToString:@"First "] && SelectionTestApp::value == "First ");

        SelectionTestApp::disabled = false;
        SelectionTestApp::read_only = false;
        live.rerender();
        editor = live.focus();
        CHECK(!editor.hasMarkedText && [editor.string isEqualToString:@"First "]);
        editor.selectedRange = NSMakeRange(editor.string.length, 0);
        live.key(@"x", kVK_ANSI_X);
        CHECK([editor.string isEqualToString:@"First x"] && SelectionTestApp::value == "First x");
      }
    }

    reset_app("First ");
    SelectionTestApp::multiline = multiline;
    LiveInput live(144u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(6, 0);
    SelectionTestApp::batches.clear();
    [editor setMarkedText:@"日本" selectedRange:NSMakeRange(2, 0) replacementRange:editor.selectedRange];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "日本");
    CHECK([live.window makeFirstResponder:nil]);
    drain_editor_callbacks();
    CHECK([live.field.stringValue isEqualToString:@"First 日本"] && SelectionTestApp::value == "First 日本");
  }
}

void test_disable_commits_the_live_text() {
  for (bool multiline : {false, true}) @autoreleasepool {
    reset_app("First ");
    SelectionTestApp::multiline = multiline;
    SelectionTestApp::disabled = false;
    LiveInput live(141u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(6, 0);
    live.key(@"N", kVK_ANSI_N);
    live.key(@"a", kVK_ANSI_A);
    live.key(@"m", kVK_ANSI_M);
    live.key(@"e", kVK_ANSI_E);
    // Reading the cell's stringValue here implicitly commits the edit.
    CHECK(SelectionTestApp::value == "First Name");
    SelectionTestApp::disabled = true;
    live.rerender();
    drain_editor_callbacks();
    CHECK(!live.field.enabled && live.field.currentEditor == nil);
    CHECK([live.field.stringValue isEqualToString:@"First Name"]);
    CHECK(SelectionTestApp::value == "First Name");
    SelectionTestApp::disabled = false;
    live.rerender();
    editor = live.focus();
    CHECK([editor.string isEqualToString:@"First Name"]);
    editor.selectedRange = NSMakeRange(editor.string.length, 0);
    live.key(@"x", kVK_ANSI_X);
    CHECK([editor.string isEqualToString:@"First Namex"] && SelectionTestApp::value == "First Namex");
  }
}

void test_ime_newlines_with_host_storage_delegate() {
  reset_app("1234");
  SelectionTestApp::max_length = 4;
  LiveInput live(142u);
  NSTextView *editor = live.focus();
  WholeFieldStyler *styler = [WholeFieldStyler new];
  editor.textStorage.delegate = styler;
  editor.selectedRange = NSMakeRange(4, 0);
  SelectionTestApp::batches.clear();
  check_rejected_commit_after_handoff(editor);
  CHECK(editor.textStorage.delegate == styler && styler.edits > 0);
  CHECK([live.window makeFirstResponder:nil]);
  CHECK(editor.textStorage.delegate == styler);
}

void test_full_storage_edit_does_not_hide_the_mark() {
  for (NSUInteger caret : {0u, 2u, 4u}) {
    reset_app("1234");
    SelectionTestApp::max_length = 4;
    SelectionTestApp::listen_selection = false;
    LiveInput live(137u);
    NSTextView *editor = live.focus();
    WholeFieldStyler *styler = [WholeFieldStyler new];
    editor.textStorage.delegate = styler;
    editor.selectedRange = NSMakeRange(caret, 0);
    SelectionTestApp::batches.clear();
    [editor setMarkedText:@"ま" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
    CHECK(styler.expanded && NSEqualRanges(editor.markedRange, NSMakeRange(caret, 1)));
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "ま");
    [editor setMarkedText:@"まり" selectedRange:NSMakeRange(2, 0) replacementRange:editor.markedRange];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "まり");
    CHECK([live.window makeFirstResponder:nil]);
    drain_editor_callbacks();
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
    CHECK([live.field.stringValue isEqualToString:@"1234"] && SelectionTestApp::value == "1234");
  }
}

void check_ime_newlines(NSString *input, NSString *normal, uint32_t limit, NSUInteger caret,
                        bool unmark, bool multiline = false, NSString *before = @"1234") {
  reset_app(before.UTF8String);
  SelectionTestApp::max_length = limit;
  SelectionTestApp::multiline = multiline;
  LiveInput live(138u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(caret, 0);
  SelectionTestApp::batches.clear();
  NSString *mark = unmark ? input : @"ま";
  [editor setMarkedText:mark selectedRange:NSMakeRange(mark.length, 0) replacementRange:editor.selectedRange];
  CHECK(editor.hasMarkedText && SelectionTestApp::value == before.UTF8String);
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, (unmark ? normal : mark).UTF8String);
  if (unmark) [editor unmarkText];
  else [editor insertText:input replacementRange:NSMakeRange(NSNotFound, 0)];
  drain_editor_callbacks();
  CHECK(!editor.hasMarkedText);
  const NSUInteger available = limit ? limit - std::min<NSUInteger>(before.length, limit) : normal.length;
  NSString *kept = [normal substringToIndex:std::min(normal.length, available)];
  NSString *expected = [before stringByReplacingCharactersInRange:NSMakeRange(caret, 0) withString:kept];
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(caret + kept.length, 0)));
  if (!kept.length) {
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
    finish_edit_event();
    CHECK([editor.string isEqualToString:before] && SelectionTestApp::value == before.UTF8String);
    CHECK(!editor.undoManager.canUndo && !editor.undoManager.canRedo);
  } else {
    expect_commit(kept.UTF8String, expected.UTF8String, caret + [kept lengthOfBytesUsingEncoding:NSUTF8StringEncoding]);
    check_editor_history(editor, before, expected);
  }
}

void test_ime_newline_history() {
  check_ime_newlines(@"a\n", @"a ", 0, 4, false);
  check_ime_newlines(@"a\n", @"a ", 5, 4, false);
  check_ime_newlines(@"間\r\nx", @"間  x", 6, 2, false);
  check_ime_newlines(@"x\r\ny", @"x\r\ny", 0, 2, false, true);
  check_ime_newlines(@"x\ny", @"x\ny", 0, 0, true, true);
  check_ime_newlines(@"a\n", @"a ", 5, 4, true);
  check_ime_newlines(@"\n", @" ", 4, 4, false);
  check_ime_newlines(@"\r\n", @"  ", 4, 4, false);
  check_ime_newlines(@"間\n", @"間 ", 4, 4, false);
  NSString *address = @"12 Main Street, Springfield";
  check_ime_newlines(@"間\n", @"間 ", 20, address.length, false, false, address);
  NSArray<NSString *> *lines = @[@"\n", @"\r", @"\r\n", @"\u2028", @"\u2029"];
  std::mt19937 rng(138);
  const auto failures = ::g_failures;
  for (unsigned i = 0; i < 125; ++i) @autoreleasepool {
    NSString *line = lines[i % lines.count];
    NSString *prefix = rng() % 2 ? @"a" : @"";
    NSString *mark = [NSString stringWithFormat:@"%@%@b", prefix, line];
    NSString *normal = [NSString stringWithFormat:@"%@%@b", prefix, line.length == 2 ? @"  " : @" "];
    const uint32_t limit = std::array{0u, 4u, 5u, 6u, 8u}[i / 5 % 5];
    check_ime_newlines(mark, normal, limit, i / 25, true);
  }
  std::printf("Marked newlines + unmark: 125 cases, %d failures\n", ::g_failures - failures);
}

}  // namespace

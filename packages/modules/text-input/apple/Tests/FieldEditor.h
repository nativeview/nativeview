#pragma once

#import "LiveInput.h"
#import "../State.h"
#import <Carbon/Carbon.h>

#include <random>

namespace {

// Exercise TextKit paste without changing the system clipboard.
void paste(NSTextView *editor, NSString *text) {
  NSPasteboard *pasteboard = [NSPasteboard pasteboardWithUniqueName];
  CHECK([pasteboard setString:text forType:NSPasteboardTypeString]);
  CHECK([editor readSelectionFromPasteboard:pasteboard]);
  [pasteboard releaseGlobally];
}

void test_field_editor_line_breaks() {
  for (bool multiline : {false, true}) {
    for (uint32_t limit : {0u, 9u}) {
      reset_app("");
      SelectionTestApp::multiline = multiline;
      SelectionTestApp::max_length = limit;
      LiveInput live(126u);
      NSTextView *editor = live.focus();
      SelectionTestApp::batches.clear();
      paste(editor, @"a\nb");
      expect_edit(multiline ? "a\nb" : "a b", 3);
      CHECK([editor.string isEqualToString:multiline ? @"a\nb" : @"a b"]);
      [editor selectAll:nil];
      SelectionTestApp::batches.clear();
      [editor insertText:@"dict\nated" replacementRange:NSMakeRange(NSNotFound, 0)];
      expect_edit(multiline ? "dict\nated" : "dict ated", 9);
      CHECK([editor.string isEqualToString:multiline ? @"dict\nated" : @"dict ated"]);
      if (multiline) continue;
      [editor selectAll:nil];
      SelectionTestApp::batches.clear();
      paste(editor, @"555\n");
      expect_edit("555 ", 4);
      live.key(@"\r", kVK_Return);
      expect_event(NV_TEXT_INPUT_EVENT_SUBMIT, "555 ", 0, 0, __LINE__);
      CHECK(SelectionTestApp::value == "555 ");
    }
  }
}

void test_return_in_field_editor() {
  for (bool multiline : {false, true}) {
    reset_app("");
    SelectionTestApp::multiline = multiline;
    LiveInput live(114u);
    NSTextView *editor = live.focus();
    SelectionTestApp::batches.clear();
    live.key(@"a", kVK_ANSI_A);
    expect_edit("a", 1u);
    live.key(@"b", kVK_ANSI_B);
    expect_edit("ab", 2u);
    live.key(@"\r", kVK_Return);
    if (multiline) {
      expect_edit("ab\n", 3u);
      live.key(@"c", kVK_ANSI_C);
      expect_edit("ab\nc", 4u);
      live.key(@"d", kVK_ANSI_D);
      expect_edit("ab\ncd", 5u);
      CHECK([editor.string isEqualToString:@"ab\ncd"]);
      CHECK(SelectionTestApp::value == "ab\ncd");
    } else {
      expect_event(NV_TEXT_INPUT_EVENT_SUBMIT, "ab", 0u, 0u, __LINE__);
      CHECK([editor.string isEqualToString:@"ab"]);
    }
    CHECK(live.field.currentEditor == editor && live.window.firstResponder == editor);
    CHECK(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});
  }

  reset_app("locked");
  SelectionTestApp::read_only = true;
  SelectionTestApp::multiline = true;
  LiveInput live(115u);
  live.focus();
  SelectionTestApp::batches.clear();
  live.key(@"\r", kVK_Return);
  CHECK([live.field.stringValue isEqualToString:@"locked"]);
  CHECK(SelectionTestApp::batches.empty());
}

void test_submit_unchanged_over_limit_value() {
  for (NSRange range : {NSMakeRange(0, 6), NSMakeRange(1, 2), NSMakeRange(6, 0)}) {
    reset_app("123456");
    SelectionTestApp::max_length = 4;
    LiveInput live(121u);
    NSTextView *editor = live.focus();
    if (range.location) editor.selectedRange = range;
    CHECK(NSEqualRanges(editor.selectedRange, range));
    SelectionTestApp::batches.clear();
    live.key(@"\r", kVK_Return);
    expect_event(NV_TEXT_INPUT_EVENT_SUBMIT, "123456", 0u, 0u, __LINE__);
    CHECK([editor.string isEqualToString:@"123456"] && SelectionTestApp::value == "123456");
    CHECK(NSEqualRanges(editor.selectedRange, range));
  }
}

void test_ime_commit_includes_repeated_characters() {
  const auto commit = [](const char *before, NSRange selection, NSString *input, const char *accepted,
                         const char *after, uint32_t caret, uint32_t limit = 0u) {
    reset_app(before);
    SelectionTestApp::max_length = limit;
    LiveInput live(122u);
    NSTextView *editor = live.focus();
    editor.selectedRange = selection;
    SelectionTestApp::batches.clear();
    const NSRange automatic = NSMakeRange(NSNotFound, 0);
    [editor setMarkedText:@"x" selectedRange:NSMakeRange(1, 0) replacementRange:automatic];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "x");
    [editor insertText:input replacementRange:automatic];
    drain_editor_callbacks();
    expect_commit(accepted, after, caret);
    CHECK(SelectionTestApp::value == after);
  };
  commit("かな", NSMakeRange(1, 0), @"なに", "なに", "かなにな", 9);
  commit("abc", NSMakeRange(1, 0), @"ba", "ba", "ababc", 3);
  commit("東京", NSMakeRange(0, 2), @"東境", "東境", "東境", 6);
  commit("abc", NSMakeRange(1, 0), @"bac", "ba", "ababc", 3, 5);
}

void test_limit_recounts_across_joined_suffix() {
  reset_app("a👧");
  SelectionTestApp::max_length = 2;
  LiveInput live(123u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(1, 0);
  SelectionTestApp::batches.clear();
  [editor insertText:@"x👩\u200D" replacementRange:NSMakeRange(NSNotFound, 0)];
  drain_editor_callbacks();
  NSString *text = editor.string;
  NSUInteger clusters = 0;
  for (NSUInteger i = 0; i < text.length; i = NSMaxRange([text rangeOfComposedCharacterSequenceAtIndex:i])) ++clusters;
  CHECK(clusters <= SelectionTestApp::max_length);
  CHECK([text isEqualToString:@"a👧"] && SelectionTestApp::value == "a👧");
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(1, 0)));
  CHECK(SelectionTestApp::batches.empty());
}

// Yield to the outer AppKit event loop. Nested NSRunLoop calls do not
// finish an undo group opened in an NSApplication timer callback.
void finish_edit_event() {
  [NSTimer scheduledTimerWithTimeInterval:0 repeats:NO block:^(__unused NSTimer *timer) {
    [NSApp stop:nil];
    [NSApp postEvent:[NSEvent otherEventWithType:NSEventTypeApplicationDefined location:NSZeroPoint
                                   modifierFlags:0 timestamp:0 windowNumber:0 context:nil subtype:0 data1:0 data2:0]
             atStart:YES];
  }];
  [NSApp run];
}

void check_editor_history(NSTextView *editor, NSString *before, NSString *after) {
  NSUndoManager *history = editor.undoManager;
  CHECK(history.groupsByEvent);
  [editor breakUndoCoalescing];
  finish_edit_event();
  const auto check = [&](const char *action, NSString *expected) {
    if (![editor.string isEqualToString:expected] || SelectionTestApp::value != expected.UTF8String) {
      std::fprintf(stderr, "%s expected %s, editor %s, model '%s'\n", action, expected.debugDescription.UTF8String,
                   editor.string.debugDescription.UTF8String, SelectionTestApp::value.c_str());
      ++::g_failures;
    }
    CHECK(NSMaxRange(editor.selectedRange) <= editor.string.length);
    CHECK(history == editor.undoManager && history.isUndoRegistrationEnabled && !history.isUndoing && !history.isRedoing);
  };
  check("edit", after);
  CHECK(history.canUndo && !history.canRedo);
  [history undo];
  check("undo", before);
  CHECK(!history.canUndo && history.canRedo);
  [history redo];
  check("redo", after);
  CHECK(history.canUndo && !history.canRedo);
}

void test_over_limit_history() {
  const auto replay = [](NSString *before, NSRange selection, NSString *replacement, NSString *after) {
    reset_app(before.UTF8String);
    SelectionTestApp::max_length = 4;
    LiveInput live(127u);
    NSTextView *editor = live.focus();
    editor.selectedRange = selection;
    if (replacement) [editor insertText:replacement replacementRange:NSMakeRange(NSNotFound, 0)];
    else [editor deleteBackward:nil];
    check_editor_history(editor, before, after);
  };
  replay(@"123456", NSMakeRange(6, 0), nil, @"12345");
  replay(@"123456", NSMakeRange(0, 6), @"x", @"x");
  replay(@"123456", NSMakeRange(1, 2), @"9", @"1456");
  // Exercise variable-width selections, including a partial paste and a
  // deletion that leaves more than four clusters in the editor.
  for (NSString *cluster : @[@"👩‍👧", @"🇩🇪", @"👍🏽", @"e\u0301"]) {
    NSString *before = [NSString stringWithFormat:@"a%@bcde", cluster];
    replay(before, NSMakeRange(1, cluster.length + 2), @"👨‍👩‍👧‍👦x", @"a👨‍👩‍👧‍👦de");
    replay(before, NSMakeRange(before.length, 0), nil, [before substringToIndex:before.length - 1]);
  }
}

void test_mixed_grapheme_history() {
  reset_app("1👨‍👩‍👧‍👦2👍🏽3🇯🇵");
  SelectionTestApp::max_length = 4;
  LiveInput live(132u);
  NSTextView *editor = live.focus();
  NSUndoManager *history = editor.undoManager;
  NSArray<NSString *> *clusters = @[@"👩‍👧", @"🏳️‍🌈", @"👍🏽", @"🇩🇪", @"a\u0301", @"한"];
  std::mt19937 rng(132);
  const auto check = [&](const std::string &text) {
    CHECK(text == editor.string.UTF8String && SelectionTestApp::value == text);
    CHECK(NSMaxRange(editor.selectedRange) <= editor.string.length);
    CHECK(!history.isUndoing && !history.isRedoing && history.isUndoRegistrationEnabled);
  };
  for (int step = 0; step < 32; ++step) {
    const std::string before = SelectionTestApp::value;
    NSString *text = editor.string;
    const auto range = [text rangeOfComposedCharacterSequenceAtIndex:rng() % text.length];
    editor.selectedRange = range;
    if (step < 2) {
      [editor deleteBackward:nil];
    } else {
      NSString *cluster = clusters[rng() % clusters.count];
      if ([[text substringWithRange:range] isEqualToString:cluster]) cluster = @"🚀";
      [editor insertText:[cluster stringByAppendingString:@"x"] replacementRange:range];
    }
    [editor breakUndoCoalescing];
    finish_edit_event();
    const std::string after = SelectionTestApp::value;
    CHECK(after != before && history.canUndo);
    check(after);
    [history undo];
    check(before);
    CHECK(history.canRedo);
    [history redo];
    check(after);
    CHECK(!history.canRedo);
  }
}

void test_rejected_composition_keeps_previous_undo() {
  for (bool grouped : {false, true}) {
    reset_app("123");
    SelectionTestApp::max_length = 4;
    LiveInput live(128u);
    NSTextView *editor = live.focus();
    NSUndoManager *history = editor.undoManager;
    history.groupsByEvent = !grouped;
    if (grouped) [history beginUndoGrouping];
    editor.selectedRange = NSMakeRange(3, 0);
    [editor insertText:@"4" replacementRange:NSMakeRange(NSNotFound, 0)];
    [editor breakUndoCoalescing];
    if (!grouped) finish_edit_event();
    CHECK(history.groupingLevel == (grouped ? 1 : 0));
    for (bool across_events : {false, true}) {
      SelectionTestApp::batches.clear();
      [editor setMarkedText:@"ま" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
      expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "ま");
      if (across_events) finish_edit_event();
      [editor insertText:@"間" replacementRange:NSMakeRange(NSNotFound, 0)];
      finish_edit_event();
      expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
      CHECK(!editor.hasMarkedText && [editor.string isEqualToString:@"1234"]);
      CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(4, 0)));
      CHECK(history.groupingLevel == (grouped ? 1 : 0));
      CHECK(history.isUndoRegistrationEnabled && !history.canRedo);
    }
    if (grouped) [history endUndoGrouping];
    [history undo];
    CHECK([editor.string isEqualToString:@"123"] && !history.canUndo && history.canRedo);
    [history redo];
    CHECK([editor.string isEqualToString:@"1234"] && !history.canRedo);
    history.groupsByEvent = YES;
  }
}

void test_rejected_preedit_never_undoes_an_intervening_action() {
  reset_app("1234");
  SelectionTestApp::max_length = 4;
  LiveInput live(133u);
  NSTextView *editor = live.focus();
  NSUndoManager *history = editor.undoManager;
  editor.selectedRange = NSMakeRange(4, 0);
  [editor setMarkedText:@"ま" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
  finish_edit_event();
  __block bool undone = false;
  [history registerUndoWithTarget:live.field handler:^(__unused NSTextField *field) { undone = true; }];
  finish_edit_event();
  [editor insertText:@"間" replacementRange:NSMakeRange(NSNotFound, 0)];
  finish_edit_event();
  CHECK(!undone && history.canUndo && !history.canRedo);
  CHECK([editor.string isEqualToString:@"1234"] && SelectionTestApp::value == "1234");
}

void test_blur_at_length_limit() {
  reset_app("가나다라");
  SelectionTestApp::max_length = 4;
  LiveInput live(129u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(4, 0);
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"마" selectedRange:NSMakeRange(1, 0) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "마");
  CHECK([live.window makeFirstResponder:nil]);
  drain_editor_callbacks();
  CHECK(live.field.currentEditor == nil && [live.field.stringValue isEqualToString:@"가나다라"]);
  CHECK(SelectionTestApp::value == "가나다라");
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_END, "");
  live.rerender();
  CHECK([live.field.stringValue isEqualToString:@"가나다라"]);
  CHECK([live.focus().string isEqualToString:@"가나다라"]);
}

void test_paste_keeps_whole_clusters() {
  for (NSString *cluster : @[@"👩‍👧", @"🇩🇪", @"👍🏽", @"e\u0301", @"👨‍👩‍👧‍👦"]) {
    reset_app("ab");
    SelectionTestApp::max_length = 3;
    LiveInput live(131u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(1, 0);
    paste(editor, [cluster stringByAppendingString:@"xy"]);
    NSString *expected = [NSString stringWithFormat:@"a%@b", cluster];
    CHECK([editor.string isEqualToString:expected] && SelectionTestApp::value == expected.UTF8String);
    CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(1 + cluster.length, 0)));
  }
}

void test_limit_counts_joins_at_the_selection() {
  const auto insert = [](NSString *left, NSString *pasted, NSString *right, NSString *expected) {
    nv::text_input::apple::TextInputPluginState state;
    auto &node = state.nodes[7u];
    node.last_committed = [left stringByAppendingString:right].UTF8String;
    node.max_length = 2;
    NSString *proposed = [[left stringByAppendingString:pasted] stringByAppendingString:right];
    const auto range = NSMakeRange(left.length, pasted.length);
    const auto caret = nv::text_input::apple::utf8_selection_from_nsrange(
        proposed.UTF8String, NSMakeRange(NSMaxRange(range), 0));
    state.handle_edit(7u, proposed, NO, nil, caret, range);
    if (node.last_committed != expected.UTF8String) {
      std::fprintf(stderr, "Expected %s after trimming %s, got %s\n", expected.debugDescription.UTF8String,
                   proposed.debugDescription.UTF8String, node.last_committed.c_str());
      ++::g_failures;
    }
    CHECK(node.last_selection && node.last_selection->max_offset() <= node.last_committed.size());
  };
  insert(@"a", @"\u0301x", @"b", @"a\u0301b");
  insert(@"a🇺", @"🇸🇫🇷", @"", @"a🇺🇸");
  insert(@"a👩", @"🏽x", @"", @"a👩🏽");
  insert(@"a👩‍", @"👧x", @"", @"a👩‍👧");
  insert(@"a", @"👩‍", @"👧", @"a👩‍👧");
  insert(@"a", @"\r\nx", @"", @"a\r\n");
}

void test_large_paste_preserves_both_sides() {
  const std::string base(4000, 'a');
  NSString *pasteText = [@"" stringByPaddingToLength:4000 withString:@"b" startingAtIndex:0];
  for (NSUInteger offset : {0u, 2000u, 4000u}) {
    reset_app(base);
    SelectionTestApp::max_length = 5000;
    LiveInput live(130u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(offset, 0);
    nv::text_input::apple::TextInputPluginState state;
    auto &node = state.nodes[7u];
    node.last_committed = base;
    node.max_length = SelectionTestApp::max_length;
    node.last_selection = nv::text_input::TextSelection{uint32_t(offset), uint32_t(offset)};
    NSString *proposed = [editor.string stringByReplacingCharactersInRange:editor.selectedRange withString:pasteText];
    const auto beginTrim = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID);
    state.handle_edit(7u, proposed, NO, nil, std::nullopt);
    const double trim = (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - beginTrim) / 1e6;
    const auto begin = clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID);
    paste(editor, pasteText);
    const double ms = (clock_gettime_nsec_np(CLOCK_THREAD_CPUTIME_ID) - begin) / 1e6;
    std::printf("4k paste at %lu: %.3f ms trim / %.3f ms AppKit CPU\n", offset, trim, ms);
    CHECK(trim < 10);
    CHECK(ms < 100);
    const auto expected = std::string(base).insert(offset, 1000, 'b');
    CHECK(node.last_committed == expected);
    CHECK(SelectionTestApp::value == expected && expected == editor.string.UTF8String);
    CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(offset + 1000, 0)));
  }
}

void test_rejected_keystroke_preserves_undo() {
  reset_app("12");
  SelectionTestApp::max_length = 4;
  LiveInput live(124u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(2, 0);
  NSUndoManager *history = editor.undoManager;
  SelectionTestApp::batches.clear();
  live.key(@"3", kVK_ANSI_3);
  expect_edit("123", 3);
  live.key(@"4", kVK_ANSI_4);
  expect_edit("1234", 4);
  [editor breakUndoCoalescing];
  CHECK(history.canUndo);
  live.key(@"9", kVK_ANSI_9);
  CHECK(SelectionTestApp::batches.empty() && [editor.string isEqualToString:@"1234"]);
  CHECK(history == editor.undoManager && history.canUndo);
  [history undo];
  CHECK([editor.string isEqualToString:@"12"] && !history.canUndo && history.canRedo);
  expect_edit("12", 2);
  [history redo];
  CHECK([editor.string isEqualToString:@"1234"] && !history.canRedo);
  expect_edit("1234", 4);
}

void test_partially_accepted_edit_undo() {
  for (bool marked : {false, true}) {
    reset_app("12");
    SelectionTestApp::max_length = 4;
    LiveInput live(125u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(1, 0);
    SelectionTestApp::batches.clear();
    const NSRange automatic = NSMakeRange(NSNotFound, 0);
    if (marked) {
      [editor setMarkedText:@"abc" selectedRange:NSMakeRange(3, 0) replacementRange:automatic];
      expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "abc");
    }
    [editor insertText:@"345" replacementRange:automatic];
    drain_editor_callbacks();
    if (marked) expect_commit("34", "1342", 3);
    else expect_edit("1342", 3);
    CHECK([editor.string isEqualToString:@"1342"]);
    NSUndoManager *history = editor.undoManager;
    CHECK(history.canUndo);
    [history undo];
    CHECK([editor.string isEqualToString:@"12"] && history.canRedo);
    expect_edit("12", 1);
    [history redo];
    CHECK([editor.string isEqualToString:@"1342"]);
    expect_edit("1342", 3);
  }
}

void test_tab_reselects_only_field() {
  for (bool multiline : {false, true}) {
    reset_app("abc");
    SelectionTestApp::multiline = multiline;
    LiveInput live(116u);
    NSTextView *editor = live.focus();
    for (int i = 0; i < 2; ++i) {
      editor.selectedRange = NSMakeRange(2u, 0u);
      SelectionTestApp::batches.clear();
      live.key(@"\t", kVK_Tab);
      editor = (NSTextView *)live.field.currentEditor;
      CHECK(editor != nil && live.window.firstResponder == editor);
      CHECK(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});
      expect_move(0u, 3u);
      editor.selectedRange = NSMakeRange(1u, 0u);
      expect_move(1u, 1u);
    }
    [live.window makeFirstResponder:nil];
    CHECK(SelectionTestApp::focus_events ==
          std::vector<uint32_t>({NV_INTERACTION_EVENT_FOCUS, NV_INTERACTION_EVENT_BLUR}));
  }
}

void test_ime_replaces_text_across_marked_range() {
  const NSRange automatic = NSMakeRange(NSNotFound, 0u);
  for (bool extend : {false, true}) {
    reset_app("abcd");
    LiveInput live(117u);
    NSTextView *editor = live.focus();
    editor.selectedRange = NSMakeRange(2u, 0u);
    SelectionTestApp::batches.clear();
    [editor setMarkedText:@"x" selectedRange:NSMakeRange(1u, 0u) replacementRange:automatic];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "x");
    [editor setMarkedText:@"yz" selectedRange:NSMakeRange(2u, 0u)
          replacementRange:extend ? NSMakeRange(1u, 2u) : automatic];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "yz");
    [editor setMarkedText:@"yzw" selectedRange:NSMakeRange(3u, 0u) replacementRange:automatic];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "yzw");
    [editor setMarkedText:@"你" selectedRange:NSMakeRange(1u, 0u) replacementRange:automatic];
    expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "你");
    [editor insertText:@"K" replacementRange:automatic];
    drain_editor_callbacks();
    expect_commit("K", extend ? "aKcd" : "abKcd", extend ? 2u : 3u);
  }
}

void test_max_length_preserves_unedited_text() {
  reset_app("1234");
  SelectionTestApp::max_length = 4u;
  LiveInput live(118u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(1u, 0u);
  SelectionTestApp::batches.clear();
  live.key(@"9", kVK_ANSI_9);
  CHECK([editor.string isEqualToString:@"1234"]);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(1u, 0u)));
  CHECK(SelectionTestApp::value == "1234" && SelectionTestApp::batches.empty());
  [editor deleteForward:nil];
  expect_edit("134", 1u);
  live.key(@"2", kVK_ANSI_2);
  expect_edit("1234", 2u);
  [editor deleteBackward:nil];
  expect_edit("134", 1u);

  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(editor, @"12");
  expect_edit("12", 2u);
  editor.selectedRange = NSMakeRange(1u, 0u);
  expect_move(1u, 1u);
  paste(editor, @"789");
  expect_edit("1782", 3u);
  CHECK([editor.string isEqualToString:@"1782"]);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(3u, 0u)));

  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(editor, @"1234");
  expect_edit("1234", 4u);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  paste(editor, @"999");
  expect_edit("1994", 3u);
  CHECK([editor.string isEqualToString:@"1994"]);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  paste(editor, @"🚀e\u0301x");
  expect_edit("1🚀e\u0301" "4", 8u);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(5u, 0u)));
  CHECK([editor.string isEqualToString:@"1🚀e\u03014"]);
  // An equal first character can hide the actual insertion from a string diff.
  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(editor, @"123");
  expect_edit("123", 3u);
  editor.selectedRange = NSMakeRange(1u, 0u);
  expect_move(1u, 1u);
  paste(editor, @"29");
  expect_edit("1223", 2u);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(2u, 0u)));
  // Only a short prefix of a large paste can fit.
  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(editor, [@"a" stringByPaddingToLength:2048 withString:@"b" startingAtIndex:0]);
  expect_edit("abbb", 4);
}

// AppKit can end a preedit without a text notification. Submit and the
// next app frame must honor the same limit as an ordinary edit.
void test_limit_on_silent_ime_commit() {
  for (bool submit : {false, true}) {
    nv::text_input::apple::TextInputPluginState state;
    auto &node = state.nodes[7u];
    node.composing = true;
    node.last_committed = "12";
    node.max_length = 4;
    node.last_selection = nv::text_input::TextSelection{1u, 1u};
    const nv::text_input::TextSelection caret{4u, 4u};
    if (submit) {
      CHECK(state.handle_submit(7u, @"17892", NO, caret));
    } else {
      state.should_apply_app_text(nil, 7u, @"12", 0u, @"17892", NO, caret);
    }
    CHECK(!node.composing && node.last_committed == "1782");
    CHECK(node.last_selection == (nv::text_input::TextSelection{3u, 3u}));
  }
}

void test_ime_at_length_limit() {
  reset_app("1🚀2");
  SelectionTestApp::max_length = 4;
  LiveInput live(119u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(3u, 0u);
  SelectionTestApp::batches.clear();
  const NSRange automatic = NSMakeRange(NSNotFound, 0u);
  [editor setMarkedText:@"にほ" selectedRange:NSMakeRange(2u, 0u) replacementRange:automatic];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "にほ");
  [editor setMarkedText:@"にほん" selectedRange:NSMakeRange(3u, 0u) replacementRange:automatic];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_UPDATE, "にほん");
  [editor insertText:@"日本" replacementRange:automatic];
  drain_editor_callbacks();
  expect_commit("日", "1🚀日2", 8u);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(4u, 0u)));
  CHECK([editor.string isEqualToString:@"1🚀日2"]);
}

void test_tab_closes_preedit_without_losing_focus() {
  reset_app("ab");
  LiveInput live(120u);
  NSTextView *editor = live.focus();
  editor.selectedRange = NSMakeRange(1u, 0u);
  SelectionTestApp::batches.clear();
  [editor setMarkedText:@"に" selectedRange:NSMakeRange(1u, 0u) replacementRange:editor.selectedRange];
  expect_composition(NV_TEXT_INPUT_EVENT_COMPOSITION_START, "に");
  SelectionTestApp::value = "reset";
  ++SelectionTestApp::value_gen;
  live.rerender();
  live.key(@"\t", kVK_Tab);
  editor = (NSTextView *)live.field.currentEditor;
  CHECK(editor != nil && live.window.firstResponder == editor);
  CHECK(SelectionTestApp::focus_events == std::vector<uint32_t>{NV_INTERACTION_EVENT_FOCUS});
  CHECK([editor.string isEqualToString:@"reset"]);
  CHECK(!editor.hasMarkedText);
  const auto &events = SelectionTestApp::batches;
  CHECK(!events.empty() && events.front().size() == 1u &&
        events.front()[0].kind == NV_TEXT_INPUT_EVENT_COMPOSITION_END && events.front()[0].text.empty());
  SelectionTestApp::batches.clear();
  editor.selectedRange = NSMakeRange(2u, 0u);
  expect_move(2u, 2u);
}

}  // namespace

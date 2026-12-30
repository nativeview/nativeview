#pragma once

#import "LiveInput.h"
#import "../State.h"
#import <Carbon/Carbon.h>

namespace {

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

  // Use a private pasteboard so this exercises TextKit paste without changing the clipboard.
  NSPasteboard *pasteboard = [NSPasteboard pasteboardWithUniqueName];
  const auto paste = [&](NSString *text) {
    [pasteboard clearContents];
    CHECK([pasteboard setString:text forType:NSPasteboardTypeString]);
    CHECK([editor readSelectionFromPasteboard:pasteboard]);
  };
  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(@"12");
  expect_edit("12", 2u);
  editor.selectedRange = NSMakeRange(1u, 0u);
  expect_move(1u, 1u);
  paste(@"789");
  expect_edit("1782", 3u);
  CHECK([editor.string isEqualToString:@"1782"]);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(3u, 0u)));

  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(@"1234");
  expect_edit("1234", 4u);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  paste(@"999");
  expect_edit("1994", 3u);
  CHECK([editor.string isEqualToString:@"1994"]);
  editor.selectedRange = NSMakeRange(1u, 2u);
  expect_move(1u, 3u);
  paste(@"🚀e\u0301x");
  expect_edit("1🚀e\u0301" "4", 8u);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(5u, 0u)));
  CHECK([editor.string isEqualToString:@"1🚀e\u03014"]);
  // An equal first character can hide the actual insertion from a string diff.
  [editor selectAll:nil];
  SelectionTestApp::batches.clear();
  paste(@"123");
  expect_edit("123", 3u);
  editor.selectedRange = NSMakeRange(1u, 0u);
  expect_move(1u, 1u);
  paste(@"29");
  expect_edit("1223", 2u);
  CHECK(NSEqualRanges(editor.selectedRange, NSMakeRange(2u, 0u)));
  [pasteboard releaseGlobally];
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

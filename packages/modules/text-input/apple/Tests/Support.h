#pragma once

#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/text_input/nv_text_input_tables.generated.h>

namespace {

constexpr uint8_t kTextInputSlot = 20u;

inline void declare_tables_with_text_input(Nv02FrameBuilder &b) {
  b.declare_core_tables().declare({
      Key64{NV_TABLE_TEXT_INPUT_KEY},
      Key64{NV_TABLE_TEXT_INPUT_SCHEMA_HASH},
      kTextInputSlot,
      NV_TABLE_TEXT_INPUT_DENSE == 0,
      static_cast<uint16_t>(NV_TABLE_TEXT_INPUT_FLAGS),
      NV_TABLE_TEXT_INPUT_DEFAULTS,
      NV_TABLE_TEXT_INPUT_WORD_EFFECTS,
      NV_TABLE_TEXT_INPUT_STR_WORDS,
      NV_TABLE_TEXT_INPUT_RESOURCE_WORDS,
      NV_TABLE_TEXT_INPUT_NAME,
      static_cast<uint8_t>(NV_TABLE_TEXT_INPUT_REALIZATION_PRIORITY),
  });
}

inline void fire_did_change(NSTextField *field, NSTextView *editor = nil) {
  NSDictionary *info = editor != nil ? @{@"NSFieldEditor" : editor} : nil;
  [field.delegate controlTextDidChange:[NSNotification notificationWithName:NSControlTextDidChangeNotification
                                                                     object:field
                                                                   userInfo:info]];
}

/// Focuses `field` as a click or Tab does: `makeFirstResponder:` in its window (one is created
/// around the field's root view on first use) attaches the field editor. A no-op when focused.
inline void focus_text_field(NSTextField *field) {
  NSWindow *win = field.window;
  if (win == nil) {
    static NSMutableArray<NSWindow *> *windows = [NSMutableArray array];
    NSView *root = field;
    while (root.superview != nil) root = root.superview;
    win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 320, 120)
                                      styleMask:NSWindowStyleMaskTitled
                                        backing:NSBackingStoreBuffered
                                          defer:NO];
    win.releasedWhenClosed = NO;
    win.contentView = root;
    [windows addObject:win];
  }
  if (field.currentEditor != nil && win.firstResponder == field.currentEditor) return;
  [win makeFirstResponder:field];
}

inline void blur_text_field(NSTextField *field) { [field.window makeFirstResponder:nil]; }

/// Wait for the notifications queued by the last AppKit operation, even on a busy host.
inline void drain_editor_callbacks() {
  __block bool drained = false;
  dispatch_async(dispatch_get_main_queue(), ^{ drained = true; });
  CHECK(macos_test::run_loop_until(^bool { return drained; }));
}

}  // namespace

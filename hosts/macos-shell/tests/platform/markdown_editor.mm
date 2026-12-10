// Kitchen-sink `Markdown & Rich Text` section on real AppKit views: the `MarkdownInput` editor
// (`nv.text_input` multiline field) tracks the native field-editor selection, the toolbar formats
// that selection, typing re-renders the split preview, preview task checkboxes edit the source,
// and the mode buttons swap editor / preview. Runs against `NV_TEST_KITCHEN_SINK_DYLIB`
// (skips without it); `NV_KS_QA_DIR` also writes `macos-markdown.png`.

#import <AppKit/AppKit.h>

#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/image/apple/plugin.h>
#import <nv/macos_shell/component_view.h>
#import <nv/svg/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>

#include <cstdio>
#include <cstdlib>
#include <functional>

namespace {

int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

void pump(NSTimeInterval secs) {
  [[NSRunLoop mainRunLoop] runUntilDate:[NSDate dateWithTimeIntervalSinceNow:secs]];
}

/// First view under `root` (depth first, document order) matching `pred`.
NSView *find_view(NSView *root, const std::function<bool(NSView *)> &pred) {
  if (pred(root)) return root;
  for (NSView *sub in root.subviews) {
    if (NSView *hit = find_view(sub, pred)) return hit;
  }
  return nil;
}

/// Polls the runloop until `pred` finds a view (or 4 s pass).
NSView *await_view(NSView *root, const std::function<bool(NSView *)> &pred) {
  for (int i = 0; i < 400; ++i) {
    [root layoutSubtreeIfNeeded];
    if (NSView *hit = find_view(root, pred)) return hit;
    pump(0.01);
  }
  return nil;
}

bool await(const std::function<bool()> &cond) {
  for (int i = 0; i < 400; ++i) {
    if (cond()) return true;
    pump(0.01);
  }
  return cond();
}

NSTextField *editor_field(NSView *root) {
  return (NSTextField *)await_view(root, [](NSView *v) {
    return [v isKindOfClass:[NSTextField class]] && ((NSTextField *)v).isEditable &&
           [((NSTextField *)v).stringValue hasPrefix:@"### Standup notes"];
  });
}

/// Pressable node (`NvAppleNodePressRecognizer`) whose accessibility label is `label`, or whose
/// label subtree reads `label`.
NvAppleContainerView *pressable(NSView *root, NSString *label) {
  return (NvAppleContainerView *)await_view(root, [label](NSView *v) {
    if (![v isKindOfClass:[NvAppleContainerView class]] || !nv::apple::takes_node_presses(v)) return false;
    if ([v.accessibilityLabel isEqualToString:label]) return true;
    return find_view(v, [label](NSView *t) {
             return [t isKindOfClass:[NSTextField class]] && [((NSTextField *)t).stringValue isEqualToString:label];
           }) != nil;
  });
}

bool has_label(NSView *root, NSString *text) {
  return find_view(root, [text](NSView *v) {
           return [v isKindOfClass:[NSTextField class]] && !((NSTextField *)v).isEditable &&
                  [((NSTextField *)v).stringValue containsString:text];
         }) != nil;
}

void press(RCTNvMacComponentView *view, NSString *label) {
  NvAppleContainerView *target = pressable(view, label);
  CHECK(target != nil);
  if (target == nil) {
    std::fprintf(stderr, "  no pressable '%s'\n", label.UTF8String);
    return;
  }
  [view simulatePressOnNodeId:target.nvNodeId atPoint:CGPointMake(2, 2)];
  pump(0.05);
}

}  // namespace

int main() {
  @autoreleasepool {
    const char *dylib = std::getenv("NV_TEST_KITCHEN_SINK_DYLIB");
    if (dylib == nullptr || *dylib == '\0') {
      std::printf("SKIP: NV_TEST_KITCHEN_SINK_DYLIB unset\n");
      return 0;
    }
    [NSApplication sharedApplication];
    RCTNvMacComponentView *view = [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 1280, 2000)];
    [view registerTablePlugin:nv::svg::apple::make_svg_paint_component()];
    [view registerTablePlugin:nv::image::apple::make_image_view_component()];
    [view registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 1280, 2000)
                                                   styleMask:NSWindowStyleMaskTitled
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.contentView = view;
    NSError *err = nil;
    CHECK([view loadNvDylibAtPath:@(dylib) surfaceId:1u error:&err]);
    CHECK([view applyPropsDictionary:@{@"section" : @"markdown"}]);

    // 1. Mounted: rendered document (table cell, code title, task item) and the split editor.
    NSTextField *editor = editor_field(view);
    CHECK(editor != nil);
    if (editor == nil) return 1;
    CHECK(await([&] { return has_label(view, @"Cmd/Ctrl+Enter") && has_label(view, @"editor.rs"); }));
    CHECK(has_label(view, @"Toolbar formatting") && has_label(view, @"21 words"));
    // GFM tables scroll horizontally in a native `NSScrollView` (not only a clipping box).
    NSView *headerCell = find_view(view, [](NSView *v) {
      return [v isKindOfClass:[NSTextField class]] && [((NSTextField *)v).stringValue isEqualToString:@"Shortcut"];
    });
    NSScrollView *tableScroll = headerCell.enclosingScrollView;
    // Its own scroller, not a page-level one (those also hold the editor below the table).
    CHECK(tableScroll != nil && ![editor isDescendantOf:tableScroll]);
    // The split textarea fills its pane (the row is as tall as the preview).
    CHECK(editor.superview != nil && editor.frame.size.height >= editor.superview.bounds.size.height - 1.0);

    // 2. Native selection -> Bold wraps exactly the selected word and keeps it selected.
    CHECK([window makeFirstResponder:editor]);
    NSTextView *fe = (NSTextView *)editor.currentEditor;
    CHECK([fe isKindOfClass:[NSTextView class]]);
    const NSRange word = [editor.stringValue rangeOfString:@"renderer"];
    fe.selectedRange = word;
    pump(0.05);
    press(view, @"Bold (Cmd/Ctrl+B)");
    CHECK(await([&] { return [editor.stringValue containsString:@"**renderer**"]; }));
    CHECK(NSEqualRanges(fe.selectedRange, NSMakeRange(word.location + 2, word.length)));
    CHECK(await([&] { return has_label(view, @"renderer"); }));
    // Bold again on the same selection unwraps (toggle reflects the active format).
    press(view, @"Bold (Cmd/Ctrl+B)");
    CHECK(await([&] { return ![editor.stringValue containsString:@"**renderer**"]; }));

    // 3. Italic on a fresh selection, then Undo restores the source.
    NSString *beforeItalic = [editor.stringValue copy];
    fe.selectedRange = [editor.stringValue rangeOfString:@"reviews"];
    pump(0.05);
    press(view, @"Italic (Cmd/Ctrl+I)");
    CHECK(await([&] { return [editor.stringValue containsString:@"*reviews*"]; }));
    press(view, @"Undo (Cmd/Ctrl+Z)");
    CHECK(await([&] { return [editor.stringValue isEqualToString:beforeItalic]; }));

    // 4. Heading cycles the caret line `### ` -> paragraph.
    fe.selectedRange = NSMakeRange(6, 0);
    pump(0.05);
    press(view, @"Heading (cycles H1, H2, H3, paragraph)");
    CHECK(await([&] { return [editor.stringValue hasPrefix:@"Standup notes"]; }));

    // 5. Typing through the field editor re-renders the preview and the stats.
    fe.selectedRange = NSMakeRange(editor.stringValue.length, 0);
    [fe insertText:@"\nTyped on AppKit" replacementRange:fe.selectedRange];
    CHECK(await([&] { return has_label(view, @"Typed on AppKit"); }));
    CHECK(await([&] { return has_label(view, @"23 words"); }));

    // 6. Preview task checkbox edits the source (`- [ ]` -> `- [x]`).
    press(view, @"Mention completion");
    CHECK(await([&] { return [editor.stringValue containsString:@"- [x] Mention completion"]; }));

    if (const char *qa = std::getenv("NV_KS_QA_DIR"); qa != nullptr && *qa != '\0') {
      [view layoutSubtreeIfNeeded];
      NSBitmapImageRep *rep = [view bitmapImageRepForCachingDisplayInRect:view.bounds];
      [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
      NSData *png = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
      CHECK([png writeToFile:[@(qa) stringByAppendingPathComponent:@"macos-markdown.png"] atomically:YES]);
    }

    // 7. Preview mode removes the editor; Write mode brings it back with the edited source.
    press(view, @"Preview");
    CHECK(await([&] { return editor.window == nil || editor.isHiddenOrHasHiddenAncestor; }));
    press(view, @"Write");
    NSTextField *again = (NSTextField *)await_view(view, [](NSView *v) {
      return [v isKindOfClass:[NSTextField class]] && ((NSTextField *)v).isEditable &&
             [((NSTextField *)v).stringValue containsString:@"Typed on AppKit"];
    });
    CHECK(again != nil);

    [view teardownNvSession];
  }
  if (g_failures != 0) std::fprintf(stderr, "%d failure(s)\n", g_failures);
  else std::printf("macos markdown editor: ok\n");
  return g_failures == 0 ? 0 : 1;
}

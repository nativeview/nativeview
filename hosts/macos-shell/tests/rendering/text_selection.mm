// Exhaustive edge-case test suite for unified macOS `NvAppleStaticTextView` + lazy window-shared
// `NvMacSelectionEditor`: selection lifecycle, multi-window isolation, keyboard/clipboard/menu
// validation, `user-select: all`, `NvAppleNodePressRecognizer` coexistence, click-outside
// dismissal, live mutations, BiDi/emoji UTF-16 ranges, VoiceOver APIs, padded `nvContentBox`
// pixel-exact zero-jump parity, scroll-cull pinning, appearance switching, and recycle cleanup.

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/text_layout.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/generated/nv_tables.generated.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <vector>

namespace {

NSWindow *make_window(CGFloat w = 500.0, CGFloat h = 400.0) {
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, w, h)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered
                                                  defer:NO];
  win.releasedWhenClosed = NO;
  return win;
}

NSEvent *make_mouse_event(NSEventType type, NSWindow *win, NSPoint pt, NSInteger clicks = 1,
                          NSEventModifierFlags mods = 0) {
  return [NSEvent mouseEventWithType:type
                            location:pt
                       modifierFlags:mods
                           timestamp:0
                        windowNumber:win.windowNumber
                             context:nil
                         eventNumber:clicks
                          clickCount:clicks
                            pressure:1.0];
}

struct InkBox {
  CGFloat left = INFINITY, right = -INFINITY, top = INFINITY, bottom = -INFINITY;
};

std::vector<InkBox> render_ink_lines(NSView *view, CGSize box) {
  constexpr NSInteger kScale = 2;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(std::ceil(box.width)) * kScale
                                                                  pixelsHigh:static_cast<NSInteger>(std::ceil(box.height)) * kScale
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
  rep.size = box;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  const unsigned char *px = rep.bitmapData;
  const NSInteger stride = rep.bytesPerRow, w = rep.pixelsWide, h = rep.pixelsHigh;
  std::vector<InkBox> lines;
  bool inLine = false;
  for (NSInteger y = 0; y <= h; ++y) {
    NSInteger left = -1, right = -1;
    for (NSInteger x = 0; y < h && x < w; ++x) {
      if (px[y * stride + x * 4 + 3] <= 64u) continue;
      if (left < 0) left = x;
      right = x;
    }
    const CGFloat row = static_cast<CGFloat>(y) / kScale;
    if (left >= 0) {
      if (!inLine) lines.push_back(InkBox{INFINITY, -INFINITY, row, row});
      inLine = true;
      InkBox &line = lines.back();
      line.left = std::min(line.left, static_cast<CGFloat>(left) / kScale);
      line.right = std::max(line.right, static_cast<CGFloat>(right + 1) / kScale);
      line.bottom = row + 1.0 / kScale;
    } else {
      inLine = false;
    }
  }
  return lines;
}

// 1. At-rest invariants, empty/non-selectable decline, Tab key-view loop exclusion.
void test_at_rest_and_decline() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *vStatic = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 200, 30)];
  vStatic.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Non-selectable"];
  NvAppleStaticTextView *vEmpty = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 50, 200, 30)];
  vEmpty.nvSelectable = YES;
  [root addSubview:vStatic];
  [root addSubview:vEmpty];

  CHECK(!vStatic.nvSelectable && !vStatic.nvSelectAll);
  CHECK(vStatic.nvActiveSelectionEditor == nil && vEmpty.nvActiveSelectionEditor == nil);
  CHECK(!vStatic.acceptsFirstResponder && !vStatic.canBecomeKeyView);
  CHECK(!vEmpty.acceptsFirstResponder && !vEmpty.canBecomeKeyView);
  CHECK([vStatic hitTest:NSMakePoint(20, 20)] == nil);
  CHECK([vEmpty hitTest:NSMakePoint(20, 60)] == nil);  // empty selectable text does not block clicks beneath it
  CHECK([vStatic nvBeginTextSelection] == nil);
  CHECK([vEmpty nvBeginTextSelection] == nil);

  // VoiceOver range set on non-selectable or empty view is a safe no-op.
  vStatic.accessibilitySelectedTextRange = NSMakeRange(0, 4);
  vEmpty.accessibilitySelectedTextRange = NSMakeRange(0, 4);
  CHECK(vStatic.nvActiveSelectionEditor == nil && vEmpty.nvActiveSelectionEditor == nil);

  // Detached view without a window declines selection cleanly.
  NvAppleStaticTextView *vDetached = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(0, 0, 100, 20)];
  vDetached.nvSelectable = YES;
  vDetached.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Detached"];
  CHECK([vDetached nvBeginTextSelection] == nil);

  [win close];
}

// 2. Single-window editor sharing, transfer, keyboard/clipboard/menu validation, Esc, click-outside.
void test_selection_keyboard_clipboard_and_dismissal() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *vA = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 300, 40)];
  vA.nvSelectable = YES;
  vA.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Hello 🌍 مرحبا שלום world"];
  [vA setNvContentBox:CGRectMake(8, 4, 284, 32)];

  NvAppleStaticTextView *vB = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 60, 300, 40)];
  vB.nvSelectable = YES;
  vB.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Second paragraph"];

  [root addSubview:vA];
  [root addSubview:vB];

  // VoiceOver programmatic range selection on emoji surrogate pair.
  vA.accessibilitySelectedTextRange = NSMakeRange(6, 2);
  NSTextView *ed = vA.nvActiveSelectionEditor;
  CHECK(ed != nil && win.firstResponder == ed);
  CHECK(NSEqualRects(ed.frame, NSMakeRect(8, 4, 284, 32)));
  CHECK([vA.accessibilitySelectedText isEqualToString:@"🌍"]);
  CHECK(NSEqualRanges(vA.accessibilitySelectedTextRange, NSMakeRange(6, 2)));
  CHECK(NSEqualRanges(vA.accessibilityVisibleCharacterRange, NSMakeRange(0, vA.stringValue.length)));

  // Menu validation: copy/selectAll enabled, cut/paste/delete disabled (non-editable).
  NSMenuItem *copyItem = [[NSMenuItem alloc] initWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
  NSMenuItem *cutItem = [[NSMenuItem alloc] initWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
  NSMenuItem *pasteItem = [[NSMenuItem alloc] initWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
  NSMenuItem *selAllItem = [[NSMenuItem alloc] initWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
  CHECK([ed validateUserInterfaceItem:copyItem]);
  CHECK([ed validateUserInterfaceItem:selAllItem]);
  CHECK(![ed validateUserInterfaceItem:cutItem]);
  CHECK(![ed validateUserInterfaceItem:pasteItem]);

  // Cmd+A + Cmd+C populates both plain text and RTF on NSPasteboard.
  [ed selectAll:nil];
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vA.stringValue.length)));
  NSPasteboard *pb = [NSPasteboard generalPasteboard];
  const NSInteger prevCount = pb.changeCount;
  [ed copy:nil];
  CHECK(pb.changeCount != prevCount);
  CHECK([[pb stringForType:NSPasteboardTypeString] isEqualToString:@"Hello 🌍 مرحبا שלום world"]);
  CHECK([pb dataForType:NSPasteboardTypeRTF] != nil);

  // Shift+Right / Shift+Left / Option+Shift+Right keyboard selection.
  ed.selectedRange = NSMakeRange(0, 0);
  CHECK(![ed validateUserInterfaceItem:copyItem]);  // empty selection disables Copy
  [ed moveRightAndModifySelection:nil];
  CHECK(ed.selectedRange.length == 1u);
  [ed moveWordRightAndModifySelection:nil];
  CHECK(ed.selectedRange.length >= 5u);
  [ed moveLeftAndModifySelection:nil];
  CHECK(ed.selectedRange.length >= 4u);

  // Transfer selection from vA -> vB reuses the exact same window-shared editor.
  NSTextView *edB = [vB nvBeginTextSelection];
  CHECK(edB == ed);
  CHECK(vA.nvActiveSelectionEditor == nil && vB.nvActiveSelectionEditor == ed);
  CHECK([ed.string isEqualToString:@"Second paragraph"]);
  CHECK(ed.selectedRange.length == 0u);

  // Click-outside on non-focusable NvAppleContainerView resigns & detaches editor.
  [root mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(450, 350))];
  CHECK(vB.nvActiveSelectionEditor == nil && win.firstResponder != ed);

  // Click-outside on non-focusable NvAppleContainerView must NOT resign an editable NSTextView.
  NSTextView *editableInput = [[NSTextView alloc] initWithFrame:NSMakeRect(10, 200, 200, 30)];
  editableInput.editable = YES;
  [root addSubview:editableInput];
  CHECK([win makeFirstResponder:editableInput]);
  [root mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(450, 350))];
  CHECK(win.firstResponder == editableInput);

  // Esc (`cancelOperation:`) clears selection and detaches editor.
  CHECK([vB nvBeginTextSelection] == ed);
  ed.selectedRange = NSMakeRange(0, 6);
  [ed cancelOperation:nil];
  CHECK(vB.nvActiveSelectionEditor == nil && win.firstResponder != ed);

  [win close];
}

// 3. Multi-window isolation, moving views across windows, and window close while selected.
void test_multi_window_and_appearance() {
  NSWindow *w1 = make_window();
  NSWindow *w2 = make_window();
  NvAppleContainerView *r1 = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  NvAppleContainerView *r2 = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  w1.contentView = r1;
  w2.contentView = r2;

  NvAppleStaticTextView *v1 = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 250, 30)];
  v1.nvSelectable = YES;
  v1.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Window one text"];
  [r1 addSubview:v1];

  NvAppleStaticTextView *v2 = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 250, 30)];
  v2.nvSelectable = YES;
  v2.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Window two text"];
  [r2 addSubview:v2];

  NSTextView *ed1 = [v1 nvBeginTextSelection];
  NSTextView *ed2 = [v2 nvBeginTextSelection];
  CHECK(ed1 != nil && ed2 != nil && ed1 != ed2);
  ed1.selectedRange = NSMakeRange(0, 6);
  ed2.selectedRange = NSMakeRange(7, 3);
  // Selecting in w2 must not disturb w1's selection.
  CHECK(v1.nvActiveSelectionEditor == ed1 && NSEqualRanges(ed1.selectedRange, NSMakeRange(0, 6)));
  CHECK(v2.nvActiveSelectionEditor == ed2 && NSEqualRanges(ed2.selectedRange, NSMakeRange(7, 3)));

  // Appearance switch Light <-> Dark while selected preserves selection cleanly.
  w1.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
  v1.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Window one text"
                                                             attributes:@{NSForegroundColorAttributeName: NSColor.whiteColor}];
  CHECK(v1.nvActiveSelectionEditor == ed1 && NSEqualRanges(ed1.selectedRange, NSMakeRange(0, 6)));
  w1.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
  CHECK(v1.nvActiveSelectionEditor == ed1);

  // Moving v1 from w1 -> w2 detaches ed1, and re-selecting uses w2's shared ed2.
  [v1 removeFromSuperview];
  CHECK(v1.nvActiveSelectionEditor == nil);
  [r2 addSubview:v1];
  CHECK([v1 nvBeginTextSelection] == ed2);
  CHECK(v2.nvActiveSelectionEditor == nil && v1.nvActiveSelectionEditor == ed2);

  // Closing both windows while v1 is actively selected must not crash.
  [w1 close];
  [w2 close];
}

// 4. Live mutations while selected, user-select: all, pressable coexistence, VoiceOver ranges.
void test_live_mutations_select_all_press_and_a11y() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 300, 40)];
  v.nvSelectable = YES;
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Initial long text content"];
  [root addSubview:v];

  NSTextView *ed = [v nvBeginTextSelection];
  CHECK(ed != nil);
  ed.selectedRange = NSMakeRange(10, 12);

  // Frame resize, contentBox, maxLines, text shrink, and empty-text clear while selected.
  [v setFrameSize:NSMakeSize(220, 60)];
  CHECK(NSEqualRects(ed.frame, NSMakeRect(0, 0, 220, 60)));
  [v setNvContentBox:CGRectMake(6, 4, 200, 50)];
  CHECK(NSEqualRects(ed.frame, NSMakeRect(6, 4, 200, 50)));
  v.nvMaxLines = 2u;
  CHECK(ed.textContainer.maximumNumberOfLines == 2u);
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Tiny"];
  CHECK(NSMaxRange(ed.selectedRange) <= 4u && [ed.string isEqualToString:@"Tiny"]);
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@""];
  CHECK(v.nvActiveSelectionEditor == nil);  // empty text detaches editor cleanly

  // VoiceOver range/frame queries when idle and out-of-bounds clamping.
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"VoiceOver 🌍 check"];
  CHECK([[v accessibilityStringForRange:NSMakeRange(0, 9)] isEqualToString:@"VoiceOver"]);
  CHECK([[v accessibilityStringForRange:NSMakeRange(10, 2)] isEqualToString:@"🌍"]);
  CHECK([[v accessibilityStringForRange:NSMakeRange(99, 5)] isEqualToString:@""]);
  CHECK(!NSIsEmptyRect([v accessibilityFrameForRange:NSMakeRange(0, 9)]));

  // `user-select: all` selects entire text on single click.
  NvAppleStaticTextView *vAll = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 90, 300, 40)];
  vAll.nvSelectable = YES;
  vAll.nvSelectAll = YES;
  vAll.attributedStringValue = [[NSAttributedString alloc] initWithString:@"sk_live_1234567890"];
  [root addSubview:vAll];
  [vAll mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(40, 110), 1)];
  CHECK(vAll.nvActiveSelectionEditor == ed);
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vAll.stringValue.length)));
  [ed cancelOperation:nil];
  CHECK(vAll.nvActiveSelectionEditor == nil);

  // Pressable + selectable text (`NvAppleNodePressRecognizer`) does not hijack single-click.
  NvAppleStaticTextView *vLink = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 150, 300, 40)];
  vLink.nvSelectable = YES;
  vLink.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Interactive link"];
  [vLink addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:vLink action:@selector(description)]];
  [root addSubview:vLink];
  [vLink mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(40, 170), 1)];
  CHECK(vLink.nvActiveSelectionEditor == nil);

  // Disabling nvSelectable or hiding the view while selected detaches immediately.
  CHECK([v nvBeginTextSelection] == ed);
  v.hidden = YES;
  CHECK(v.nvActiveSelectionEditor == nil);
  CHECK([v nvBeginTextSelection] == nil);  // hidden view declines selection
  v.hidden = NO;
  CHECK([v nvBeginTextSelection] == ed);
  v.nvSelectable = NO;
  CHECK(v.nvActiveSelectionEditor == nil);

  // `white-space: pre` (`nvNoWrap = YES`) keeps lines unwrapped in the selection editor (no jump).
  NvAppleStaticTextView *vPre = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 210, 80, 40)];
  vPre.nvSelectable = YES;
  vPre.nvNoWrap = YES;
  vPre.attributedStringValue = [[NSAttributedString alloc] initWithString:@"const very_long_unwrapped_code_line = 42;\nline2"];
  [root addSubview:vPre];
  NSTextView *preEd = [vPre nvBeginTextSelection];
  CHECK(preEd == ed);
  CHECK(!preEd.textContainer.widthTracksTextView);
  CHECK([vPre accessibilityLineForIndex:0] == 0);
  CHECK([vPre accessibilityLineForIndex:43] == 1);
  CHECK(NSEqualRanges([vPre accessibilityRangeForLine:1], NSMakeRange(42, 5)));
  [vPre nvResetForRecycle];
  CHECK(vPre.nvActiveSelectionEditor == nil);
  CHECK(!vPre.nvSelectable && !vPre.nvSelectAll && !vPre.nvNoWrap && preEd.textStorage.length == 0u);

  [win close];
}

// 5. Padded `nvContentBox` pixel-exact zero-jump parity between CoreText and lazy NSTextView.
void test_padded_content_box_zero_jump_parity() {
  NSWindow *win = make_window(420, 220);
  NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 420, 220)];
  win.contentView = content;

  NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
  ps.minimumLineHeight = 24.0;
  ps.maximumLineHeight = 24.0;
  NSAttributedString *attr = [[NSAttributedString alloc] initWithString:@"HHHHHH HHHHHH HHHHHH HHHHHH"
                                                             attributes:@{
                                                               NSFontAttributeName: [NSFont systemFontOfSize:14.0],
                                                               NSForegroundColorAttributeName: NSColor.blackColor,
                                                               NSParagraphStyleAttributeName: ps,
                                                             }];
  const CGSize box = NSMakeSize(160.0, 96.0);
  NvAppleStaticTextView *label = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(20, 20, box.width, box.height)];
  label.nvSelectable = YES;
  label.nvMaxLines = 2u;
  label.nvOverline = YES;
  label.nvOverlineColor = NSColor.blackColor;
  [label setNvContentBox:CGRectMake(12.0, 10.0, 136.0, 76.0)];
  label.attributedStringValue = attr;
  [content addSubview:label];

  const std::vector<InkBox> idleLines = render_ink_lines(label, box);
  NSTextView *ed = [label nvBeginTextSelection];
  CHECK(ed != nil);
  ed.selectedRange = NSMakeRange(0, 0);
  const std::vector<InkBox> activeLines = render_ink_lines(label, box);
  CHECK(!idleLines.empty() && idleLines.size() == activeLines.size());
  for (size_t i = 0; i < std::min(idleLines.size(), activeLines.size()); ++i) {
    CHECK(std::fabs(idleLines[i].top - activeLines[i].top) <= 0.5);
    CHECK(std::fabs(idleLines[i].bottom - activeLines[i].bottom) <= 0.5);
    CHECK(std::fabs(idleLines[i].left - activeLines[i].left) <= 0.5);
    CHECK(std::fabs(idleLines[i].right - activeLines[i].right) <= 0.5);
  }
  [win close];
}

// 6. Scroll-cull pinning (real vertical FlexDirection::Column 4000pt NSScrollView) + recycle pool.
void test_scroll_cull_pinning_and_recycle() {
  NSWindow *win = make_window(400, 400);
  RCTNvMacComponentView *rv = macos_test::make_view();
  win.contentView = rv;
  [rv.nvHost updateSurfaceWidth:400.0f height:400.0f scaleFactor:1.0f];

  nv::host::Nv02Writer w;
  constexpr uint32_t kScroll = 2u, kRowBase = 10u, kRowCount = 40u;
  w.create(1u);
  w.create(kScroll);
  w.set_children(1u, std::array{kScroll});
  CHECK(w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_DIRECTION, NV_FLEX_DIRECTION_COLUMN));
  CHECK(w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(400)));
  CHECK(w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(400)));
  CHECK(w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL));
  std::vector<uint32_t> kids;
  for (uint32_t i = 0u; i < kRowCount; ++i) {
    const uint32_t id = kRowBase + i;
    w.create(id);
    kids.push_back(id);
    CHECK(w.set_str(id, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Selectable row text"));
    CHECK(w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(100)));
    CHECK(w.set(id, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f));
    CHECK(w.set(id, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT));
  }
  w.set_children(kScroll, kids);
  const auto frame = w.finish(1u);
  CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);

  NSView *row0View = [rv nativeViewForNodeId:kRowBase];
  NSView *row1View = [rv nativeViewForNodeId:kRowBase + 1u];
  CHECK([row0View isKindOfClass:[NvAppleStaticTextView class]]);
  CHECK([row1View isKindOfClass:[NvAppleStaticTextView class]]);
  NvAppleStaticTextView *row0 = (NvAppleStaticTextView *)row0View;
  NSTextView *selEd = [row0 nvBeginTextSelection];
  CHECK(selEd != nil && win.firstResponder == selEd);
  selEd.selectedRange = NSMakeRange(0, 10);

  // Scroll 2000pt down: unselected row1 MUST be culled, while selected row0 MUST stay pinned!
  [rv.nvHost dispatchScrollOnNodeId:kScroll x:0.0f y:2000.0f contentWidth:400.0f contentHeight:4000.0f];
  CHECK([rv nativeViewForNodeId:kRowBase + 1u] == nil);
  CHECK([rv nativeViewForNodeId:kRowBase] == row0View);
  CHECK(row0.nvActiveSelectionEditor == selEd);
  CHECK(NSEqualRanges(selEd.selectedRange, NSMakeRange(0, 10)));

  // Clear selection (Esc) and scroll further -> row0 is no longer pinned and culls cleanly!
  [selEd cancelOperation:nil];
  CHECK(row0.nvActiveSelectionEditor == nil);
  [rv.nvHost dispatchScrollOnNodeId:kScroll x:0.0f y:2600.0f contentWidth:400.0f contentHeight:4000.0f];
  CHECK([rv nativeViewForNodeId:kRowBase] == nil);

  // Scroll back to top -> row0 re-realizes from unified pool cleanly with zero stale selection.
  [rv.nvHost dispatchScrollOnNodeId:kScroll x:0.0f y:0.0f contentWidth:400.0f contentHeight:4000.0f];
  NSView *row0Again = [rv nativeViewForNodeId:kRowBase];
  CHECK([row0Again isKindOfClass:[NvAppleStaticTextView class]]);
  CHECK(((NvAppleStaticTextView *)row0Again).nvSelectable == YES);
  CHECK(((NvAppleStaticTextView *)row0Again).nvActiveSelectionEditor == nil);

  [rv.nvHost teardownSession];
  [win close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_at_rest_and_decline();
    test_selection_keyboard_clipboard_and_dismissal();
    test_multi_window_and_appearance();
    test_live_mutations_select_all_press_and_a11y();
    test_padded_content_box_zero_jump_parity();
    test_scroll_cull_pinning_and_recycle();
    if (g_failures != 0) {
      std::fprintf(stderr, "macos_text_selection_test: FAILED (%d failure(s))\n", g_failures);
      return 1;
    }
    std::printf("macos_text_selection_test: ok\n");
    return 0;
  }
}

// Deep edge-case, cursor, keyboard, fuzzing, and 500x stress test suite for unified macOS
// `NvAppleStaticTextView` + lazy window-shared `NvMacSelectionEditor`.

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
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

@interface NvAppleComponentHost (TestPointerAccess)
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
@end

@interface NvRefusingResponder : NSView
@property (nonatomic, assign) BOOL refuseResign;
@end

@implementation NvRefusingResponder
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)resignFirstResponder { return !_refuseResign; }
@end

@interface NvCancelSpyContainer : NvAppleContainerView
@property (nonatomic, assign) NSInteger cancelCount;
@end

@implementation NvCancelSpyContainer
- (void)cancelOperation:(id)sender {
  (void)sender;
  _cancelCount += 1;
}
@end

namespace {

NSWindow *make_window(CGFloat w = 500.0, CGFloat h = 400.0) {
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, w, h)
                                              styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered defer:NO];
  win.releasedWhenClosed = NO;
  return win;
}
NSEvent *make_mouse_event(NSEventType type, NSWindow *win, NSPoint pt, NSInteger clicks = 1,
                          NSEventModifierFlags mods = 0) {
  return [NSEvent mouseEventWithType:type location:pt modifierFlags:mods timestamp:0
                        windowNumber:win.windowNumber context:nil eventNumber:clicks clickCount:clicks pressure:1.0];
}
bool has_unpaired_surrogate(NSString *s) {
  for (NSUInteger i = 0u, len = s.length; i < len; ++i) {
    const unichar c = [s characterAtIndex:i];
    if (c >= 0xD800u && c <= 0xDBFFu) {
      if (i + 1u >= len) return true;
      const unichar lo = [s characterAtIndex:++i];
      if (lo < 0xDC00u || lo > 0xDFFFu) return true;
    } else if (c >= 0xDC00u && c <= 0xDFFFu) return true;
  }
  return false;
}
struct InkBox { CGFloat left = INFINITY, right = -INFINITY, top = INFINITY, bottom = -INFINITY; };
std::vector<InkBox> render_ink_lines(NSView *view, CGSize box) {
  constexpr NSInteger kScale = 2;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
      initWithBitmapDataPlanes:nullptr pixelsWide:static_cast<NSInteger>(std::ceil(box.width)) * kScale
                    pixelsHigh:static_cast<NSInteger>(std::ceil(box.height)) * kScale bitsPerSample:8
               samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace
                   bytesPerRow:0 bitsPerPixel:0];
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
    } else { inLine = false; }
  }
  return lines;
}

// 1. pointer-events: none, visibility: hidden, and acceptsFirstMouse:
void test_pointer_events_visibility_and_first_mouse() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(20, 20, 200, 30)];
  v.nvSelectable = YES;
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Selectable text"];
  [root addSubview:v];

  CHECK([v acceptsFirstMouse:nil] == YES);
  CHECK([v hitTest:NSMakePoint(30, 30)] == v);
  NSTextView *ed = [v nvBeginTextSelection];
  CHECK(ed != nil);

  // Flipping pointer-events: none while selected detaches immediately and blocks hitTest/selection.
  v.nvPointerEventsNone = YES;
  CHECK(v.nvActiveSelectionEditor == nil);
  CHECK([v hitTest:NSMakePoint(30, 30)] == nil);
  CHECK([v acceptsFirstMouse:nil] == NO);
  CHECK([v nvBeginTextSelection] == nil);
  v.nvPointerEventsNone = NO;

  // Flipping visibility: hidden while selected detaches immediately and blocks hitTest/selection.
  CHECK([v nvBeginTextSelection] == ed);
  v.nvVisibilityHidden = YES;
  CHECK(v.nvActiveSelectionEditor == nil);
  CHECK([v hitTest:NSMakePoint(30, 30)] == nil);
  CHECK([v acceptsFirstMouse:nil] == NO);
  CHECK([v nvBeginTextSelection] == nil);
  v.nvVisibilityHidden = NO;
  CHECK([v nvBeginTextSelection] == ed);

  [win close];
}

// 2. user-select: all repeat click, menuForEvent:, and non-selectable menu isolation.
void test_select_all_repeat_click_and_context_menu() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *vAll = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 300, 40)];
  vAll.nvSelectable = YES;
  vAll.nvSelectAll = YES;
  vAll.attributedStringValue = [[NSAttributedString alloc] initWithString:@"tok_live_9876543210"];
  [root addSubview:vAll];

  // First click on idle host selects entire string.
  [vAll mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(40, 30), 1)];
  NSTextView *ed = vAll.nvActiveSelectionEditor;
  CHECK(ed != nil);
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vAll.stringValue.length)));

  // Second click AND double-click directly on the mounted editor STILL keep entire string selected.
  [ed mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(60, 30), 1)];
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vAll.stringValue.length)));
  [ed mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(60, 30), 2)];
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vAll.stringValue.length)));

  // Detach, then invoke menuForEvent: on idle view -> attaches, selects all, returns menu with Copy.
  [vAll nvEndTextSelection];
  CHECK(vAll.nvActiveSelectionEditor == nil);
  NSMenu *menu = [vAll menuForEvent:make_mouse_event(NSEventTypeRightMouseDown, win, NSMakePoint(40, 30), 1)];
  CHECK(menu != nil && menu.numberOfItems > 0);
  CHECK(vAll.nvActiveSelectionEditor == ed);
  CHECK(NSEqualRanges(ed.selectedRange, NSMakeRange(0, vAll.stringValue.length)));

  // Non-selectable text must NOT attach editor on menuForEvent:.
  NvAppleStaticTextView *vStatic = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 60, 200, 30)];
  vStatic.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Static label"];
  [root addSubview:vStatic];
  (void)[vStatic menuForEvent:make_mouse_event(NSEventTypeRightMouseDown, win, NSMakePoint(40, 75), 1)];
  CHECK(vStatic.nvActiveSelectionEditor == nil);

  [win close];
}

// 3. Tab / Shift+Tab focus traversal escape & non-editable mutation rejection.
void test_tab_focus_escape_and_readonly_guards() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *vText = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 250, 30)];
  vText.nvSelectable = YES;
  vText.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Read-only selectable"];

  NvAppleContainerView *btnNext = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 60, 100, 30)];
  btnNext.nvFocusable = YES;
  NvAppleContainerView *btnPrev = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 110, 100, 30)];
  btnPrev.nvFocusable = YES;

  [root addSubview:vText];
  [root addSubview:btnNext];
  [root addSubview:btnPrev];
  btnPrev.nextKeyView = btnNext;
  btnNext.nextKeyView = btnPrev;

  NSTextView *ed = [vText nvBeginTextSelection];
  CHECK(ed != nil && win.firstResponder == ed);
  ed.nextKeyView = btnNext;

  // Attempting to edit the non-editable selection editor must never mutate its text.
  [ed insertText:@"MUTATED" replacementRange:NSMakeRange(0, 0)];
  [ed deleteBackward:nil];
  [ed paste:nil];
  [ed cut:nil];
  CHECK([ed.string isEqualToString:@"Read-only selectable"]);

  // Pressing Tab moves focus to btnNext and detaches the selection editor.
  [ed insertTab:nil];
  CHECK(win.firstResponder == btnNext);
  CHECK(vText.nvActiveSelectionEditor == nil);

  // Re-select and press Shift+Tab -> moves focus to btnPrev and detaches.
  CHECK([vText nvBeginTextSelection] == ed);
  btnPrev.nextKeyView = ed;
  [ed insertBacktab:nil];
  CHECK(win.firstResponder == btnPrev);
  CHECK(vText.nvActiveSelectionEditor == nil);

  [win close];
}

// 4. keep_focus_on_press preservation & unrelated non-editable NSTextView isolation.
void test_keep_focus_on_press_and_plugin_isolation() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 250, 30)];
  v.nvSelectable = YES;
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Preserve me on toolbar click"];
  [root addSubview:v];

  NvAppleContainerView *toolbarBtn = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 60, 120, 30)];
  toolbarBtn.nvKeepFocusOnPress = YES;
  [root addSubview:toolbarBtn];

  NSTextView *ed = [v nvBeginTextSelection];
  ed.selectedRange = NSMakeRange(0, 8);
  CHECK(v.nvActiveSelectionEditor == ed);

  // Clicking a keep_focus_on_press container preserves selection.
  [toolbarBtn mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(40, 75))];
  CHECK(v.nvActiveSelectionEditor == ed && NSEqualRanges(ed.selectedRange, NSMakeRange(0, 8)));

  // Clicking a normal container dismisses selection.
  [root mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(400, 300))];
  CHECK(v.nvActiveSelectionEditor == nil);

  // An unrelated plugin's non-editable NSTextView is NOT dismissed by NvAppleContainerView.
  NSTextView *pluginText = [[NSTextView alloc] initWithFrame:NSMakeRect(10, 120, 200, 40)];
  pluginText.editable = NO;
  pluginText.selectable = YES;
  pluginText.string = @"Plugin view";
  [root addSubview:pluginText];
  CHECK([win makeFirstResponder:pluginText]);
  [root mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(400, 300))];
  CHECK(win.firstResponder == pluginText);

  [win close];
}

// 5. UTF-16 ZWJ emoji & surrogate-safe live mutation clamping + NaN/Inf box fuzzing.
void test_surrogate_safe_clamping_and_nan_fuzzing() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 300, 40)];
  v.nvSelectable = YES;
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"A👨‍👩‍👧‍👦B🌍C"];
  [root addSubview:v];

  // VoiceOver mid-surrogate range snaps to valid composed boundaries with zero unpaired surrogates.
  v.accessibilitySelectedTextRange = NSMakeRange(2, 3);
  NSTextView *ed = v.nvActiveSelectionEditor;
  CHECK(ed != nil);
  CHECK(!has_unpaired_surrogate([ed.string substringWithRange:ed.selectedRange]));

  // Live text shrink right through ZWJ emoji preserves valid UTF-16 range.
  v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"🌍"];
  CHECK(NSMaxRange(ed.selectedRange) <= v.stringValue.length);
  CHECK(!has_unpaired_surrogate([ed.string substringWithRange:ed.selectedRange]));

  // Fuzz invalid/degenerate content boxes while selected.
  const std::array<CGRect, 5> badBoxes = {
      CGRectMake(NAN, INFINITY, -50.0, -20.0), CGRectZero,
      CGRectMake(-10.0, -10.0, 0.01, 0.01), CGRectMake(5.0, 5.0, NAN, 20.0), CGRectMake(4.0, 4.0, 200.0, 30.0),
  };
  for (const CGRect &b : badBoxes) {
    [v setNvContentBox:b];
    CHECK(std::isfinite(ed.frame.origin.x) && std::isfinite(ed.frame.origin.y));
    CHECK(std::isfinite(ed.frame.size.width) && ed.frame.size.width >= 0.0);
    CHECK(std::isfinite(ed.frame.size.height) && ed.frame.size.height >= 0.0);
  }
  CHECK(NSEqualRects(ed.frame, NSMakeRect(4.0, 4.0, 200.0, 30.0)));

  [win close];
}

// 6. white-space: nowrap + text-align: center/right pixel-exact zero-jump parity.
void test_nowrap_centered_zero_jump_parity() {
  NSWindow *win = make_window(320, 120);
  NSView *content = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 320, 120)];
  win.contentView = content;

  for (NSTextAlignment align : {NSTextAlignmentCenter, NSTextAlignmentRight}) {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = align;
    ps.lineBreakMode = NSLineBreakByClipping;
    ps.minimumLineHeight = 24.0;
    ps.maximumLineHeight = 24.0;
    NSAttributedString *attr = [[NSAttributedString alloc] initWithString:@"Centered NoWrap"
                                                               attributes:@{
                                                                 NSFontAttributeName: [NSFont systemFontOfSize:14.0],
                                                                 NSForegroundColorAttributeName: NSColor.blackColor,
                                                                 NSParagraphStyleAttributeName: ps,
                                                               }];
    const CGSize box = NSMakeSize(260.0, 32.0);
    NvAppleStaticTextView *lbl = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, box.width, box.height)];
    lbl.nvSelectable = YES;
    lbl.nvNoWrap = YES;
    lbl.attributedStringValue = attr;
    [content addSubview:lbl];

    const std::vector<InkBox> idleLines = render_ink_lines(lbl, box);
    NSTextView *ed = [lbl nvBeginTextSelection];
    CHECK(ed != nil);
    CHECK(ed.textContainer.widthTracksTextView == YES);  // bounded so center/right never jumps offscreen
    ed.selectedRange = NSMakeRange(0, 0);
    const std::vector<InkBox> activeLines = render_ink_lines(lbl, box);
    CHECK(idleLines.size() == 1u && activeLines.size() == 1u);
    if (!idleLines.empty() && !activeLines.empty()) {
      CHECK(std::fabs(idleLines[0].left - activeLines[0].left) <= 0.5);
      CHECK(std::fabs(idleLines[0].right - activeLines[0].right) <= 0.5);
      CHECK(std::fabs(idleLines[0].top - activeLines[0].top) <= 0.5);
      CHECK(std::fabs(idleLines[0].bottom - activeLines[0].bottom) <= 0.5);
    }
    [lbl removeFromSuperview];
  }
  [win close];
}

// 7. Real mouseDown double-click word selection & triple-click line selection on idle views.
void test_double_and_triple_click_selection() {
  NSWindow *win = make_window(400, 200);
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 400, 200)];
  win.contentView = root;

  NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
  ps.minimumLineHeight = 20.0;
  ps.maximumLineHeight = 20.0;
  NSAttributedString *attr = [[NSAttributedString alloc]
      initWithString:@"alpha beta gamma\nsecond line here"
          attributes:@{
            NSFontAttributeName: [NSFont systemFontOfSize:14.0],
            NSParagraphStyleAttributeName: ps,
          }];

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 300, 60)];
  v.nvSelectable = YES;
  v.attributedStringValue = attr;
  [root addSubview:v];

  // Window coords are y-up; root is flipped (y-down).
  // NSTextView::mouseDown: runs a modal tracking loop until LeftMouseUp, so enqueue the matching
  // mouse-up (and mouse-dragged for drag-select) on NSApp before invoking mouseDown:.
  const NSPoint ptFirstWord = [v convertPoint:NSMakePoint(12.0, 10.0) toView:nil];
  [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptFirstWord, 2) atStart:NO];
  [v mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptFirstWord, 2)];
  NSTextView *ed = v.nvActiveSelectionEditor;
  CHECK(ed != nil && win.firstResponder == ed);
  CHECK(ed.selectedRange.length >= 5u);
  CHECK([[ed.string substringWithRange:ed.selectedRange] isEqualToString:@"alpha"]);

  // Detach and verify triple-click on idle view selects the entire first line.
  [v nvEndTextSelection];
  CHECK(v.nvActiveSelectionEditor == nil);
  [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptFirstWord, 3) atStart:NO];
  [v mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptFirstWord, 3)];
  CHECK(v.nvActiveSelectionEditor == ed);
  CHECK(ed.selectedRange.location == 0u && ed.selectedRange.length >= 16u);

  // Detach and verify real single-click drag selection from x=2 -> x=90 selects a substring.
  [v nvEndTextSelection];
  const NSPoint ptDragStart = [v convertPoint:NSMakePoint(2.0, 10.0) toView:nil];
  const NSPoint ptDragEnd = [v convertPoint:NSMakePoint(90.0, 10.0) toView:nil];
  [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseDragged, win, ptDragEnd, 1) atStart:NO];
  [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptDragEnd, 1) atStart:NO];
  [v mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptDragStart, 1)];
  CHECK(v.nvActiveSelectionEditor == ed);
  CHECK(ed.selectedRange.location == 0u && ed.selectedRange.length >= 8u);

  // Pressable + selectable view: single-click does not hijack press; double-click selects word.
  NvAppleStaticTextView *vLink = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 90, 300, 30)];
  vLink.nvSelectable = YES;
  vLink.attributedStringValue = attr;
  [vLink addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:vLink action:@selector(description)]];
  [root addSubview:vLink];
  const NSPoint ptLink = [vLink convertPoint:NSMakePoint(12.0, 10.0) toView:nil];
  [vLink mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptLink, 1)];
  CHECK(vLink.nvActiveSelectionEditor == nil);
  [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptLink, 2) atStart:NO];
  [vLink mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptLink, 2)];
  CHECK(vLink.nvActiveSelectionEditor == ed && [[ed.string substringWithRange:ed.selectedRange] isEqualToString:@"alpha"]);

  [win close];
}

// 8. Adversarial P0/P1 invariants: line-height: normal parity, RTL natural+noWrap, ancestor
// viewDidHide, makeFirstResponder refusal, empty-Esc passthrough, VoiceOver AXChildren, Shift+click
// idle anchor, window-close detach, native pointer ownership, and in-place user-select toggle.
void test_adversarial_p0_p1_invariants() {
  NSWindow *win = make_window(420, 320);
  NvCancelSpyContainer *root = [[NvCancelSpyContainer alloc] initWithFrame:NSMakeRect(0, 0, 420, 320)];
  win.contentView = root;

  // (a) line-height: normal (minimumLineHeight == maximumLineHeight == 0) multi-line zero-jump parity.
  {
    NSAttributedString *attr = [[NSAttributedString alloc]
        initWithString:@"Line one normal height\nLine two normal height\nLine three normal height"
            attributes:@{
              NSFontAttributeName: [NSFont systemFontOfSize:14.0],
              NSForegroundColorAttributeName: NSColor.blackColor,
            }];
    const CGSize box = NSMakeSize(260.0, 90.0);
    NvAppleStaticTextView *lbl = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, box.width, box.height)];
    lbl.nvSelectable = YES;
    lbl.attributedStringValue = attr;
    [root addSubview:lbl];
    const std::vector<InkBox> idleLines = render_ink_lines(lbl, box);
    NSTextView *ed = [lbl nvBeginTextSelection];
    CHECK(ed != nil);
    ed.selectedRange = NSMakeRange(0, 0);
    const std::vector<InkBox> activeLines = render_ink_lines(lbl, box);
    CHECK(idleLines.size() == 3u && activeLines.size() == 3u);
    for (size_t i = 0; i < std::min(idleLines.size(), activeLines.size()); ++i) {
      CHECK(std::fabs(idleLines[i].top - activeLines[i].top) <= 0.75);
      CHECK(std::fabs(idleLines[i].bottom - activeLines[i].bottom) <= 0.75);
    }
    // VoiceOver: AXChildren must be empty (no nested AXTextArea inside AXStaticText) and
    // setAccessibilitySelectedTextRange:{0,0} must detach cleanly.
    CHECK(lbl.accessibilityChildren.count == 0u);
    CHECK(!ed.accessibilityElement);
    CHECK([lbl isAccessibilitySelectorAllowed:@selector(setAccessibilitySelectedTextRange:)]);
    lbl.accessibilitySelectedTextRange = NSMakeRange(0, 0);
    CHECK(lbl.nvActiveSelectionEditor == nil);
    lbl.nvSelectable = NO;
    CHECK(![lbl isAccessibilitySelectorAllowed:@selector(setAccessibilitySelectedTextRange:)]);
    [lbl removeFromSuperview];
  }

  // (b) RTL NSTextAlignmentNatural + nvNoWrap stays bounded (never teleports to CGFLOAT_MAX).
  {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = NSTextAlignmentNatural;
    ps.baseWritingDirection = NSWritingDirectionNatural;
    ps.lineBreakMode = NSLineBreakByClipping;
    NvAppleStaticTextView *rtl = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 110, 260, 32)];
    rtl.nvSelectable = YES;
    rtl.nvNoWrap = YES;
    rtl.attributedStringValue = [[NSAttributedString alloc]
        initWithString:@"مرحبا بالعالم"
            attributes:@{NSFontAttributeName: [NSFont systemFontOfSize:14.0], NSParagraphStyleAttributeName: ps}];
    [root addSubview:rtl];
    NSTextView *ed = [rtl nvBeginTextSelection];
    CHECK(ed != nil && ed.textContainer.widthTracksTextView == YES);
    [rtl removeFromSuperview];
  }

  // (c) Ancestor hidden = YES triggers viewDidHide and detaches active selection editor.
  {
    NvAppleContainerView *panel = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 150, 260, 40)];
    NvAppleStaticTextView *child = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(0, 0, 240, 30)];
    child.nvSelectable = YES;
    child.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Inside collapsible panel"];
    [panel addSubview:child];
    [root addSubview:panel];
    CHECK([child nvBeginTextSelection] != nil);
    panel.hidden = YES;
    CHECK(child.nvActiveSelectionEditor == nil);
    [panel removeFromSuperview];
  }

  // (d) makeFirstResponder: refusal must NOT orphan editor on host.
  {
    NvRefusingResponder *stubborn = [[NvRefusingResponder alloc] initWithFrame:NSMakeRect(10, 200, 50, 20)];
    stubborn.refuseResign = YES;
    NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(70, 200, 200, 30)];
    v.nvSelectable = YES;
    v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Refusal test"];
    [root addSubview:stubborn];
    [root addSubview:v];
    CHECK([win makeFirstResponder:stubborn]);
    CHECK([v nvBeginTextSelection] == nil);
    CHECK(v.nvActiveSelectionEditor == nil && win.firstResponder == stubborn);
    stubborn.refuseResign = NO;
    [stubborn removeFromSuperview];
    [v removeFromSuperview];
  }

  // (e) Empty-selection Esc detaches AND forwards cancelOperation: to nextResponder; non-empty
  // selection Esc only clears selection without bubbling.
  {
    NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 240, 200, 30)];
    v.nvSelectable = YES;
    v.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Esc passthrough"];
    [root addSubview:v];
    root.cancelCount = 0;
    NSTextView *ed = [v nvBeginTextSelection];
    ed.selectedRange = NSMakeRange(0, 3);
    [ed cancelOperation:nil];
    CHECK(v.nvActiveSelectionEditor == nil && root.cancelCount == 0);
    ed = [v nvBeginTextSelection];
    ed.selectedRange = NSMakeRange(0, 0);
    [ed cancelOperation:nil];
    CHECK(v.nvActiveSelectionEditor == nil && root.cancelCount == 1);

    // (f) Shift+click on idle view does NOT select [0..clickIdx].
    const NSPoint ptMid = [v convertPoint:NSMakePoint(60.0, 12.0) toView:nil];
    [NSApp postEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptMid, 1, NSEventModifierFlagShift) atStart:NO];
    [v mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, ptMid, 1, NSEventModifierFlagShift)];
    CHECK(v.nvActiveSelectionEditor == ed && ed.selectedRange.length == 0u);

    // (g) Native pointer ownership & window-close cleanup.
    CHECK(nv::apple::owns_native_pointer(v));
    CHECK(nv::apple::owns_native_pointer(ed));
    [win close];
    CHECK(v.nvActiveSelectionEditor == nil && ed.textStorage.length == 0u);
  }

  // (h) Live user-select toggle via Nv02Writer updates NvAppleStaticTextView in-place (no remount).
  {
    NSWindow *w2 = make_window(300, 200);
    RCTNvMacComponentView *rv = macos_test::make_view();
    w2.contentView = rv;
    [rv.nvHost updateSurfaceWidth:300.0f height:200.0f scaleFactor:1.0f];
    auto submit = [&](uint8_t us) {
      nv::host::Nv02Writer wr;
      wr.create(1u);
      wr.create(2u);
      CHECK(wr.set_str(2u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Toggleable"));
      CHECK(wr.set(2u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_USER_SELECT, us));
      wr.set_children(1u, std::array{2u});
      const auto f = wr.finish(1u);
      CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:f.data() length:f.size()]]);
    };
    submit(NV_USER_SELECT_NONE);
    NSView *before = [rv nativeViewForNodeId:2u];
    CHECK([before isKindOfClass:[NvAppleStaticTextView class]] && !((NvAppleStaticTextView *)before).nvSelectable);
    submit(NV_USER_SELECT_TEXT);
    NSView *after = [rv nativeViewForNodeId:2u];
    CHECK(after == before && ((NvAppleStaticTextView *)after).nvSelectable);
    [rv.nvHost teardownSession];
    [w2 close];
  }
}

// 9. 500x rapid mount / select / live-mutate / transfer / recycle / dealloc stress loop.
void test_500x_stress_loop() {
  NSWindow *win = make_window(500, 400);
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 500, 400)];
  win.contentView = root;

  NSMutableString *longText = [NSMutableString stringWithCapacity:4096];
  for (int i = 0; i < 64; ++i) [longText appendString:@"Stress line 🌍 مرحبا שלום 0123456789\n"];
  NSArray<NSString *> *samples = @[ @"Short", @"A👨‍👩‍👧‍👦B🌍C", @"مرحبا بالعالم שלום עולם", longText, @"" ];

  NSTextView *sharedEd = nil;
  for (int iter = 0; iter < 500; ++iter) {
    @autoreleasepool {
      NvAppleStaticTextView *v1 = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 220, 40)];
      NvAppleStaticTextView *v2 = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 60, 220, 40)];
      v1.nvSelectable = YES;
      v2.nvSelectable = YES;
      v1.nvSelectAll = (iter % 5 == 0);
      v1.nvNoWrap = (iter % 3 == 0);
      v1.nvMaxLines = static_cast<uint32_t>(iter % 4);
      v1.attributedStringValue = [[NSAttributedString alloc] initWithString:samples[static_cast<NSUInteger>(iter % 4)]];
      v2.attributedStringValue = [[NSAttributedString alloc] initWithString:samples[static_cast<NSUInteger>((iter + 1) % 4)]];
      [root addSubview:v1];
      [root addSubview:v2];

      NSTextView *ed1 = [v1 nvBeginTextSelection];
      CHECK(ed1 != nil);
      if (sharedEd == nil) sharedEd = ed1;
      CHECK(ed1 == sharedEd);
      ed1.selectedRange = NSMakeRange(0, std::min<NSUInteger>(5u, v1.stringValue.length));

      // Live mutate & toggle flags while selected.
      v1.attributedStringValue = [[NSAttributedString alloc] initWithString:samples[static_cast<NSUInteger>((iter + 2) % 5)]];
      if (v1.stringValue.length == 0u) {
        CHECK(v1.nvActiveSelectionEditor == nil);
      } else {
        CHECK(v1.nvActiveSelectionEditor == sharedEd);
      }

      // Transfer to v2, then tear down via varied paths.
      NSTextView *ed2 = [v2 nvBeginTextSelection];
      CHECK(ed2 == sharedEd && v1.nvActiveSelectionEditor == nil);
      switch (iter % 5) {
        case 0: [v2 nvResetForRecycle]; break;
        case 1: v2.hidden = YES; break;
        case 2: v2.nvPointerEventsNone = YES; break;
        case 3: [ed2 cancelOperation:nil]; break;
        case 4: [v2 removeFromSuperview]; break;
      }
      CHECK(v2.nvActiveSelectionEditor == nil);
      [v1 removeFromSuperview];
      [v2 removeFromSuperview];
    }
  }
  CHECK(sharedEd != nil && sharedEd.superview == nil && sharedEd.textStorage.length == 0u);
  [win close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_pointer_events_visibility_and_first_mouse();
    test_select_all_repeat_click_and_context_menu();
    test_tab_focus_escape_and_readonly_guards();
    test_keep_focus_on_press_and_plugin_isolation();
    test_surrogate_safe_clamping_and_nan_fuzzing();
    test_nowrap_centered_zero_jump_parity();
    test_double_and_triple_click_selection();
    test_adversarial_p0_p1_invariants();
    test_500x_stress_loop();
    if (g_failures != 0) {
      std::fprintf(stderr, "macos_text_selection_edge_test: FAILED (%d failure(s))\n", g_failures);
      return 1;
    }
    std::printf("macos_text_selection_edge_test: ok\n");
    return 0;
  }
}

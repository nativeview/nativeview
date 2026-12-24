// Moonshot matrix & deep-invariant test suite for unified macOS `NvAppleStaticTextView` +
// `NvMacSelectionEditor`: detached VoiceOver line/range/frame accuracy, wavy-underline/overline
// parity via `NvMacSelectionLayoutManager`, `overflow: visible` unwrapped expansion, full
// typography pixel-parity matrix, `ViewBase+Keyboard` shortcut routing, macOS Services pasteboard,
// `dealloc`-while-selected + `__weak` zero-retain-cycle proof, and native drag-owner latching.

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/text_layout.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/generated/nv_tables.generated.h>

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdio>
#include <vector>

@interface NvAppleComponentHost (TestMatrixAccess)
- (BOOL)_forwardMouseEvent:(NSEvent *)event;
@end

@interface NvKeySpyContainer : NvAppleContainerView
@property (nonatomic, assign) NSInteger forwardedKeys;
@end

@implementation NvKeySpyContainer
- (void)keyDown:(NSEvent *)event {
  (void)event;
  _forwardedKeys += 1;
}
@end

@interface NvBlurDetachResponder : NSView
@property (nonatomic, weak) NvAppleStaticTextView *targetToHide;
@end

@implementation NvBlurDetachResponder
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)resignFirstResponder {
  if (_targetToHide != nil) _targetToHide.hidden = YES;
  return YES;
}
@end

namespace {

NSWindow *make_window(CGFloat w = 480.0, CGFloat h = 360.0) {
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

struct InkBox { CGFloat left = INFINITY, right = -INFINITY, top = INFINITY, bottom = -INFINITY; };

std::vector<InkBox> render_ink_lines(NSView *view, CGSize box, size_t *outInkPixels = nullptr) {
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
  size_t totalInk = 0u;
  bool inLine = false;
  for (NSInteger y = 0; y <= h; ++y) {
    NSInteger left = -1, right = -1;
    for (NSInteger x = 0; y < h && x < w; ++x) {
      if (px[y * stride + x * 4 + 3] <= 64u) continue;
      ++totalInk;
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
  if (outInkPixels != nullptr) *outInkPixels = totalInk;
  return lines;
}

// 1. Detached VoiceOver multi-line & per-range frame accuracy + recycled AXStaticText role.
void test_detached_voiceover_and_recycled_role() {
  NSWindow *win = make_window();
  NvAppleContainerView *root = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(0, 0, 480, 360)];
  win.contentView = root;

  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(20, 20, 260, 90)];
  v.nvSelectable = YES;
  v.attributedStringValue = [[NSAttributedString alloc]
      initWithString:@"Alpha beta\nGamma delta\nEpsilon zeta"
          attributes:@{NSFontAttributeName: [NSFont systemFontOfSize:14.0]}];
  [root addSubview:v];

  // Idle (no editor mounted!): line indices & ranges MUST be accurate per line.
  CHECK(v.nvActiveSelectionEditor == nil);
  CHECK([v accessibilityLineForIndex:0] == 0);
  CHECK([v accessibilityLineForIndex:12] == 1);
  CHECK([v accessibilityLineForIndex:25] == 2);
  const NSRange r0 = [v accessibilityRangeForLine:0];
  const NSRange r1 = [v accessibilityRangeForLine:1];
  const NSRange r2 = [v accessibilityRangeForLine:2];
  CHECK(r0.location == 0u && r0.length == 11u);
  CHECK(r1.location == 11u && r1.length == 12u);
  CHECK(r2.location == 23u && r2.length == 12u);
  CHECK([v accessibilityRangeForLine:3].location == NSNotFound);

  // Per-word screen rects while idle MUST distinguish words horizontally and lines vertically.
  const NSRect wAlpha = [v accessibilityFrameForRange:NSMakeRange(0, 5)];
  const NSRect wBeta = [v accessibilityFrameForRange:NSMakeRange(6, 4)];
  const NSRect wEps = [v accessibilityFrameForRange:NSMakeRange(23, 7)];
  CHECK(!NSIsEmptyRect(wAlpha) && !NSIsEmptyRect(wBeta) && !NSIsEmptyRect(wEps));
  CHECK(wBeta.origin.x > wAlpha.origin.x + 15.0);
  CHECK(wEps.origin.y < wAlpha.origin.y - 20.0);  // AppKit screen coords are y-up

  // Recycled AXGroup role reset MUST yield AXStaticText.
  v.accessibilityRole = NSAccessibilityGroupRole;
  CHECK([v.accessibilityRole isEqualToString:NSAccessibilityStaticTextRole]);
  [v nvResetForRecycle];
  CHECK([v.accessibilityRole isEqualToString:NSAccessibilityStaticTextRole]);

  [win close];
}

// 2. Wavy underline & inline overline ("nv.text.deco") stay rendered when selected, plus
// overflow: visible unwrapped editor frame expansion.
void test_custom_deco_and_overflow_visible_expansion() {
  NSWindow *win = make_window();
  NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 480, 360)];
  win.contentView = root;

  const uint32_t wavyPacked = (static_cast<uint32_t>(NV_TEXT_DECORATION_UNDERLINE) << 8u) |
                              static_cast<uint32_t>(NV_TEXT_DECORATION_STYLE_WAVY);
  const uint32_t overPacked = (static_cast<uint32_t>(NV_TEXT_DECORATION_OVERLINE) << 8u) |
                              static_cast<uint32_t>(NV_TEXT_DECORATION_STYLE_SOLID);
  NSMutableAttributedString *plain = [[NSMutableAttributedString alloc]
      initWithString:@"Decorated text"
          attributes:@{
            NSFontAttributeName: [NSFont systemFontOfSize:14.0],
            NSForegroundColorAttributeName: NSColor.blackColor,
          }];
  NSMutableAttributedString *decorated = [plain mutableCopy];
  [decorated addAttribute:@"nv.text.deco" value:@(wavyPacked | overPacked) range:NSMakeRange(0, decorated.length)];

  const CGSize box = NSMakeSize(200.0, 40.0);
  NvAppleStaticTextView *vPlain = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, box.width, box.height)];
  vPlain.nvSelectable = YES;
  vPlain.attributedStringValue = plain;
  [root addSubview:vPlain];
  NSTextView *edPlain = [vPlain nvBeginTextSelection];
  edPlain.selectedRange = NSMakeRange(0, 0);
  size_t plainInk = 0u;
  (void)render_ink_lines(vPlain, box, &plainInk);
  [vPlain nvEndTextSelection];

  NvAppleStaticTextView *vDeco = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 60, box.width, box.height)];
  vDeco.nvSelectable = YES;
  vDeco.attributedStringValue = decorated;
  [root addSubview:vDeco];
  const std::vector<InkBox> idleDeco = render_ink_lines(vDeco, box);
  NSTextView *edDeco = [vDeco nvBeginTextSelection];
  edDeco.selectedRange = NSMakeRange(0, 0);
  size_t decoInk = 0u;
  const std::vector<InkBox> activeDeco = render_ink_lines(vDeco, box, &decoInk);
  // Active NvMacSelectionLayoutManager MUST match idle wavy-underline + overline vertical bounds (no inverted baseline / double overline!).
  CHECK(decoInk > plainInk + 100u);
  CHECK(idleDeco.size() == activeDeco.size() && !idleDeco.empty());
  if (!idleDeco.empty() && idleDeco.size() == activeDeco.size()) {
    CHECK(std::fabs(idleDeco[0].top - activeDeco[0].top) <= 1.5);
    CHECK(std::fabs(idleDeco[0].bottom - activeDeco[0].bottom) <= 1.5);
  }
  [vDeco nvEndTextSelection];

  // overflow: visible + nvNoWrap expands editor.frame width AND hitTest: succeeds outside self.bounds!
  NvAppleStaticTextView *vOverflow = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 120, 60, 28)];
  vOverflow.nvSelectable = YES;
  vOverflow.nvNoWrap = YES;
  vOverflow.layer.masksToBounds = NO;
  vOverflow.attributedStringValue = [[NSAttributedString alloc]
      initWithString:@"This unwrapped text overflows a 60pt box cleanly"
          attributes:@{NSFontAttributeName: [NSFont systemFontOfSize:14.0]}];
  [root addSubview:vOverflow];
  NSTextView *edOv = [vOverflow nvBeginTextSelection];
  CHECK(edOv != nil && edOv.frame.size.width > 150.0);
  CHECK([vOverflow hitTest:NSMakePoint(110.0, 134.0)] == edOv);

  // Nested child container inside keep_focus_on_press button preserves selection on click.
  NvAppleContainerView *toolbarBtn = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(10, 160, 120, 30)];
  toolbarBtn.nvKeepFocusOnPress = YES;
  NvAppleContainerView *innerRow = [[NvAppleContainerView alloc] initWithFrame:NSMakeRect(4, 4, 112, 22)];
  [toolbarBtn addSubview:innerRow];
  [root addSubview:toolbarBtn];
  edOv.selectedRange = NSMakeRange(0, 4);
  [innerRow mouseDown:make_mouse_event(NSEventTypeLeftMouseDown, win, NSMakePoint(30, 175), 1)];
  CHECK(vOverflow.nvActiveSelectionEditor == edOv && NSEqualRanges(edOv.selectedRange, NSMakeRange(0, 4)));

  // Synchronous blur re-entrancy hiding self during makeFirstResponder: returns nil cleanly.
  NvBlurDetachResponder *blurTrap = [[NvBlurDetachResponder alloc] initWithFrame:NSMakeRect(10, 200, 40, 20)];
  NvAppleStaticTextView *vReent = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(60, 200, 180, 28)];
  vReent.nvSelectable = YES;
  vReent.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Reentrancy check"];
  blurTrap.targetToHide = vReent;
  [root addSubview:blurTrap];
  [root addSubview:vReent];
  CHECK([win makeFirstResponder:blurTrap]);
  CHECK([vReent nvBeginTextSelection] == nil);
  CHECK(vReent.nvActiveSelectionEditor == nil);

  // ForwardDelete (117), F4 (118), F2 (120), F1 (122) forward to nextResponder (not swallowed).
  NvKeySpyContainer *keySpy = [[NvKeySpyContainer alloc] initWithFrame:NSMakeRect(10, 240, 220, 30)];
  NvAppleStaticTextView *vKey = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(0, 0, 200, 28)];
  vKey.nvSelectable = YES;
  vKey.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Key forward test"];
  [keySpy addSubview:vKey];
  [root addSubview:keySpy];
  NSTextView *edKey = [vKey nvBeginTextSelection];
  CHECK(edKey != nil);
  const std::array<std::pair<unsigned short, unichar>, 4> nonNavKeys = {{
      {117u, NSDeleteFunctionKey}, {118u, NSF4FunctionKey}, {120u, NSF2FunctionKey}, {122u, NSF1FunctionKey},
  }};
  for (const auto &[kc, ch] : nonNavKeys) {
    NSString *s = [NSString stringWithCharacters:&ch length:1u];
    NSEvent *ke = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:0
                                  timestamp:1.0 windowNumber:win.windowNumber context:nil
                                 characters:s charactersIgnoringModifiers:s isARepeat:NO keyCode:kc];
    [edKey keyDown:ke];
  }
  CHECK(keySpy.forwardedKeys == 4);

  // VoiceOver caret {5, 0} stays attached at {5, 0}, while {0, 0} detaches cleanly.
  vKey.accessibilitySelectedTextRange = NSMakeRange(5, 0);
  CHECK(vKey.nvActiveSelectionEditor == edKey && NSEqualRanges(edKey.selectedRange, NSMakeRange(5, 0)));
  vKey.accessibilitySelectedTextRange = NSMakeRange(0, 0);
  CHECK(vKey.nvActiveSelectionEditor == nil);

  // Truncated line-2 accessibilityFrameForRange: with huge length does not overflow.
  vKey.nvMaxLines = 2u;
  vKey.frame = NSMakeRect(0, 0, 80, 48);
  vKey.attributedStringValue = [[NSAttributedString alloc]
      initWithString:@"First line wraps here\nSecond line is very long and truncates with ellipsis"
          attributes:@{NSFontAttributeName: [NSFont systemFontOfSize:14.0]}];
  CHECK(!NSIsEmptyRect([vKey accessibilityFrameForRange:NSMakeRange(22, NSUIntegerMax)]));

  [win close];
}

// 3. Full typography pixel-parity matrix (idle CoreText vs active NvMacSelectionEditor).
void test_typography_pixel_parity_matrix() {
  NSWindow *win = make_window(420, 320);
  NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 420, 320)];
  win.contentView = root;

  struct Case {
    const char *name;
    NSAttributedString *attr;
    CGSize box;
    uint32_t maxLines;
    BOOL noWrap;
  };

  auto makeAttr = [](NSString *str, CGFloat fontSize, CGFloat fixedLH, NSTextAlignment align,
                     NSLineBreakMode lb, CGFloat kern) -> NSAttributedString * {
    NSMutableParagraphStyle *ps = [[NSMutableParagraphStyle alloc] init];
    ps.alignment = align;
    ps.lineBreakMode = lb;
    if (fixedLH > 0.0) { ps.minimumLineHeight = fixedLH; ps.maximumLineHeight = fixedLH; }
    NSMutableDictionary *d = [@{
      NSFontAttributeName: [NSFont systemFontOfSize:fontSize],
      NSForegroundColorAttributeName: NSColor.blackColor,
      NSParagraphStyleAttributeName: ps,
    } mutableCopy];
    if (kern != 0.0) d[NSKernAttributeName] = @(kern);
    return [[NSAttributedString alloc] initWithString:str attributes:d];
  };

  // Mixed font sizes on same line.
  NSMutableAttributedString *mixed = [[NSMutableAttributedString alloc]
      initWithString:@"Small text and BIGGER text together"
          attributes:@{NSFontAttributeName: [NSFont systemFontOfSize:11.0], NSForegroundColorAttributeName: NSColor.blackColor}];
  [mixed addAttribute:NSFontAttributeName value:[NSFont systemFontOfSize:20.0] range:NSMakeRange(15, 6)];

  std::vector<Case> cases = {
      {"normal-12pt", makeAttr(@"Normal 12pt line one\nNormal 12pt line two", 12.0, 0.0, NSTextAlignmentLeft, NSLineBreakByWordWrapping, 0.0), NSMakeSize(240, 60), 0u, NO},
      {"normal-20pt", makeAttr(@"Normal 20pt heading\nSecond line", 20.0, 0.0, NSTextAlignmentLeft, NSLineBreakByWordWrapping, 0.0), NSMakeSize(260, 80), 0u, NO},
      {"fixed-32pt-center", makeAttr(@"Centered line one\nCentered line two", 14.0, 32.0, NSTextAlignmentCenter, NSLineBreakByWordWrapping, 0.0), NSMakeSize(240, 80), 0u, NO},
      {"fixed-24pt-right", makeAttr(@"Right aligned text", 14.0, 24.0, NSTextAlignmentRight, NSLineBreakByWordWrapping, 0.0), NSMakeSize(240, 40), 0u, NO},
      {"kern-2pt", makeAttr(@"Letter spaced words here", 14.0, 22.0, NSTextAlignmentLeft, NSLineBreakByWordWrapping, 2.0), NSMakeSize(260, 40), 0u, NO},
      {"char-wrap", makeAttr(@"Supercalifragilisticexpialidocious", 14.0, 22.0, NSTextAlignmentLeft, NSLineBreakByCharWrapping, 0.0), NSMakeSize(120, 80), 0u, NO},
      {"max-lines-1", makeAttr(@"Truncated single line that overflows the narrow box width", 14.0, 22.0, NSTextAlignmentLeft, NSLineBreakByWordWrapping, 0.0), NSMakeSize(150, 30), 1u, NO},
      {"mixed-font-sizes", mixed, NSMakeSize(300, 40), 0u, NO},
      {"bidi-cjk-emoji", makeAttr(@"Hello مرحبا 日本語 🌍", 14.0, 24.0, NSTextAlignmentLeft, NSLineBreakByWordWrapping, 0.0), NSMakeSize(260, 40), 0u, NO},
  };

  for (const Case &c : cases) {
    NvAppleStaticTextView *lbl = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, c.box.width, c.box.height)];
    lbl.nvSelectable = YES;
    lbl.nvMaxLines = c.maxLines;
    lbl.nvNoWrap = c.noWrap;
    lbl.attributedStringValue = c.attr;
    [root addSubview:lbl];
    const std::vector<InkBox> idle = render_ink_lines(lbl, c.box);
    NSTextView *ed = [lbl nvBeginTextSelection];
    CHECK(ed != nil);
    ed.selectedRange = NSMakeRange(0, 0);
    const std::vector<InkBox> active = render_ink_lines(lbl, c.box);
    if (idle.empty() || idle.size() != active.size()) {
      std::fprintf(stderr, "matrix case '%s': line count mismatch idle=%zu active=%zu\n", c.name, idle.size(), active.size());
      ++g_failures;
    } else {
      for (size_t i = 0; i < idle.size(); ++i) {
        if (std::fabs(idle[i].top - active[i].top) > 1.0 || std::fabs(idle[i].bottom - active[i].bottom) > 1.0) {
          std::fprintf(stderr, "matrix case '%s' line %zu: top %.2f vs %.2f, bottom %.2f vs %.2f\n",
                       c.name, i, idle[i].top, active[i].top, idle[i].bottom, active[i].bottom);
          ++g_failures;
        }
      }
    }
    [lbl removeFromSuperview];
  }
  [win close];
}

// 4. macOS Services pasteboard, dealloc-while-selected + __weak zero-retain-cycle, and
// Host+Pointer native drag-owner latch.
void test_services_dealloc_leaks_and_drag_latch() {
  NSWindow *win = make_window(400, 300);
  RCTNvMacComponentView *rv = macos_test::make_view();
  win.contentView = rv;
  [rv.nvHost updateSurfaceWidth:400.0f height:300.0f scaleFactor:1.0f];

  nv::host::Nv02Writer w;
  w.create(1u);
  w.create(2u);
  CHECK(w.set_str(2u, NV_TABLE_TEXT_DESC, NV_TABLE_TEXT_TEXT, "Services and drag test"));
  CHECK(w.set(2u, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(40)));
  CHECK(w.set(2u, NV_TABLE_TYPOGRAPHY_DESC, NV_TABLE_TYPOGRAPHY_USER_SELECT, NV_USER_SELECT_TEXT));
  w.set_children(1u, std::array{2u});
  const auto frame = w.finish(1u);
  CHECK([rv.nvHost submitNv02Frame:[NSData dataWithBytes:frame.data() length:frame.size()]]);

  NSView *tv = [rv nativeViewForNodeId:2u];
  CHECK([tv isKindOfClass:[NvAppleStaticTextView class]]);
  NvAppleStaticTextView *sel = (NvAppleStaticTextView *)tv;
  NSTextView *ed = [sel nvBeginTextSelection];
  CHECK(ed != nil);
  ed.selectedRange = NSMakeRange(0, 8);

  // macOS Services: verify writablePasteboardTypes & writeSelectionToPasteboard: with a supported type.
  NSArray<NSPasteboardType> *writable = [ed writablePasteboardTypes];
  CHECK(writable.count > 0u);
  NSPasteboardType sendType = [writable containsObject:NSPasteboardTypeString] ? NSPasteboardTypeString : writable[0];
  CHECK([ed validRequestorForSendType:sendType returnType:nil] == ed);
  NSPasteboard *testPb = [NSPasteboard pasteboardWithUniqueName];
  CHECK([ed writeSelectionToPasteboard:testPb types:@[sendType]]);
  CHECK([[testPb stringForType:NSPasteboardTypeString] isEqualToString:@"Services"]);
  [testPb releaseGlobally];

  // ViewBase+Keyboard.mm performKeyEquivalent:: read-only NvMacSelectionEditor keeps Cmd+C/Cmd+A
  // while app-level Cmd+Z / Cmd+V / Cmd+X / Ctrl+K are NOT hijacked as editor editing chords.
  {
    auto makeKey = [&](NSString *chars, unsigned short kc, NSEventModifierFlags mods) {
      return [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:mods
                             timestamp:1.0 windowNumber:win.windowNumber context:nil
                            characters:chars charactersIgnoringModifiers:chars isARepeat:NO keyCode:kc];
    };
    ed.selectedRange = NSMakeRange(0, 8);
    NSPasteboard *gp = [NSPasteboard generalPasteboard];
    const NSInteger beforeCopy = gp.changeCount;
    // Cmd+C routes through AppKit to NvMacSelectionEditor (populates pasteboard).
    [ed copy:nil];
    CHECK(gp.changeCount != beforeCopy && [[gp stringForType:NSPasteboardTypeString] isEqualToString:@"Services"]);
    // Cmd+Z / Cmd+V / Cmd+X / Ctrl+K must not mutate ed.string or throw.
    (void)[rv performKeyEquivalent:makeKey(@"z", 6u, NSEventModifierFlagCommand)];
    (void)[rv performKeyEquivalent:makeKey(@"v", 9u, NSEventModifierFlagCommand)];
    (void)[rv performKeyEquivalent:makeKey(@"x", 7u, NSEventModifierFlagCommand)];
    (void)[rv performKeyEquivalent:makeKey(@"k", 40u, NSEventModifierFlagControl)];
    CHECK([ed.string isEqualToString:@"Services and drag test"]);
  }

  // Host+Pointer native drag-owner latch: down on selectable text -> drag/up outside returns NO.
  const NSPoint ptIn = [sel convertPoint:NSMakePoint(10.0, 15.0) toView:nil];
  const NSPoint ptOut = NSMakePoint(350.0, 20.0);
  CHECK(![rv.nvHost _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseDown, win, ptIn, 1)]);
  CHECK(![rv.nvHost _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseDragged, win, ptOut, 1)]);
  CHECK(![rv.nvHost _forwardMouseEvent:make_mouse_event(NSEventTypeLeftMouseUp, win, ptOut, 1)]);

  [rv.nvHost teardownSession];

  // dealloc-while-selected + __weak zero-retain-cycle proof.
  __weak NvAppleStaticTextView *weakHost = nil;
  NSTextView *sharedEd = nil;
  @autoreleasepool {
    NSView *holder = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 300, 100)];
    win.contentView = holder;
    NvAppleStaticTextView *ephemeral = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, 200, 30)];
    ephemeral.nvSelectable = YES;
    ephemeral.attributedStringValue = [[NSAttributedString alloc] initWithString:@"Ephemeral dealloc"];
    [holder addSubview:ephemeral];
    sharedEd = [ephemeral nvBeginTextSelection];
    CHECK(sharedEd != nil && win.firstResponder == sharedEd);
    sharedEd.selectedRange = NSMakeRange(0, 9);
    weakHost = ephemeral;
    [ephemeral removeFromSuperview];
  }
  CHECK(weakHost == nil);  // zero retain cycle!
  CHECK(win.firstResponder != sharedEd);
  CHECK(sharedEd.superview == nil && sharedEd.textStorage.length == 0u);

  [win close];
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_detached_voiceover_and_recycled_role();
    test_custom_deco_and_overflow_visible_expansion();
    test_typography_pixel_parity_matrix();
    test_services_dealloc_leaks_and_drag_latch();
    if (g_failures != 0) {
      std::fprintf(stderr, "macos_text_selection_matrix_test: FAILED (%d failure(s))\n", g_failures);
      return 1;
    }
    std::printf("macos_text_selection_matrix_test: ok\n");
    return 0;
  }
}

// Headless macOS `NSPopover` portal unit test (zero GUI windows opened on screen):
// verifies flipped/unflipped `NSRectEdge` mapping for all 12 `OverlayPlacement` values,
// `TopLayerHost` exclusion of `NV_OVERLAY_FLAG_NATIVE` popovers from `NvAppleOverlayContainerView`,
// flipped `NvApplePopoverContentView` mounting at `(0, 0, w, h)`, inline fallback without
// `NV_OVERLAY_FLAG_NATIVE`, Rust-side close suppression (`closingFromRust`), and OS-dismiss
// callback + `< 150ms` anchor trigger-click bounce suppression, and a popover open before its root
// has a window presenting once the root joins one (but not again after the OS dismissed it).

#import <nv/apple/top_layer.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <nv/host/clock.hpp>
#include <nv/host/owned_events.hpp>

#include <cstdio>
#include <cstdlib>
#include <vector>

namespace {

using macos_test::run_loop_until;

void test_placement_edges() {
  // Flipped anchor (standard NV AppKit content views): Top* -> MinY, Bottom* -> MaxY.
  for (uint8_t p = 0u; p <= 2u; ++p) {
    CHECK(nv::apple::popover_edge_for_placement(p, YES) == NSRectEdgeMinY);
    CHECK(nv::apple::popover_edge_for_placement(p, NO) == NSRectEdgeMaxY);
  }
  for (uint8_t p = 3u; p <= 5u; ++p) {
    CHECK(nv::apple::popover_edge_for_placement(p, YES) == NSRectEdgeMaxY);
    CHECK(nv::apple::popover_edge_for_placement(p, NO) == NSRectEdgeMinY);
  }
  for (uint8_t p = 6u; p <= 8u; ++p) {
    CHECK(nv::apple::popover_edge_for_placement(p, YES) == NSRectEdgeMinX);
    CHECK(nv::apple::popover_edge_for_placement(p, NO) == NSRectEdgeMinX);
  }
  for (uint8_t p = 9u; p <= 11u; ++p) {
    CHECK(nv::apple::popover_edge_for_placement(p, YES) == NSRectEdgeMaxX);
    CHECK(nv::apple::popover_edge_for_placement(p, NO) == NSRectEdgeMaxX);
  }
}

void test_top_layer_native_popover_portal() {
  @autoreleasepool {
    // Headless root view (no NSWindow attached -> zero GUI windows opened on screen).
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 800.0, 600.0)];
    root.wantsLayer = YES;
    NSView *anchorView = [[NSView alloc] initWithFrame:NSMakeRect(100.0, 40.0, 80.0, 32.0)];
    anchorView.wantsLayer = YES;
    NSView *popoverView = [[NSView alloc] initWithFrame:CGRectZero];
    popoverView.wantsLayer = YES;
    NSView *inlineView = [[NSView alloc] initWithFrame:CGRectZero];
    inlineView.wantsLayer = YES;

    nv::apple::TopLayerHost host;
    host.ensure(root);
    CHECK(host.content != nil && host.overlay != nil);
    [host.content addSubview:anchorView];

    std::vector<std::pair<uint32_t, uint32_t>> osDismisses;
    nv::apple::NativePopoverCallbacks cb;
    cb.resolve_anchor = [anchorView](uint32_t anchorId) -> NSView * {
      return anchorId == 2u ? anchorView : nil;
    };
    cb.on_os_light_dismiss = [&osDismisses](uint32_t ovId, uint32_t anchorId) {
      osDismisses.emplace_back(ovId, anchorId);
    };
    host.set_native_popover_callbacks(std::move(cb));

    // 1. Native popover: excluded from NvAppleOverlayContainerView, mounted in flipped contentView at (0,0,w,h).
    const NvOverlayItem nativeItem{
        10u, 120.0f, 80.0f, 240.0f, 160.0f,
        static_cast<uint16_t>(NV_OVERLAY_FLAG_NATIVE | NV_OVERLAY_FLAG_LIGHT_DISMISS),
        NV_OVERLAY_LAYER_POPOVER, 4u /* BottomStart */, 0u, 2u};
    const NvOverlayItem inlineItem{
        11u, 30.0f, 50.0f, 120.0f, 90.0f,
        static_cast<uint16_t>(NV_OVERLAY_FLAG_LIGHT_DISMISS),
        NV_OVERLAY_LAYER_POPOVER, 3u /* Bottom */, 0u, 2u};
    const NvOverlayItem both[2] = {nativeItem, inlineItem};
    NSView *views[2] = {popoverView, inlineView};
    host.set(nv::host::TopLayerPolicy{both, nv::host::TopLayerFacts{}}, views);

    CHECK(host.has_native_popovers());
    CHECK(popoverView.superview != nil);
    CHECK(popoverView.superview != host.overlay);
    CHECK(popoverView.superview.isFlipped == YES);
    CHECK(NSEqualRects(popoverView.frame, NSMakeRect(0.0, 0.0, 240.0, 160.0)));
    CHECK(host.is_view_in_popover(popoverView));
    // Inline overlay remains mounted in host.overlay at viewport coords.
    CHECK(inlineView.superview == host.overlay);
    CHECK(NSEqualRects(inlineView.frame, NSMakeRect(30.0, 50.0, 120.0, 90.0)));
    CHECK(host.overlay.subviews.count == 1u);

    // 2. Geometry update resizes hosted view in place without spurious OS dismiss.
    NvOverlayItem resized = nativeItem;
    resized.width = 300.0f;
    resized.height = 200.0f;
    const NvOverlayItem updated[1] = {resized};
    NSView *updatedViews[1] = {popoverView};
    host.set(nv::host::TopLayerPolicy{updated, nv::host::TopLayerFacts{}}, updatedViews);
    CHECK(NSEqualRects(popoverView.frame, NSMakeRect(0.0, 0.0, 300.0, 200.0)));
    CHECK(inlineView.superview == nil);
    CHECK(osDismisses.empty());

    // 3. Rust-side close detaches view (keep-alive) and suppresses on_os_light_dismiss.
    host.set(nv::host::TopLayerPolicy{}, {});
    CHECK(!host.has_native_popovers());
    CHECK(popoverView.superview == nil);
    CHECK(osDismisses.empty());

    // 4. Clear on empty is idempotent.
    host.clear();
    CHECK(!host.has_native_popovers());
  }
}

// A popover that is already open when its root first joins a window presents then (no new
// overlay sync), and one the OS dismissed is not re-presented by a later window attach.
void test_popover_open_before_window_presents_on_attach() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 400.0, 300.0)];
    NSView *anchorView = [[NSView alloc] initWithFrame:NSMakeRect(20.0, 20.0, 80.0, 32.0)];
    NSView *popoverView = [[NSView alloc] initWithFrame:CGRectZero];
    nv::apple::TopLayerHost host;
    host.ensure(root);
    [host.content addSubview:anchorView];
    std::vector<uint32_t> osDismisses;
    nv::apple::NativePopoverCallbacks cb;
    cb.resolve_anchor = [anchorView](uint32_t anchorId) -> NSView * { return anchorId == 2u ? anchorView : nil; };
    cb.on_os_light_dismiss = [&osDismisses](uint32_t ovId, uint32_t) { osDismisses.push_back(ovId); };
    host.set_native_popover_callbacks(std::move(cb));

    const NvOverlayItem item{
        10u, 20.0f, 60.0f, 200.0f, 120.0f,
        static_cast<uint16_t>(NV_OVERLAY_FLAG_NATIVE | NV_OVERLAY_FLAG_LIGHT_DISMISS),
        NV_OVERLAY_LAYER_POPOVER, 4u /* BottomStart */, 0u, 2u};
    const NvOverlayItem items[1] = {item};
    NSView *views[1] = {popoverView};
    host.set(nv::host::TopLayerPolicy{items, nv::host::TopLayerFacts{}}, views);
    // No window yet: mounted in the portal but nothing on screen.
    CHECK(host.has_native_popovers());
    CHECK(popoverView.window == nil);

    // Off-screen window: the root joins it with no further `set`.
    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(-10000.0, -10000.0, 400.0, 300.0)
                                                   styleMask:NSWindowStyleMaskBorderless
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    root.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    window.contentView = root;
    [window orderFront:nil];
    const auto shown = [&] {
      return popoverView.window != nil && popoverView.window != window &&
             host.find_popover_for_window(popoverView.window).has_value();
    };
    CHECK(run_loop_until(shown));
    CHECK([NvAppleComponentHost isDarkAppearance:popoverView.effectiveAppearance]);

    // The OS dismisses it (Escape in a transient popover): `popoverWillClose:` reports dismissal
    // IMMEDIATELY (not ~0.52s later at `popoverDidClose:`) so Rust knows it closed right away.
    const uint64_t dismissStartUs = nv::host::steady_now_us();
    CHECK([popoverView tryToPerform:@selector(cancelOperation:) with:nil]);
    CHECK(run_loop_until([&] { return !osDismisses.empty(); }, 0.35));
    const uint64_t dismissedUs = nv::host::steady_now_us();
    const uint64_t dismissElapsedUs = dismissedUs - dismissStartUs;
    CHECK(osDismisses.size() == 1u && osDismisses.front() == 10u);
    CHECK(dismissElapsedUs < 250'000u);  // immediate on popoverWillClose:, well before 0.52s fade!

    // Immediately right after the OS dismiss (< 150ms), anchor click bounce is suppressed;
    // once > 150ms elapses (even mid-fade!), clicking the trigger is allowed to re-open.
    CHECK(host.should_suppress_anchor_click(2u, dismissedUs));
    CHECK(!host.should_suppress_anchor_click(2u, dismissedUs + 200'000u));

    // A later window attach does not re-present the dismissed popover before Rust closes it.
    window.contentView = [[NSView alloc] initWithFrame:NSZeroRect];
    window.contentView = root;
    __block bool presentTurnPassed = false;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 50 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
      presentTurnPassed = true;
    });
    CHECK(run_loop_until(^{ return presentTurnPassed; }));
    CHECK(osDismisses.size() == 1u);

    host.set(nv::host::TopLayerPolicy{}, {});
    CHECK(!host.has_native_popovers());

    // Wait through the rest of the fade (~0.65s) to prove `popoverDidClose:` never double-emits.
    __block bool fadeDone = false;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 650 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
      fadeDone = true;
    });
    CHECK(run_loop_until(^{ return fadeDone; }, 1.2));
    CHECK(osDismisses.size() == 1u);
    [window orderOut:nil];
  }
}

// Verifies the full macOS `popoverWillClose:` fade + immediate Rust prune + mid-fade re-open flow:
// 1. `popoverWillClose:` fires `on_os_light_dismiss` immediately.
// 2. Rust immediately prunes the popover (`closeFromRust`), detaching `popoverView` cleanly while
//    mounting a crisp non-blank snapshot inside the fading `NSPopover`'s `contentView`.
// 3. Re-opening the popover immediately mid-fade succeeds cleanly with a fresh visible popover.
// 4. When the old popover's `popoverDidClose:` finishes, no duplicate dismiss is emitted.
void test_popover_will_close_keeps_fade_content_and_allows_mid_fade_reopen() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 400.0, 300.0)];
    root.wantsLayer = YES;
    NSView *anchorView = [[NSView alloc] initWithFrame:NSMakeRect(20.0, 20.0, 80.0, 32.0)];
    anchorView.wantsLayer = YES;
    NSView *popoverView = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 200.0, 120.0)];
    popoverView.wantsLayer = YES;
    popoverView.layer.backgroundColor = [NSColor systemBlueColor].CGColor;

    nv::apple::TopLayerHost host;
    host.ensure(root);
    [host.content addSubview:anchorView];
    std::vector<uint32_t> osDismisses;
    nv::apple::NativePopoverCallbacks cb;
    cb.resolve_anchor = [anchorView](uint32_t anchorId) -> NSView * { return anchorId == 2u ? anchorView : nil; };
    cb.on_os_light_dismiss = [&osDismisses](uint32_t ovId, uint32_t) { osDismisses.push_back(ovId); };
    host.set_native_popover_callbacks(std::move(cb));

    NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(-10000.0, -10000.0, 400.0, 300.0)
                                                   styleMask:NSWindowStyleMaskBorderless
                                                     backing:NSBackingStoreBuffered
                                                       defer:NO];
    window.releasedWhenClosed = NO;
    window.contentView = root;
    [window orderFront:nil];

    const NvOverlayItem item{
        10u, 20.0f, 60.0f, 200.0f, 120.0f,
        static_cast<uint16_t>(NV_OVERLAY_FLAG_NATIVE | NV_OVERLAY_FLAG_LIGHT_DISMISS),
        NV_OVERLAY_LAYER_POPOVER, 4u /* BottomStart */, 0u, 2u};
    const NvOverlayItem items[1] = {item};
    NSView *views[1] = {popoverView};
    host.set(nv::host::TopLayerPolicy{items, nv::host::TopLayerFacts{}}, views);
    CHECK(run_loop_until([&] {
      return popoverView.window != nil && popoverView.window != window &&
             host.find_popover_for_window(popoverView.window).has_value();
    }));

    NSView *fadingContentView = popoverView.superview;
    CHECK(fadingContentView != nil);

    // Trigger OS light dismiss (Escape).
    CHECK([popoverView tryToPerform:@selector(cancelOperation:) with:nil]);
    CHECK(run_loop_until([&] { return osDismisses.size() == 1u; }, 0.35));

    // Rust immediately reacts and prunes the overlay while AppKit is still fading the popover.
    host.set(nv::host::TopLayerPolicy{}, {});
    CHECK(!host.has_native_popovers());
    CHECK(popoverView.superview == nil);
    // The fading popover's contentView must stay non-blank (snapshot subview mounted).
    CHECK(fadingContentView.subviews.count == 1u);
    CHECK(fadingContentView.subviews.firstObject.layer.contents != nil);

    // Immediately re-open the popover mid-fade using the same (now detached) view!
    host.set(nv::host::TopLayerPolicy{items, nv::host::TopLayerFacts{}}, views);
    CHECK(host.has_native_popovers());
    CHECK(popoverView.superview != nil && popoverView.superview != fadingContentView);
    CHECK(run_loop_until([&] {
      return popoverView.window != nil && popoverView.window != window &&
             host.find_popover_for_window(popoverView.window).has_value();
    }));

    // Wait for the original fading popover's `popoverDidClose:` to finish: no duplicate dismiss
    // and the newly re-opened popover remains mounted and visible.
    __block bool oldFadeDone = false;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 700 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{
      oldFadeDone = true;
    });
    CHECK(run_loop_until(^{ return oldFadeDone; }, 1.2));
    CHECK(osDismisses.size() == 1u);
    CHECK(host.has_native_popovers());
    CHECK(popoverView.window != nil && popoverView.window != window);

    host.clear();
    CHECK(!host.has_native_popovers());
    [window orderOut:nil];
  }
}

}  // namespace

int main() {
  test_placement_edges();
  test_top_layer_native_popover_portal();
  test_popover_open_before_window_presents_on_attach();
  test_popover_will_close_keeps_fade_content_and_allows_mid_fade_reopen();
  if (g_failures != 0) {
    std::fprintf(stderr, "native_popover: %d failure(s)\n", g_failures);
    return 1;
  }
  std::printf("native_popover: ok\n");
  return 0;
}

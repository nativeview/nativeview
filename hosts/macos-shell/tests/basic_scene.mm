// Core-table scene, scroll/image caching, z-order, CSS Text 3 min-content / CoreText hit-testing,
// typography cascade, Foundation value bridge, uniform NvEvent bridge, FlatResource kind validation,
// rounded root radius, transparent borders, and pairing error tests for `nv_macos_shell_test`.
#include <nv/macos_shell/testing/harness.hpp>
#include "image_scene_support.hpp"
#import <nv/apple/scene_nodes.h>
#import <nv/image/apple/plugin.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#include <nv/host/clock.hpp>
#include <atomic>
#include <cstdio>
#include <pthread.h>

namespace {
using NvMallocLogger = void(uint32_t, uintptr_t, uintptr_t, uintptr_t, uintptr_t, uint32_t);
extern "C" NvMallocLogger *malloc_logger;
NvMallocLogger *g_prev_malloc_logger = nullptr;
pthread_t g_alloc_thread{};
std::atomic<int64_t> g_alloc_count{0};
void nv_basic_scene_count_alloc(uint32_t type, uintptr_t a1, uintptr_t a2, uintptr_t a3, uintptr_t r, uint32_t f) {
  if ((type & 2u) != 0u && pthread_equal(pthread_self(), g_alloc_thread)) g_alloc_count.fetch_add(1, std::memory_order_relaxed);
  if (g_prev_malloc_logger != nullptr) g_prev_malloc_logger(type, a1, a2, a3, r, f + 1u);
}
struct ScopedAllocCounter {
  ScopedAllocCounter() {
    g_alloc_thread = pthread_self(); g_alloc_count.store(0, std::memory_order_relaxed);
    g_prev_malloc_logger = malloc_logger; malloc_logger = nv_basic_scene_count_alloc;
  }
  ~ScopedAllocCounter() { malloc_logger = g_prev_malloc_logger; }
  [[nodiscard]] int64_t count() const noexcept { return g_alloc_count.load(std::memory_order_relaxed); }
};
}  // namespace

void run_basic_scene_tests(RCTNvMacComponentView *view) {
  // 7. Core tables: secure text input, image with a11y, scroll document sizing.
  RCTNvMacComponentView *scene = make_view();
  [scene registerTablePlugin:nv::image::apple::make_image_view_component()];
  [scene registerTablePlugin:nv::text_input::apple::make_text_input_view_component()];
  CHECK([scene.nvHost submitNv02Frame:core_table_scene()]);
  NSView *input = [scene nativeViewForNodeId:2u];
  CHECK([input isKindOfClass:[NSSecureTextField class]]);
  CHECK([((NSTextField *)input).stringValue isEqualToString:@"hunter2"]);
  CHECK([((NSTextField *)input).placeholderString isEqualToString:@"Password"]);
  // Its text lays out in the CSS content box (padding 12 left, 8 top), not the border box.
  CHECK([input isKindOfClass:[NvSecureInputTextField class]]);
  const CGRect inputContent = ((NvSecureInputTextField *)input).nvContentBox;
  CHECK(near(inputContent.origin.x, 12.0) && near(inputContent.origin.y, 8.0) &&
        near(inputContent.size.width, input.bounds.size.width - 12.0) &&
        near(inputContent.size.height, input.bounds.size.height - 8.0));
  NSView *image = [scene nativeViewForNodeId:3u];
  CHECK([image isKindOfClass:[NvAppleImageView class]] && ((NvAppleImageView *)image).image != nil);
  NSColor *tint = [((NvAppleImageView *)image).contentTintColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
  CHECK(tint != nil && near(tint.greenComponent, 1.0) && near(tint.redComponent, 0.0));
  CHECK([image.accessibilityLabel isEqualToString:@"Brand logo"] && [image.accessibilityRole isEqualToString:NSAccessibilityImageRole]);
  CHECK(![scene nativeViewForNodeId:6u].accessibilityElement);  // `NV_ARIA_ROLE_PRESENTATION` -> non-element
  NSView *scroller = [scene nativeViewForNodeId:4u];
  CHECK([scroller isKindOfClass:[NSScrollView class]]);
  NSScrollView *macScroll = (NSScrollView *)scroller;
  CHECK([scene nativeViewForNodeId:5u].superview == macScroll.documentView);
  CHECK(near(macScroll.documentView.frame.size.height, 400.0));
  CHECK(macScroll.verticalScrollElasticity == NSScrollElasticityNone);
  CHECK(near(macScroll.contentView.bounds.origin.y, 75.0));
  // Non-seek scene re-render must NOT snap active out-of-bounds rubber-band back to clamped bounds,
  // whereas an explicit `requested_scroll_seq` jump overrides immediately (P1 #6).
  NSImage *before4 = ((NvAppleImageView *)image).image;
  CHECK(near(before4.size.width, 4.0));
  [macScroll.contentView scrollToPoint:NSMakePoint(0.0, -24.0)];
  CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));
  CHECK([scene.nvHost submitNv02Frame:rewritten_image_scene()]);
  CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));
  CHECK([scene nativeViewForNodeId:3u] == image && near(((NvAppleImageView *)image).image.size.width, 8.0));
  CHECK(scene.nvLastReconciledDirtyCount == 1u && scene.nvLastReconciledRemovedCount == 0u);
  CHECK(![scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 60.0) explicitSeek:NO]);
  CHECK(near(macScroll.contentView.bounds.origin.y, -24.0));  // out-of-bounds rubber-band preserved
  CHECK([scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 60.0) explicitSeek:YES]);
  CHECK(near(macScroll.contentView.bounds.origin.y, 60.0));   // explicit seek applies immediately
  CHECK([scene nvUpdateScrollView:macScroll contentOffset:CGPointMake(0.0, 90.0) explicitSeek:NO]);
  CHECK(near(macScroll.contentView.bounds.origin.y, 90.0));   // in-bounds anchor delta applies immediately
  // Verify nested `overscroll-behavior: contain` swallows boundary wheel events on `NvMacScrollView`.
  {
    NSScrollView *outerSv = [[NSScrollView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 200.0, 200.0)];
    NSView *outerDoc = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 200.0, 800.0)];
    outerSv.documentView = outerDoc;
    [outerSv.contentView scrollToPoint:NSMakePoint(0.0, 100.0)];
    nv::apple::NodeView scrollNode{};
    scrollNode.node_id = 99u;
    scrollNode.kind = nv::apple::NodeKind::Scroll;
    scrollNode.scroll_axes = NV_SCROLL_AXES_VERTICAL;
    scrollNode.overscroll_behavior_y = NV_OVERSCROLL_BEHAVIOR_CONTAIN;
    NSView *innerSv = [scene nvCreateNativeViewForNode:scrollNode];
    innerSv.frame = NSMakeRect(0.0, 0.0, 200.0, 120.0);
    [scene nvUpdateNativeView:innerSv
                       forNode:scrollNode];
    [scene nvUpdateScrollView:innerSv contentSize:CGSizeMake(200.0, 400.0)];
    [outerDoc addSubview:innerSv];
    CGEventRef cgWheel = CGEventCreateScrollWheelEvent(nullptr, kCGScrollEventUnitPixel, 1, 40);
    NSEvent *wheelUp = [NSEvent eventWithCGEvent:cgWheel];
    CFRelease(cgWheel);
    [innerSv scrollWheel:wheelUp];
    CHECK(near(outerSv.contentView.bounds.origin.y, 100.0));  // Contain blocked wheel-up leak to outer
    // Verify `NvMacScrollView` paints opaque, semi-transparent (matching NSView without double-blending),
    // and cleared backgrounds cleanly across real AppKit `updateLayer` display passes.
    {
      NSWindow *bgWin = [[NSWindow alloc] initWithContentRect:NSMakeRect(0.0, 0.0, 120.0, 60.0)
                                                    styleMask:NSWindowStyleMaskBorderless
                                                      backing:NSBackingStoreBuffered
                                                        defer:NO];
      bgWin.releasedWhenClosed = NO;
      NSView *backdrop = [[NSView alloc] initWithFrame:NSMakeRect(0.0, 0.0, 120.0, 60.0)];
      backdrop.wantsLayer = YES;
      backdrop.layer.backgroundColor = NSColor.blackColor.CGColor;
      bgWin.contentView = backdrop;

      nv::apple::NodeView bgScrollNode{};
      bgScrollNode.node_id = 101u;
      bgScrollNode.kind = nv::apple::NodeKind::Scroll;
      bgScrollNode.style.clips_children = true;
      NSView *sv = [scene nvCreateNativeViewForNode:bgScrollNode];
      sv.frame = NSMakeRect(0.0, 0.0, 60.0, 60.0);
      [backdrop addSubview:sv];

      nv::apple::NodeView bgBoxNode{};
      bgBoxNode.node_id = 102u;
      bgBoxNode.kind = nv::apple::NodeKind::Container;
      NSView *box = [scene nvCreateNativeViewForNode:bgBoxNode];
      box.frame = NSMakeRect(60.0, 0.0, 60.0, 60.0);
      [backdrop addSubview:box];

      auto samplePixel = [&](NSInteger x, NSInteger y) -> NSColor * {
        [backdrop layoutSubtreeIfNeeded];
        [backdrop displayIfNeeded];
        NSBitmapImageRep *rep = [backdrop bitmapImageRepForCachingDisplayInRect:backdrop.bounds];
        [backdrop cacheDisplayInRect:backdrop.bounds toBitmapImageRep:rep];
        return [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      };

      // 1. Opaque color persists through displayIfNeeded / updateLayer.
      bgScrollNode.style.background_rgba = 0xFF141820u;
      bgBoxNode.style.background_rgba = 0xFF141820u;
      [scene nvUpdateNativeView:sv forNode:bgScrollNode];
      [scene nvUpdateNativeView:box forNode:bgBoxNode];
      NSColor *svOpaque = samplePixel(30, 30);
      NSColor *boxOpaque = samplePixel(90, 30);
      CHECK(svOpaque != nil && boxOpaque != nil);
      CHECK(std::abs(svOpaque.redComponent - boxOpaque.redComponent) < 0.02 &&
            std::abs(svOpaque.greenComponent - boxOpaque.greenComponent) < 0.02 &&
            std::abs(svOpaque.blueComponent - boxOpaque.blueComponent) < 0.02);
      CHECK(svOpaque.redComponent > 0.05);  // not cleared to black/white

      // 2. Semi-transparent color matches plain NSView (no double-blending with NSClipView).
      bgScrollNode.style.background_rgba = 0x80FFFFFFu;
      bgBoxNode.style.background_rgba = 0x80FFFFFFu;
      [scene nvUpdateNativeView:sv forNode:bgScrollNode];
      [scene nvUpdateNativeView:box forNode:bgBoxNode];
      NSColor *svSemi = samplePixel(30, 30);
      NSColor *boxSemi = samplePixel(90, 30);
      CHECK(svSemi != nil && boxSemi != nil);
      CHECK(std::abs(svSemi.redComponent - boxSemi.redComponent) < 0.02 &&
            std::abs(svSemi.greenComponent - boxSemi.greenComponent) < 0.02 &&
            std::abs(svSemi.blueComponent - boxSemi.blueComponent) < 0.02);

      // 3. Clearing background_rgba to 0u renders transparent over the black backdrop.
      bgScrollNode.style.background_rgba = 0u;
      [scene nvUpdateNativeView:sv forNode:bgScrollNode];
      NSColor *svClear = samplePixel(30, 30);
      CHECK(svClear != nil && svClear.redComponent < 0.02 &&
            svClear.greenComponent < 0.02 && svClear.blueComponent < 0.02);

      [scene nvWillDestroyNativeView:sv forNodeId:101u];
      [scene nvWillDestroyNativeView:box forNodeId:102u];
      [bgWin close];
    }
    [scene nvWillDestroyNativeView:innerSv forNodeId:99u];
  }

  // 7'. Inline images decode once per resource, re-decode on tag-1 rewrite, and clear their
  //     cache in `clearNativeNodeViews`; a still-live detached child leaves its parent; scroll
  //     content follows a resized child and its moved sibling.
  {
    RCTNvMacComponentView *det = make_view();
    [det registerTablePlugin:nv::image::apple::make_image_view_component()];
    __weak NSImage *weakImg8 = nil;
    @autoreleasepool {
      CHECK([det.nvHost submitNv02Frame:detach_scene(1u)]);
      NvAppleImageView *a = (NvAppleImageView *)[det nativeViewForNodeId:2u];
      NvAppleImageView *b = (NvAppleImageView *)[det nativeViewForNodeId:3u];
      CHECK([a isKindOfClass:[NvAppleImageView class]] && [b isKindOfClass:[NvAppleImageView class]]);
      CHECK(a.image != nil && a.image == b.image);  // one decode shared by both nodes
      NSScrollView *sv = (NSScrollView *)[det nativeViewForNodeId:4u];
      CHECK([sv isKindOfClass:[NSScrollView class]] && near(sv.documentView.frame.size.height, 600.0));
      NSView *parent = b.superview;
      CHECK(parent != nil && [parent.subviews containsObject:b]);
      CHECK([det.nvHost submitNv02Frame:detach_scene(2u)]);
      CHECK([det nativeViewForNodeId:3u] == b);  // still live, so still realized ...
      CHECK(b.superview == nil && ![parent.subviews containsObject:b]);  // ... but detached
      CHECK(a.superview == parent && sv.superview == parent);
      CHECK(near([det nativeViewForNodeId:6u].frame.origin.y, 100.0));
      CHECK(near(sv.documentView.frame.size.height, 300.0));

      // Rewriting tag-1 inline image under the same resource id 9 evicts cache and re-decodes.
      NSImage *img4 = a.image;
      CHECK(near(img4.size.width, 4.0));
      CHECK([det.nvHost submitNv02Frame:detach_scene(3u)]);
      CHECK([det nativeViewForNodeId:2u] == a);
      CHECK(a.image != nil && a.image != img4 && near(a.image.size.width, 8.0));
      weakImg8 = a.image;
      [det.nvHost clearNativeNodeViews];
    }
    CHECK([det nativeViewForNodeId:2u] == nil && [det nativeViewForNodeId:3u] == nil);
    CHECK(weakImg8 == nil);  // `det` is still alive; `_adapter.inline_images` released its NSImage on clear
  }

  // 7''. Deferred `z_index` batch restacking updates sibling order in `finish_sync` without a
  //      `set_children` change on the parent.
  {
    RCTNvMacComponentView *zview = make_view();
    CHECK([zview.nvHost submitNv02Frame:z_order_scene(1u)]);
    NSView *box = [zview nativeViewForNodeId:2u];
    NSView *n3 = [zview nativeViewForNodeId:3u];
    NSView *n4 = [zview nativeViewForNodeId:4u];
    NSView *n5 = [zview nativeViewForNodeId:5u];
    CHECK(box != nil && [box.subviews isEqualToArray:(@[ n3, n4, n5 ])]);
    CHECK([zview.nvHost submitNv02Frame:z_order_scene(2u)]);
    CHECK([box.subviews isEqualToArray:(@[ n5, n4, n3 ])]);
    CHECK([zview.nvHost submitNv02Frame:z_order_scene(3u)]);
    CHECK([box.subviews isEqualToArray:(@[ n5, n3, n4 ])]);
  }

  // 7a. CSS Text 3 min-content parity across `Word`, `BreakWord`, `Anywhere`, `BreakAll`, and
  //     `None` (`white-space: nowrap | pre` never collapses to single words).
  {
    const auto measure = [](std::string_view sv, uint8_t white_space, uint8_t word_break, uint8_t overflow_wrap,
                            float max_w) {
      NvTextRun run = nv::host::make_text_run(0u, static_cast<uint32_t>(sv.size()), 14.0f, 400u);
      NvTextParagraphView pv = nv::host::make_single_run_paragraph(sv, &run);
      pv.white_space = white_space;
      pv.word_break = word_break;
      pv.overflow_wrap = overflow_wrap;
      float w = 0.0f, h = 0.0f;
      nv::apple::native_paragraph_measure(nullptr, &pv, max_w, &w, &h);
      return std::pair{w, h};
    };
    constexpr std::string_view kPhrase = "considerably long";
    const auto [lw, lh] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, INFINITY);
    const auto [ww, wh] = measure("considerably", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, INFINITY);
    const auto [mw_word, mh_word] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
    CHECK(mw_word > 0.0f && mw_word < lw && mh_word > lh && std::fabs(mw_word - ww) <= 1.0f);

    const auto [mw_bw, mh_bw] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_BREAK_WORD, 0.0f);
    CHECK(std::fabs(mw_bw - ww) <= 1.0f && mh_bw > lh);

    const auto [mw_any, mh_any] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
    CHECK(mw_any > 0.0f && mw_any < ww && mh_any > mh_word);

    const auto [mw_wbw, mh_wbw] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_WORD, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
    CHECK(mw_wbw > 0.0f && mw_wbw < ww && mh_wbw > mh_word);

    const auto [mw_ba, mh_ba] = measure(kPhrase, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_ALL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
    CHECK(mw_ba > 0.0f && mw_ba < ww && mh_ba > mh_word);

    // Whitespace-only min-content parity: `Anywhere` and `BreakAll` skip whitespace clusters
    // just like `Word`/`BreakWord` (falling back to unconstrained layout instead of space-width wrapping).
    const auto [ws_word_w, ws_word_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
    const auto [ws_any_w, ws_any_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
    const auto [ws_ba_w, ws_ba_h] = measure("   ", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_BREAK_ALL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
    CHECK(near(ws_any_w, ws_word_w) && near(ws_any_h, ws_word_h));
    CHECK(near(ws_ba_w, ws_word_w) && near(ws_ba_h, ws_word_h));

    // Long repeated-character string exercises per-call cluster deduplication.
    const std::string repeated = std::string(1000u, 'i') + "W";
    const auto [rep_w, rep_h] = measure(repeated, NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, 0.0f);
    const auto [single_w, single_h] = measure("W", NV_WHITE_SPACE_NORMAL, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_ANYWHERE, INFINITY);
    CHECK(std::fabs(rep_w - single_w) <= 1.0f && rep_h > single_h);

    for (const uint8_t ws : {uint8_t{NV_WHITE_SPACE_NO_WRAP}, uint8_t{NV_WHITE_SPACE_PRE}}) {
      const auto [nw0, nh0] = measure(kPhrase, ws, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 0.0f);
      const auto [nw40, nh40] = measure(kPhrase, ws, NV_WORD_BREAK_NORMAL, NV_OVERFLOW_WRAP_NORMAL, 40.0f);
      CHECK(near(nw0, lw) && near(nh0, lh) && near(nw40, lw) && near(nh40, lh));
    }
    // Multi-run CoreText hit-testing resolves per-run NodeIds, skips HIDDEN runs, and misses trailing whitespace.
    {
      const std::string_view multi = "Hello hidden World";
      NvTextRun runs[3] = {
          nv::host::make_text_run(0u, 6u, 16.0f, 400u),
          nv::host::make_text_run(6u, 7u, 16.0f, 400u),
          nv::host::make_text_run(13u, 5u, 16.0f, 700u),
      };
      runs[0].node_id = 10u;
      runs[1].node_id = 11u;
      runs[1].run_flags = NV_TEXT_RUN_FLAG_HIDDEN;
      runs[2].node_id = 12u;
      NvTextParagraphView mpv{};
      mpv.text = NvStrSlice{reinterpret_cast<const uint8_t *>(multi.data()), multi.size()};
      mpv.runs = runs;
      mpv.run_count = 3u;
      float mw = 0.0f, mh = 0.0f;
      nv::apple::native_paragraph_measure(nullptr, &mpv, 400.0f, &mw, &mh);
      CHECK(mw > 0.0f && mh > 0.0f);
      const float mid_y = mh * 0.5f;
      CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, 4.0f, mid_y) == 10u);
      CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw * 0.5f, mid_y) == 0u);  // HIDDEN
      CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw - 10.0f, mid_y) == 12u);
      CHECK(nv::apple::native_paragraph_hit_test(nullptr, &mpv, 400.0f, mw + 40.0f, mid_y) == 0u);  // trailing space
    }
    (void)wh;
  }

  // 7b. Inherited typography cascades through dirty non-typography children to a recycled
  //     (generation 1) child, and clearing an ancestor's Typography restyles the subtree.
  RCTNvMacComponentView *typo = make_view();
  CHECK([typo.nvHost submitNv02Frame:typography_scene(1u)]);
  CHECK(near(font_size(typo, 4u), 30.0) && near(font_size(typo, kRecycledLeaf), 30.0));
  CHECK([typo.nvHost submitNv02Frame:typography_scene(2u)]);
  CHECK(near(font_size(typo, 4u), 20.0));             // through the dirty `mid`
  CHECK(near(font_size(typo, kRecycledLeaf), 20.0));  // raw NodeId resolved to its slot
  CHECK([typo.nvHost submitNv02Frame:typography_scene(3u)]);
  CHECK(font_size(typo, 4u) > 0.0 && !near(font_size(typo, 4u), 20.0));
  CHECK(font_size(typo, kRecycledLeaf) > 0.0 && !near(font_size(typo, kRecycledLeaf), 20.0));

  // 7c. Foundation values: mixed-type dictionary keys are skipped (never compared), nesting is
  //     depth-limited per level.
  CHECK([view applyPropsDictionary:(NSDictionary *)@{@"title" : @"Mixed keys", @1 : @"numeric key", NSNull.null : @2}]);
  CHECK([label_text(view, DemoApp::kTitle) isEqualToString:@"Mixed keys"]);
  {
    nv::apple::ValueArena arena;
    id deep = @"leaf";
    for (int i = 0; i < 40; ++i) deep = @{@"k" : deep};
    const NvValue v = nv::apple::nv_value_from_objc_object(deep, arena);
    uint32_t levels = 0u;
    for (const NvValue *p = &v; p->tag == NV_VAL_MAP && p->data.map_val.len == 1u; p = &p->data.map_val.ptr[0].value) {
      ++levels;
    }
    CHECK(levels == 33u);  // depth 0..32 are maps; the 34th level is cut to null
    id list = @"leaf";
    for (int i = 0; i < 40; ++i) list = @[ list ];
    const NvValue a = nv::apple::nv_value_from_objc_object(list, arena);
    levels = 0u;
    for (const NvValue *p = &a; p->tag == NV_VAL_ARRAY && p->data.array_val.len == 1u; p = &p->data.array_val.ptr[0]) {
      ++levels;
    }
    CHECK(levels == 33u);  // arrays and dictionaries count one level each
  }

  // 7d. Track 1B-1d uniform 64-byte `NvEvent` bridge: interaction, text, scroll, key, and custom `NvBinValue`.
  {
    nv::host::OwnedEvents evs;
    CHECK(evs.push_table_event_text(NV_TABLE_TEXT_INPUT_KEY, 7u, 2u, 100u, NV_TEXT_INPUT_EVENT_CHANGE, "hello"));
    CHECK(evs.push_scroll(7u, 4u, 200u, 10.0f, 20.0f, 300.0f, 400.0f));
    CHECK(evs.push_key(7u, 2u, 300u, NV_INTERACTION_EVENT_KEY_DOWN, "Enter", "Enter", 0u, 13u));
    nv::host::BinWriter bin;
    const auto m = bin.begin_map(1u);
    bin.write_map_key("msg");
    bin.write_str("ok");
    bin.end(m);
    CHECK(evs.push_custom(7u, 3u, 400u, "customPing", bin.bytes()));
    const NvEventBatch batch = evs.batch();
    const auto span = nv::host::batch_events(batch);
    CHECK(span.size() == 4u);
    CHECK([nv::apple::event_name(span[0], batch) isEqualToString:@"tableEvent"]);
    NSDictionary<NSString *, id> *textDict = nv::apple::payload_dictionary_from_event(span[0], batch);
    CHECK([textDict[@"table"] isEqual:@(NV_TABLE_TEXT_INPUT_KEY)]);
    CHECK([textDict[@"event"] isEqual:@(NV_TEXT_INPUT_EVENT_CHANGE)]);
    CHECK([textDict[@"text"] isEqualToString:@"hello"]);
    CHECK([nv::apple::event_name(span[1], batch) isEqualToString:@"scroll"]);
    CHECK([nv::apple::payload_dictionary_from_event(span[1], batch)[@"height"] isEqual:@400.0f]);
    CHECK([nv::apple::event_name(span[2], batch) isEqualToString:@"keyDown"]);
    CHECK([nv::apple::payload_dictionary_from_event(span[2], batch)[@"key"] isEqualToString:@"Enter"]);
    CHECK([nv::apple::event_name(span[3], batch) isEqualToString:@"customPing"]);
    CHECK([nv::apple::payload_dictionary_from_event(span[3], batch)[@"value"][@"msg"] isEqualToString:@"ok"]);
  }

  // 7e. FlatResource kind validation rejects `nv.res.draw_list` payloads on `nv.image` lookups
  //     (including the colliding `[1, 1, 0]` wire vector and valid `ImageSrc` bytes under the wrong
  //     kind), `NvAppleSceneReconciler` passes `kImageSrcKind`, and empty `EncodedBytes` (`[1, 0]`)
  //     never routes through the URL cache.
  {
    const Key64 kDrawListKind = Key64::of("nv.res.draw_list");
    // `[1, 1, 0]` = valid DrawList([Clear(0)]) and valid ImageSrc::EncodedBytes([0]).
    const std::vector<uint8_t> colliding = {1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0};
    const std::vector<uint8_t> valid_png_src = nv::image::encode_image_url(png_data_uri(4));
    auto make_img_scene = [&](Key64 kind, std::vector<uint8_t> payload, bool with_draw_holders) -> NSData * {
      Nv02FrameBuilder b(1u);
      b.declare_core_tables();
      declare_image_table(b);
      constexpr uint8_t kHolderSlot = 30u;
      const std::array<uint32_t, 1> holder_def = {0u};
      const std::array<uint8_t, 1> holder_fx = {0u};
      if (with_draw_holders) {
        b.declare({Key64::of("test.draw_holder"), Key64::of("test.draw_holder.v1"), kHolderSlot, true, 0u,
                   holder_def, holder_fx, 0u, 1u, "test.draw_holder"});
        b.create_nodes({1u, 2u, 3u, 4u});
      } else {
        b.create_nodes({1u, 2u});
      }
      b.define_resource(9u, kind, payload);
      std::array<uint32_t, NV_TABLE_IMAGE_WORDS> img{};
      std::copy(std::begin(NV_TABLE_IMAGE_DEFAULTS), std::end(NV_TABLE_IMAGE_DEFAULTS), img.begin());
      b.patch(kImageWireSlot, 2u, set_field(img, NV_TABLE_IMAGE_SRC, 9u), img);
      if (with_draw_holders) {
        b.define_resource(10u, kDrawListKind, colliding);
        b.define_resource(11u, kDrawListKind, valid_png_src);
        const std::array<uint32_t, 1> r10 = {10u}, r11 = {11u};
        b.patch(kHolderSlot, 3u, 1u, r10);
        b.patch(kHolderSlot, 4u, 1u, r11);
        b.set_children(1u, {2u, 3u, 4u});
      } else {
        b.set_children(1u, {2u});
      }
      const std::vector<uint8_t> frame = b.finish();
      return [NSData dataWithBytes:frame.data() length:frame.size()];
    };
    // Rust `WireDecoder` rejects binding a `kDrawListKind` resource directly to a core typed resource word.
    {
      Nv02FrameBuilder b(1u);
      b.declare_core_tables().create_nodes({1u, 2u});
      b.define_resource(9u, kDrawListKind, colliding);
      std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
      std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
      b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 2u,
              set_field(vis, NV_TABLE_VISUAL_BOX_SHADOWS, 9u), vis);
      b.set_children(1u, {2u});
      const std::vector<uint8_t> bad = b.finish();
      RCTNvMacComponentView *v_wire = make_view();
      CHECK(![v_wire.nvHost submitNv02Frame:[NSData dataWithBytes:bad.data() length:bad.size()]]);
    }
    // Host-side plugin lookup enforces `expectedKind` on dynamically declared `nv.image` tables too.
    {
      RCTNvMacComponentView *v_mismatch = make_view();
      [v_mismatch registerTablePlugin:nv::image::apple::make_image_view_component()];
      CHECK([v_mismatch.nvHost submitNv02Frame:make_img_scene(kDrawListKind, colliding, false)]);
      CHECK(((NvAppleImageView *)[v_mismatch nativeViewForNodeId:2u]).image == nil);
    }
    // Host-side lookup enforces `expectedKind` on live runtime resources (colliding `[1, 1, 0]` and PNG bytes).
    RCTNvMacComponentView *v1 = make_view();
    [v1 registerTablePlugin:nv::image::apple::make_image_view_component()];
    CHECK([v1.nvHost submitNv02Frame:make_img_scene(nv::image::kImageSrcKind, valid_png_src, true)]);
    CHECK(((NvAppleImageView *)[v1 nativeViewForNodeId:2u]).image != nil);
    CHECK([v1.nvHost resourceBytesForId:9u expectedKind:nv::image::kImageSrcKind.value] != nil);
    CHECK([v1.nvHost resourceBytesForId:9u expectedKind:kDrawListKind.value] == nil);
    NSData *draw10 = [v1.nvHost resourceBytesForId:10u expectedKind:kDrawListKind.value];
    CHECK(draw10 != nil && draw10.length == colliding.size());
    CHECK([v1.nvHost resourceBytesForId:10u expectedKind:nv::image::kImageSrcKind.value] == nil);
    CHECK([v1.nvHost resourceBytesForId:11u expectedKind:kDrawListKind.value] != nil);
    CHECK([v1.nvHost resourceBytesForId:11u expectedKind:nv::image::kImageSrcKind.value] == nil);
    // Direct `NvAppleSceneReconciler` check: requests `kImageSrcKind`, rejects mismatched kind.
    {
      auto sess = nv::host::RuntimeSession::create(nv_runtime_get_interface(NV_RUNTIME_ABI_VERSION));
      CHECK(sess.has_value());
      NSData *f = make_img_scene(nv::image::kImageSrcKind, valid_png_src, false);
      CHECK(sess->submit_nv02(std::span<const uint8_t>(static_cast<const uint8_t *>(f.bytes), f.length)) == NV_RUNTIME_OK);
      __block uint64_t seen_kind = 0u;
      RCTNvMacComponentView *adapter = make_view();
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc]
          initWithAdapter:(id<NvAppleComponentViewAdapter>)adapter
                resources:^NSData *(uint32_t rid, uint64_t expectedKind) {
                  seen_kind = expectedKind;
                  // Pretend resource 9 had kind `kDrawListKind`: provider must reject `kImageSrcKind`.
                  if (rid != 9u || expectedKind != kDrawListKind.value) return nil;
                  return [NSData dataWithBytes:valid_png_src.data() length:valid_png_src.size()];
                }];
      [rec registerTablePlugin:nv::image::apple::make_image_view_component()];
      auto guard = sess->acquire_scene();
      CHECK(guard.has_value());
      [rec syncFromScene:guard->reader()];
      CHECK(seen_kind == nv::image::kImageSrcKind.value);
      NvAppleImageView *iv = (NvAppleImageView *)[rec nativeViewForNodeId:2u];
      CHECK([iv isKindOfClass:[NvAppleImageView class]] && iv.image == nil);
    }
    // Empty `EncodedBytes` (`[1, 0]`) under `kImageSrcKind` yields nil and never hits URL cache.
    RCTNvMacComponentView *v4 = make_view();
    [v4 registerTablePlugin:nv::image::apple::make_image_view_component()];
    CHECK([v4.nvHost submitNv02Frame:make_img_scene(nv::image::kImageSrcKind, nv::image::encode_image_bytes({}), false)]);
    CHECK(((NvAppleImageView *)[v4 nativeViewForNodeId:2u]).image == nil);
  }

  // 7f. The root's style paints on the host view: its radius follows the host's size (CSS
  //     scales `radius.full` down to half the shorter side; above that CA draws nothing).
  {
    RCTNvMacComponentView *pill = make_view();
    CHECK([pill.nvHost submitNv02Frame:rounded_root_scene()]);
    CHECK(near(pill.layer.cornerRadius, 150.0) && pill.layer.backgroundColor != nil);
    [pill setFrameSize:NSMakeSize(200, 80)];
    CHECK(near(pill.layer.cornerRadius, 40.0));
    [pill setFrameSize:NSMakeSize(600, 500)];
    CHECK(near(pill.layer.cornerRadius, 250.0));
    CHECK(oversized_corner_radii(pill) == 0u);
  }
  {
    // A transparent border (e.g. a reserved focus-ring slot) draws nothing: Core Animation strokes
    // a `nil` `borderColor` as opaque black, so it takes zero width instead.
    CALayer *layer = [CALayer layer];
    nv::apple::NodeStyle style;
    auto apply_border = [&](uint32_t rgba) {
      style.border_width = 1.0f;
      style.border_rgba = rgba;
      style.resolved_borders = nv::host::resolve_box_borders(1.0f, rgba, NV_BORDER_STYLE_SOLID, nullptr, false);
      nv::apple::apply_common_layer_style(layer, style, CGSizeMake(40, 20));
    };
    apply_border(0x00FF0000u);
    CHECK(near(layer.borderWidth, 0.0));
    apply_border(0xFF102030u);
    CHECK(near(layer.borderWidth, 1.0) && layer.borderColor != nil && CGColorGetAlpha(layer.borderColor) > 0.99);
    apply_border(0u);
    CHECK(near(layer.borderWidth, 0.0));
  }

  // 7g. Finding #13: zero-copy `ResourceSpanProvider` in `resolve_node_style_resources` + unchanged `box_shape` guard.
  {
    auto append_u32 = [](std::vector<uint8_t> &dst, uint32_t v) {
      dst.insert(dst.end(), {uint8_t(v & 0xFFu), uint8_t((v >> 8u) & 0xFFu), uint8_t((v >> 16u) & 0xFFu), uint8_t((v >> 24u) & 0xFFu)});
    };
    auto append_f32 = [&](std::vector<uint8_t> &dst, float f) { uint32_t b = 0u; std::memcpy(&b, &f, 4u); append_u32(dst, b); };
    std::vector<uint8_t> shape_a, filter_buf, fill_buf;
    append_u32(shape_a, 2u); append_u32(shape_a, 4u);
    const float pts[4][2] = {{0.f, 0.f}, {1.f, 0.f}, {1.f, 1.f}, {0.f, 1.f}};
    for (const auto &pt : pts) {
      append_f32(shape_a, pt[0]); append_f32(shape_a, 0.f); append_f32(shape_a, pt[1]);
      append_f32(shape_a, 0.f);   append_f32(shape_a, 8.f); append_f32(shape_a, 0.f);
    }
    std::vector<uint8_t> shape_b = shape_a; shape_b[24] ^= 1u;
    append_u32(filter_buf, 0u); append_u32(filter_buf, 1u); append_u32(filter_buf, NV_FILTER_HEADER_WORDS);
    append_u32(filter_buf, 0u); append_u32(filter_buf, NV_FILTER_STAGE_BLUR); append_f32(filter_buf, 4.0f);
    for (int k = 1; k < 20; ++k) append_f32(filter_buf, 0.0f);
    append_u32(filter_buf, 0u);
    append_u32(fill_buf, 0u); append_u32(fill_buf, 0xFF224466u);

    struct FixtureRes { std::span<const uint8_t> shape, filter, fill; } res_ctx{shape_a, filter_buf, fill_buf};
    const nv::apple::ResourceSpanProvider span_provider{
        [](void *ctx, uint32_t id, uint64_t kind) -> std::span<const uint8_t> {
          const auto *r = static_cast<const FixtureRes *>(ctx);
          if ((id == 10u || id == 11u) && kind == nv::host::kBoxShapeKind.value) return r->shape;
          if (id == 12u && kind == nv::host::kFilterListKind.value) return r->filter;
          if (id == 13u && kind == nv::host::kBackgroundFillKind.value) return r->fill;
          return {};
        },
        &res_ctx};
    NvAppleResourceProvider nsdata_provider = ^NSData *(uint32_t id, uint64_t kind) {
      const auto sp = span_provider(id, kind);
      return sp.empty() ? nil : [NSData dataWithBytes:sp.data() length:sp.size()];
    };

    auto make_styled = []() {
      nv::apple::NodeView n;
      n.style.clip_path_res = 10u; n.style.border_shape_res = 11u;
      n.style.filter_res = 12u;    n.style.background_fill_res = 13u;
      return n;
    };
    nv::apple::NodeView v = make_styled();
    nv::apple::resolve_node_style_resources(v, span_provider);
    CHECK(v.style.clip_path_bytes.data() == shape_a.data() && v.style.border_shape_bytes.data() == shape_a.data());
    CHECK(v.style.filter.count == 1u && v.style.background_rgba == 0xFF224466u && v.style.clip_path_owner == nil);

    int64_t after_allocs = 0, before_allocs = 0;
    const uint64_t t_after0 = nv::host::steady_now_ns();
    {
      ScopedAllocCounter c;
      for (int i = 0; i < 4000; ++i) {
        nv::apple::NodeView tmp = make_styled();
        nv::apple::resolve_node_style_resources(tmp, span_provider);
        CHECK(tmp.style.background_rgba == 0xFF224466u);
      }
      after_allocs = c.count();
    }
    const double after_ns = static_cast<double>(nv::host::steady_now_ns() - t_after0) / 4000.0;
    CHECK(after_allocs == 0);

    const uint64_t t_before0 = nv::host::steady_now_ns();
    {
      ScopedAllocCounter c;
      for (int i = 0; i < 4000; ++i) {
        @autoreleasepool {
          nv::apple::NodeView tmp = make_styled();
          nv::apple::resolve_node_style_resources(tmp, nsdata_provider);
          std::vector<uint8_t> lc(tmp.style.clip_path_bytes.begin(), tmp.style.clip_path_bytes.end());
          std::vector<uint8_t> ls(tmp.style.border_shape_bytes.begin(), tmp.style.border_shape_bytes.end());
          CHECK(lc.size() == shape_a.size() && ls.size() == shape_a.size());
        }
      }
      before_allocs = c.count();
    }
    const double before_ns = static_cast<double>(nv::host::steady_now_ns() - t_before0) / 4000.0;
    const size_t copied_before = shape_a.size() * 4u + filter_buf.size() + fill_buf.size();
    std::fprintf(stderr,
                 "[S6-BENCH] #13 Apple resolve_node_style_resources: before=%lld/4000 allocs (%.1f ns/op, %zu B/op) -> "
                 "after=%lld/4000 allocs (%.1f ns/op, 0 B/op)\n",
                 static_cast<long long>(before_allocs), before_ns, copied_before,
                 static_cast<long long>(after_allocs), after_ns);

    CALayer *shaped = [CALayer layer];
    v.style.scene_epoch = 1u; v.style.clip_path_dirty = true; v.style.border_shape_dirty = true; v.style.opacity = 1.0f;
    nv::apple::apply_common_layer_style(shaped, v.style, CGSizeMake(120, 60));
    v.style.clip_path_dirty = false; v.style.border_shape_dirty = false;
    int64_t unchanged_allocs = 0;
    { ScopedAllocCounter c; nv::apple::apply_common_layer_style(shaped, v.style, CGSizeMake(120, 60)); unchanged_allocs = c.count(); }
    CHECK(unchanged_allocs == 0);
    v.style.opacity = 0.5f;
    nv::apple::apply_common_layer_style(shaped, v.style, CGSizeMake(120, 60));
    CHECK(near(shaped.opacity, 0.5));
    res_ctx.shape = shape_b;
    nv::apple::NodeView v2 = make_styled();
    v2.style.scene_epoch = 1u; v2.style.clip_path_dirty = true; v2.style.border_shape_dirty = true;
    nv::apple::resolve_node_style_resources(v2, span_provider);
    CHECK(v2.style.border_shape_bytes.data() == shape_b.data());
    nv::apple::apply_common_layer_style(shaped, v2.style, CGSizeMake(120, 60));
  }

  // 8. Pairing errors surface the runtime's diagnostics.
  NSError *err = nil;
  CHECK(![scene connectPairedEndpoint:@"" token:@"" surfaceId:1u error:&err] && err.localizedDescription.length > 0);
  CHECK(!scene.isPaired);
}

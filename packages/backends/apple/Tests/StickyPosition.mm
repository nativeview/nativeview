// macOS AppKit unit & hit-test verification for `Position::Sticky` and scroll-cull resource
// realization on `NvAppleSceneReconciler` / `NvAppleComponentHost`.
#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>

#include <nv/host/core_resources.hpp>
#include <nv/host/nv02_writer.hpp>
#include <nv/host/sticky.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <array>
#include <bit>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <vector>

@interface NvStickyFlippedView : NSView
@end
@implementation NvStickyFlippedView
- (BOOL)isFlipped { return YES; }
@end

@interface NvStickyTestScrollView : NSScrollView
@property(nonatomic, assign) BOOL isRtl;
@end
@implementation NvStickyTestScrollView
@end

@interface StickyTestViewAdapter : NSObject <NvAppleComponentViewAdapter>
@property(nonatomic, strong) NSView *rootView;
@property(nonatomic, assign) uint32_t lastUpdatedNodeId;
@property(nonatomic, assign) uint32_t lastUpdatedSceneEpoch;
@property(nonatomic, assign) size_t lastUpdatedBorderShapeLen;
@end

@implementation StickyTestViewAdapter
- (instancetype)init {
  if ((self = [super init])) {
    _rootView = [[NvStickyFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 300, 200)];
    _rootView.wantsLayer = YES;
  }
  return self;
}
- (NSView *)nvHostRootView { return _rootView; }
- (NSView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  if (node.kind == nv::apple::NodeKind::Scroll) {
    NvStickyTestScrollView *sv = [[NvStickyTestScrollView alloc] initWithFrame:NSMakeRect(0, 0, 300, 200)];
    sv.isRtl = node.style.is_rtl ? YES : NO;
    NSView *doc = [[NvStickyFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 300, 600)];
    doc.wantsLayer = YES;
    sv.documentView = doc;
    return sv;
  }
  NSView *v = [[NvStickyFlippedView alloc] initWithFrame:NSZeroRect];
  v.wantsLayer = YES;
  return v;
}
- (void)nvUpdateNativeView:(NSView *)view forNode:(const nv::apple::NodeView &)node {
  _lastUpdatedNodeId = node.node_id;
  _lastUpdatedSceneEpoch = node.style.scene_epoch;
  _lastUpdatedBorderShapeLen = node.style.border_shape_bytes.size();
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size, false);
  if ([view isKindOfClass:[NvStickyTestScrollView class]]) {
    ((NvStickyTestScrollView *)view).isRtl = node.style.is_rtl ? YES : NO;
  }
}
- (NSView *)nvChildContainerForParentView:(NSView *)parent {
  if ([parent isKindOfClass:[NSScrollView class]]) {
    return ((NSScrollView *)parent).documentView ?: parent;
  }
  return parent;
}
- (BOOL)nvUpdateScrollView:(NSView *)view contentOffset:(CGPoint)offset explicitSeek:(BOOL)explicitSeek {
  (void)explicitSeek;
  if ([view isKindOfClass:[NvStickyTestScrollView class]]) {
    NvStickyTestScrollView *sv = (NvStickyTestScrollView *)view;
    const float maxX = static_cast<float>(std::max<CGFloat>(0.0, sv.documentView.frame.size.width - sv.contentView.bounds.size.width));
    const float physX = nv::host::core_scroll_x_to_native(static_cast<float>(offset.x), maxX, sv.isRtl == YES);
    [sv.contentView scrollToPoint:NSMakePoint(physX, offset.y)];
    return YES;
  }
  return NO;
}
- (void)nvUpdateScrollView:(NSView *)view contentSize:(CGSize)size {
  if ([view isKindOfClass:[NSScrollView class]]) {
    [((NSScrollView *)view).documentView setFrameSize:size];
  }
}
- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  (void)eventName;
  (void)payload;
}
@end

namespace {

int g_failed = 0;
#define CHECK(cond, msg)                                                              \
  do {                                                                                \
    if (!(cond)) {                                                                    \
      std::fprintf(stderr, "FAIL (%s:%d): %s\n", __FILE__, __LINE__, (msg));          \
      ++g_failed;                                                                     \
    }                                                                                 \
  } while (0)

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    StickyTestViewAdapter *adapter = [[StickyTestViewAdapter alloc] init];
    NvAppleResourceProvider noResources = ^NSData *(uint32_t, uint64_t) { return nil; };
    NvAppleSceneReconciler *reconciler = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter resources:noResources];

    nv::host::testing::StickySceneFixture f(8u);
    constexpr uint32_t kRoot = 1u, kScroll = 2u, kSection = 3u, kHeader = 4u, kBody = 5u;
    f.node(kRoot, 0u, {kScroll}, {0.0f, 0.0f, 300.0f, 200.0f});
    f.node(kScroll, kRoot, {kSection}, {0.0f, 0.0f, 300.0f, 200.0f});
    f.set_scroll(kScroll, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
    f.set_visual(kScroll, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
    f.node(kSection, kScroll, {kHeader, kBody}, {0.0f, 0.0f, 300.0f, 400.0f});
    f.node(kHeader, kSection, {}, {0.0f, 0.0f, 300.0f, 40.0f});
    f.set_layout(kHeader, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
    f.set_layout(kHeader, NV_TABLE_LAYOUT_INSET_TOP, nv::host::testing::length_points_word(10.0f));
    f.node(kBody, kSection, {}, {0.0f, 40.0f, 300.0f, 360.0f});

    const NvSceneView view = f.view();
    const auto scene = nv::host::SceneReader::open(&view);
    CHECK(scene.has_value(), "scene opens");
    if (!scene.has_value()) return 1;
    [reconciler syncFromScene:*scene];

    const uint32_t scrollId = nv::host::testing::StickySceneFixture::nid(kScroll);
    const uint32_t sectionId = nv::host::testing::StickySceneFixture::nid(kSection);
    const uint32_t headerId = nv::host::testing::StickySceneFixture::nid(kHeader);
    const uint32_t bodyId = nv::host::testing::StickySceneFixture::nid(kBody);

    NSScrollView *scrollView = (NSScrollView *)[reconciler nativeViewForNodeId:scrollId];
    NSView *sectionView = [reconciler nativeViewForNodeId:sectionId];
    NSView *headerView = [reconciler nativeViewForNodeId:headerId];
    NSView *bodyView = [reconciler nativeViewForNodeId:bodyId];
    CHECK(scrollView != nil && sectionView != nil && headerView != nil && bodyView != nil, "views realized");
    if (scrollView == nil || sectionView == nil || headerView == nil || bodyView == nil) return 1;

    // Header (child 0, sticky Step 8 SC) inside static section promotes into scroll documentView
    // and stacks ABOVE sectionView (which contains normal-flow body).
    CHECK(headerView.superview == scrollView.documentView, "sticky header promotes into scroll documentView past static section");
    NSUInteger hdrIdx = [scrollView.documentView.subviews indexOfObjectIdenticalTo:headerView];
    NSUInteger secIdx = [scrollView.documentView.subviews indexOfObjectIdenticalTo:sectionView];
    CHECK(hdrIdx != NSNotFound && secIdx != NSNotFound && hdrIdx > secIdx,
          "sticky header stacks above normal-flow section");

    // At scroll_y = 0, top:10 engages immediately -> y = 10.
    CHECK(std::abs(headerView.frame.origin.y - 10.0) <= 0.5, "initial sticky top:10 at sy=0");

    // Live scroll to sy = 150 -> header moves to y = 160 without relayout; hitTest hits header!
    [reconciler recordNativeScrollOffset:CGPointMake(0, 150) forNodeId:scrollId];
    [reconciler updateScrollViewportForNodeId:scrollId offset:CGPointMake(0, 150) scene:*scene];
    CHECK(std::abs(headerView.frame.origin.y - 160.0) <= 0.5, "live sticky offset at sy=150");
    NSView *hit = [scrollView.documentView hitTest:NSMakePoint(50, 175)];
    CHECK(hit == headerView, "AppKit hitTest hits painted sticky header over body");

    // Pushed out by containing block bottom at sy = 380 -> cb_max_y = 360 -> y = 360.
    [reconciler recordNativeScrollOffset:CGPointMake(0, 380) forNodeId:scrollId];
    [reconciler updateScrollViewportForNodeId:scrollId offset:CGPointMake(0, 380) scene:*scene];
    CHECK(std::abs(headerView.frame.origin.y - 360.0) <= 0.5, "sticky clamped at containing block bottom");

    // Parent-only dirty frame: shrink kSection height from 400 -> 220 without dirtying kHeader.
    // Reconciler's sticky_index.refresh_all must re-clamp headerView to 220 - 40 = 180!
    f.rects[kSection] = {0.0f, 0.0f, 300.0f, 220.0f};
    f.dirty = {kSection};
    NvSceneView view2 = f.view();
    view2.frame_id = 2u;
    const auto scene2 = nv::host::SceneReader::open(&view2);
    CHECK(scene2.has_value(), "parent-only frame opens");
    if (scene2.has_value()) {
      [reconciler syncFromScene:*scene2];
      CHECK(std::abs(headerView.frame.origin.y - 180.0) <= 0.5, "parent-only dirty frame refreshes sticky clamp");
    }

    // RTL horizontal scroller reconciliation: implicit logical 0, growth (600->800 at const -150),
    // shrink (800->500 at const -150), reversal (-150->-50), and RTL->LTR direction flip.
    StickyTestViewAdapter *rtlAdapter = [[StickyTestViewAdapter alloc] init];
    NvAppleSceneReconciler *rtlRec = [[NvAppleSceneReconciler alloc] initWithAdapter:rtlAdapter resources:noResources];
    nv::host::testing::StickySceneFixture rf(6u);
    rf.node(1u, 0u, {2u}, {0.0f, 0.0f, 200.0f, 100.0f});
    rf.node(2u, 1u, {3u}, {0.0f, 0.0f, 200.0f, 100.0f});
    rf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
    rf.set_layout(2u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
    rf.facts.layout_direction[2u] = NV_LAYOUT_DIR_RTL;
    rf.node(3u, 2u, {}, {-400.0f, 0.0f, 600.0f, 100.0f});
    rf.facts.layout_direction[3u] = NV_LAYOUT_DIR_RTL;

    uint32_t rtlFrame = 1u;
    const auto syncRtl = [&]() -> NSScrollView * {
      NvSceneView v = rf.view();
      v.frame_id = rtlFrame++;
      const auto sc = nv::host::SceneReader::open(&v);
      CHECK(sc.has_value(), "rtl scene opens");
      if (sc.has_value()) [rtlRec syncFromScene:*sc];
      return (NSScrollView *)[rtlRec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
    };

    // 1. Implicit logical 0 -> physX = 400 (content 600, vp 200), child rebased to x = 0.
    NSScrollView *rtlSv = syncRtl();
    NSView *rtlChild = [rtlRec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(3u)];
    CHECK(rtlSv != nil && rtlChild != nil, "rtl views realized");
    if (rtlSv != nil && rtlChild != nil) {
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 400.0) <= 0.5, "rtl implicit 0 -> phys 400");
      CHECK(std::abs(rtlChild.frame.origin.x - 0.0) <= 0.5, "rtl child rebased from -400 to 0");

      // 2. Scroll to logical -150 -> physX = 250.
      rf.scrolls.clear(); rf.add_scroll_offset(2u, -150.0f, 0.0f); rf.dirty = {};
      syncRtl();
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 250.0) <= 0.5, "rtl logical -150 -> phys 250");

      // 3. Growth 600 -> 800 at constant logical -150 -> physX must advance 250 -> 450!
      rf.rects[3u] = {-600.0f, 0.0f, 800.0f, 100.0f}; rf.dirty = {3u};
      syncRtl();
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 450.0) <= 0.5, "rtl growth 600->800 at const -150 -> phys 450");

      // 4. Shrink 800 -> 500 at constant logical -150 -> physX must update 450 -> 150!
      rf.rects[3u] = {-300.0f, 0.0f, 500.0f, 100.0f}; rf.dirty = {3u};
      syncRtl();
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 150.0) <= 0.5, "rtl shrink 800->500 at const -150 -> phys 150");

      // 5. Reversal -150 -> -50 -> physX = 250.
      rf.scrolls.clear(); rf.add_scroll_offset(2u, -50.0f, 0.0f); rf.dirty = {};
      syncRtl();
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 250.0) <= 0.5, "rtl reversal -150->-50 -> phys 250");

      // 6. Direction flip RTL -> LTR at logical 0 -> physX = 0 and child un-rebased to x = 0.
      rf.scrolls.clear();
      rf.set_layout(2u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_LTR);
      rf.facts.layout_direction[2u] = NV_LAYOUT_DIR_LTR;
      rf.facts.layout_direction[3u] = NV_LAYOUT_DIR_LTR;
      rf.rects[3u] = {0.0f, 0.0f, 500.0f, 100.0f}; rf.dirty = {2u, 3u};
      syncRtl();
      CHECK(std::abs(rtlSv.contentView.bounds.origin.x - 0.0) <= 0.5, "rtl->ltr flip resets physX to 0");
      CHECK(std::abs(rtlChild.frame.origin.x - 0.0) <= 0.5, "rtl->ltr child sits at 0");
    }

    // Scroll-cull realization preserves `_adapter.scene` (`scene_epoch`) and `_activeScene`
    // (`border_shape` resource span) on both direct reconciler and `NvAppleComponentHost` scroll.
    const uint32_t f24 = std::bit_cast<uint32_t>(24.0f);
    const uint32_t shapeWords[17] = {
        1u,
        0u, f24, 1u, 0u,
        0u, f24, 1u, 0u,
        0u, f24, 1u, 0u,
        0u, f24, 1u, 0u,
    };
    std::vector<uint8_t> shapeBytes(sizeof(shapeWords));
    std::memcpy(shapeBytes.data(), shapeWords, sizeof(shapeWords));

    {
      StickyTestViewAdapter *cullAdapter = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *cullRec = [[NvAppleSceneReconciler alloc] initWithAdapter:cullAdapter resources:noResources];
      [cullRec setResourceSpanProvider:nv::apple::ResourceSpanProvider{
          [](void *ctx, uint32_t resId, uint64_t kind) -> std::span<const uint8_t> {
            const auto *bytes = static_cast<const std::vector<uint8_t> *>(ctx);
            if (resId == 77u && kind == nv::host::kBoxShapeKind.value) return *bytes;
            return {};
          },
          &shapeBytes}];
      nv::host::testing::StickySceneFixture cf(6u);
      cf.node(1u, 0u, {2u}, {0.0f, 0.0f, 300.0f, 200.0f});
      cf.node(2u, 1u, {3u}, {0.0f, 0.0f, 300.0f, 200.0f});
      cf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
      cf.set_visual(2u, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
      cf.node(3u, 2u, {4u}, {0.0f, 0.0f, 300.0f, 1200.0f});
      cf.node(4u, 3u, {}, {10.0f, 900.0f, 280.0f, 100.0f});
      cf.set_visual(4u, NV_TABLE_VISUAL_BORDER_SHAPE, 77u);
      NvSceneView cv = cf.view();
      cv.scene_epoch = 42u;
      const auto cscene = nv::host::SceneReader::open(&cv);
      CHECK(cscene.has_value(), "scroll-cull scene opens");
      if (cscene.has_value()) {
        const uint32_t cScrollId = nv::host::testing::StickySceneFixture::nid(2u);
        const uint32_t cCardId = nv::host::testing::StickySceneFixture::nid(4u);
        [cullRec syncFromScene:*cscene];
        CHECK([cullRec nativeViewForNodeId:cCardId] == nil, "offscreen card initially culled");
        cullAdapter.lastUpdatedNodeId = 0u;
        cullAdapter.lastUpdatedSceneEpoch = 0u;
        cullAdapter.lastUpdatedBorderShapeLen = 0u;
        [cullRec updateScrollViewportForNodeId:cScrollId offset:CGPointMake(0, 850) scene:*cscene];
        CHECK([cullRec nativeViewForNodeId:cCardId] != nil, "offscreen card realized on scroll");
        CHECK(cullAdapter.lastUpdatedNodeId == cCardId, "reconciler realized card updated");
        CHECK(cullAdapter.lastUpdatedSceneEpoch == 42u, "scroll-cull realization preserves scene_epoch");
        CHECK(cullAdapter.lastUpdatedBorderShapeLen == shapeBytes.size(),
              "scroll-cull realization resolves border_shape resource bytes");
      }
    }

    {
      StickyTestViewAdapter *hostAdapter = [[StickyTestViewAdapter alloc] init];
      NvAppleComponentHost *host = [[NvAppleComponentHost alloc] initWithAdapter:hostAdapter
                                                                     errorDomain:@"nv.test.scrollcull"];
      CHECK(host != nil, "component host created");
      if (host != nil) {
        [host updateSurfaceWidth:300.0f height:200.0f scaleFactor:1.0f];
        constexpr uint32_t kRoot = 1u, kScroll = 2u, kSpacer = 3u, kCard = 4u, kShapeRes = 77u;
        nv::host::Nv02Writer w;
        w.define_resource(kShapeRes, nv::host::kBoxShapeKind, shapeBytes);
        w.create(kRoot);
        w.create(kScroll);
        w.create(kSpacer);
        w.create(kCard);
        w.set_children(kRoot, std::array<uint32_t, 1>{kScroll});
        w.set_children(kScroll, std::array<uint32_t, 2>{kSpacer, kCard});
        w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
        w.set(kRoot, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(200.0f));
        w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
        w.set(kScroll, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(200.0f));
        w.set(kScroll, NV_TABLE_SCROLL_DESC, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
        w.set(kScroll, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
        w.set(kSpacer, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(300.0f));
        w.set(kSpacer, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(900.0f));
        w.set_f32(kSpacer, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
        w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_WIDTH, nv::host::length_points(280.0f));
        w.set(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_HEIGHT, nv::host::length_points(100.0f));
        w.set_f32(kCard, NV_TABLE_LAYOUT_DESC, NV_TABLE_LAYOUT_FLEX_SHRINK, 0.0f);
        w.set(kCard, NV_TABLE_VISUAL_DESC, NV_TABLE_VISUAL_BORDER_SHAPE, kShapeRes);
        const auto frame = w.finish(1u);
        NSData *frameData = [NSData dataWithBytes:frame.data() length:frame.size()];
        CHECK([host submitNv02Frame:frameData], "host NV02 scroll-cull frame submitted");
        CHECK([host nativeViewForNodeId:kCard] == nil, "host offscreen card initially culled");
        hostAdapter.lastUpdatedNodeId = 0u;
        hostAdapter.lastUpdatedSceneEpoch = 0u;
        hostAdapter.lastUpdatedBorderShapeLen = 0u;
        [host dispatchScrollOnNodeId:kScroll x:0.0f y:850.0f contentWidth:300.0f contentHeight:1000.0f];
        CHECK([host nativeViewForNodeId:kCard] != nil, "host offscreen card realized on dispatchScroll");
        CHECK(hostAdapter.lastUpdatedNodeId == kCard, "host realized card updated");
        __block uint32_t expectedEpoch = UINT32_MAX;
        [host withSceneReader:^(const nv::host::SceneReader &sr) { expectedEpoch = sr.scene_epoch(); }];
        CHECK(hostAdapter.lastUpdatedSceneEpoch == expectedEpoch, "host scroll-cull realization preserves scene_epoch");
        CHECK(hostAdapter.lastUpdatedBorderShapeLen == shapeBytes.size(),
              "host scroll-cull realization resolves border_shape via scoped _activeScene");
        [host teardownSession];
      }
    }

    // CSS 2.1 Appendix E stacking parity tests on Apple (`NvAppleSceneReconciler`):
    // 1. Myrodex card pattern: `stage` (z_index=4) inside `position: relative` wrapper inside `grid`
    //    inside `scroll` promotes to scroll container and paints + hitTests ABOVE later sibling card (z=0).
    {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture zf(10u);
      zf.node(1u, 0u, {2u}, {0, 0, 300, 200});
      zf.node(2u, 1u, {3u}, {0, 0, 300, 200});
      zf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
      zf.set_visual(2u, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
      zf.node(3u, 2u, {4u, 6u}, {0, 0, 300, 400});
      zf.set_layout(3u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_GRID);
      zf.node(4u, 3u, {5u}, {0, 0, 150, 100});
      zf.set_layout(4u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      zf.node(5u, 4u, {}, {100, 10, 120, 80});  // overlaps Card2 at x=[150..220]
      zf.set_layout(5u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      zf.set_visual(5u, NV_TABLE_VISUAL_Z_INDEX, 4u);
      zf.node(6u, 3u, {}, {150, 0, 150, 100});
      zf.set_layout(6u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      const NvSceneView v = zf.view();
      const auto sc = nv::host::SceneReader::open(&v);
      CHECK(sc.has_value(), "myrodex card scene opens");
      if (sc.has_value()) {
        [rec syncFromScene:*sc];
        NSScrollView *sv = (NSScrollView *)[rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
        NSView *stage = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(5u)];
        NSView *card2 = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(6u)];
        CHECK(sv != nil && stage != nil && card2 != nil, "myrodex views realized");
        if (sv != nil && stage != nil && card2 != nil) {
          CHECK(stage.superview == sv.documentView, "stage promoted into scroll documentView");
          CHECK(stage.layer.zPosition == 0.0 && card2.layer.zPosition == 0.0, "managed views stay at zPosition 0");
          const NSUInteger si = [sv.documentView.subviews indexOfObjectIdenticalTo:stage];
          const NSUInteger c2i = [sv.documentView.subviews indexOfObjectIdenticalTo:card2];
          CHECK(si != NSNotFound && c2i != NSNotFound && si > c2i, "stage stacks above later sibling card2");
          CHECK([sv.documentView hitTest:NSMakePoint(180, 40)] == stage, "hitTest hits promoted stage over card2");
        }
      }
    }

    // 2. `layer.zPosition == 0.0` across z_index = -5, 0, 4, 50000 (no chrome collision; exact subview & hitTest order).
    {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture zf(8u);
      zf.node(1u, 0u, {2u, 3u, 4u, 5u}, {0, 0, 200, 200});
      zf.node(2u, 1u, {}, {10, 10, 80, 80});
      zf.set_visual(2u, NV_TABLE_VISUAL_Z_INDEX, 50000u);
      zf.set_visual(2u, NV_TABLE_VISUAL_OUTLINE_COLOR, 0xFF0000FFu);
      zf.visual.set_f32(2u, NV_TABLE_VISUAL_OUTLINE_WIDTH, 2.0f);
      zf.node(3u, 1u, {}, {10, 10, 80, 80});
      zf.set_visual(3u, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(static_cast<int32_t>(-5)));
      zf.node(4u, 1u, {}, {10, 10, 80, 80});
      zf.set_visual(4u, NV_TABLE_VISUAL_Z_INDEX, 4u);
      zf.node(5u, 1u, {}, {10, 10, 80, 80});
      const NvSceneView v = zf.view();
      const auto sc = nv::host::SceneReader::open(&v);
      CHECK(sc.has_value(), "zPosition-0 scene opens");
      if (sc.has_value()) {
        [rec syncFromScene:*sc];
        NSView *v50k = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
        NSView *vNeg = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(3u)];
        NSView *v4 = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(4u)];
        NSView *v0 = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(5u)];
        CHECK(v50k.layer.zPosition == 0.0 && vNeg.layer.zPosition == 0.0 && v4.layer.zPosition == 0.0 && v0.layer.zPosition == 0.0,
              "all managed views keep CALayer.zPosition == 0.0");
        CALayer *outlineLayer = nil;
        for (CALayer *sl in v50k.layer.sublayers) {
          if ([sl.name isEqualToString:@"nv.outline"]) outlineLayer = sl;
        }
        CHECK(outlineLayer != nil && outlineLayer.superlayer == v50k.layer && outlineLayer.zPosition == 10000.0,
              "outline sublayer stays attached to v50k.layer above managed zPosition 0.0");
        NSArray<NSView *> *subs = rec.contentContainerView.subviews;
        const NSUInteger iNeg = [subs indexOfObjectIdenticalTo:vNeg], i0 = [subs indexOfObjectIdenticalTo:v0],
                         i4 = [subs indexOfObjectIdenticalTo:v4], i50k = [subs indexOfObjectIdenticalTo:v50k];
        CHECK(iNeg < i0 && i0 < i4 && i4 < i50k, "subviews ordered strictly [-5, 0, 4, 50000]");
        CHECK([rec.contentContainerView hitTest:NSMakePoint(40, 40)] == v50k, "hitTest hits z=50000 view");
      }
    }

    // 3. `position: static` + `z_index(10)` ignored inside `display: block`, honored inside `display: flex`.
    {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture zf(10u);
      zf.node(1u, 0u, {2u, 5u}, {0, 0, 200, 200});
      zf.node(2u, 1u, {3u, 4u}, {0, 0, 100, 100});
      zf.set_layout(2u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
      zf.node(3u, 2u, {}, {0, 0, 80, 80});
      zf.set_visual(3u, NV_TABLE_VISUAL_Z_INDEX, 10u);
      zf.node(4u, 2u, {}, {0, 0, 80, 80});
      zf.node(5u, 1u, {6u, 7u}, {100, 0, 100, 100});
      zf.set_layout(5u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
      zf.node(6u, 5u, {}, {100, 0, 80, 80});
      zf.set_visual(6u, NV_TABLE_VISUAL_Z_INDEX, 10u);
      zf.node(7u, 5u, {}, {100, 0, 80, 80});
      const NvSceneView v = zf.view();
      const auto sc = nv::host::SceneReader::open(&v);
      CHECK(sc.has_value(), "z_applies scene opens");
      if (sc.has_value()) {
        [rec syncFromScene:*sc];
        NSView *blk = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
        NSView *bZ = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(3u)];
        NSView *bL = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(4u)];
        NSView *flx = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(5u)];
        NSView *fZ = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(6u)];
        NSView *fL = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(7u)];
        CHECK([blk.subviews indexOfObjectIdenticalTo:bL] > [blk.subviews indexOfObjectIdenticalTo:bZ],
              "block: static z_index(10) ignored so later static paints above");
        CHECK([flx.subviews indexOfObjectIdenticalTo:fZ] > [flx.subviews indexOfObjectIdenticalTo:fL],
              "flex: static z_index(10) applies so flex item paints above");
      }
    }

    // 4. Step 8 (`position: relative`, `transform`, `opacity < 1`, z=0) paints above later static sibling
    //    both as direct siblings and promoted across a static wrapper!
    {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture zf(12u);
      zf.node(1u, 0u, {2u, 7u}, {0, 0, 200, 200});
      // Direct siblings inside isolated SC (2): Rel(3), Transform(4), Opacity(5), StaticLater(6)
      zf.node(2u, 1u, {3u, 4u, 5u, 6u}, {0, 0, 100, 100});
      zf.set_visual(2u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
      zf.node(3u, 2u, {}, {0, 0, 80, 80}); zf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      zf.node(4u, 2u, {}, {0, 0, 80, 80}); zf.set_transform_f32(4u, NV_TABLE_TRANSFORM_TRANSLATE_X, 1.0f);
      zf.node(5u, 2u, {}, {0, 0, 80, 80}); zf.visual.set_f32(5u, NV_TABLE_VISUAL_OPACITY, 0.5f); zf.mark_table(5u, zf.visual.slot);
      zf.node(6u, 2u, {}, {0, 0, 80, 80});
      // Across static wrapper inside isolated SC (7): StaticWrap(8) -> RelChild(9), StaticLater(10)
      zf.node(7u, 1u, {8u, 10u}, {100, 0, 100, 100});
      zf.set_visual(7u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
      zf.node(8u, 7u, {9u}, {100, 0, 80, 80});
      zf.node(9u, 8u, {}, {100, 0, 80, 80}); zf.set_layout(9u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      zf.node(10u, 7u, {}, {100, 0, 80, 80});
      const NvSceneView v = zf.view();
      const auto sc = nv::host::SceneReader::open(&v);
      CHECK(sc.has_value(), "step8 scene opens");
      if (sc.has_value()) {
        [rec syncFromScene:*sc];
        NSView *sc1 = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
        NSView *r = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(3u)];
        NSView *t = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(4u)];
        NSView *o = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(5u)];
        NSView *s = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(6u)];
        CHECK([sc1.subviews indexOfObjectIdenticalTo:s] < [sc1.subviews indexOfObjectIdenticalTo:r] &&
              [sc1.subviews indexOfObjectIdenticalTo:r] < [sc1.subviews indexOfObjectIdenticalTo:t] &&
              [sc1.subviews indexOfObjectIdenticalTo:t] < [sc1.subviews indexOfObjectIdenticalTo:o],
              "Step 8 direct siblings stack above later static in DOM order");
        NSView *sc2 = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(7u)];
        NSView *rc = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(9u)];
        NSView *sl = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(10u)];
        CHECK(rc.superview == sc2, "Step 8 child promotes past static wrapper into enclosing SC");
        CHECK([sc2.subviews indexOfObjectIdenticalTo:rc] > [sc2.subviews indexOfObjectIdenticalTo:sl],
              "promoted Step 8 child stacks above later static sibling");
        CHECK([rec.contentContainerView hitTest:NSMakePoint(140, 40)] == rc, "hitTest hits promoted Step 8 child over later static");
      }
    }

    // 5. Scroll-cull realization (`updateScrollViewportForNodeId:` AND `finish_sync`'s `reconcile_all_scroll_bands`)
    //    immediately promotes scrolled-in `z_index != 0` views into the scroll container!
    for (int mode = 0; mode < 2; ++mode) {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture sf(10u);
      sf.node(1u, 0u, {2u}, {0, 0, 300, 200});
      sf.node(2u, 1u, {3u}, {0, 0, 300, 200});
      sf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
      sf.set_visual(2u, NV_TABLE_VISUAL_OVERFLOW_Y, NV_OVERFLOW_SCROLL);
      sf.node(3u, 2u, {4u, 6u}, {0, 0, 300, 1200});
      sf.node(4u, 3u, {5u}, {0, 900, 150, 100});
      sf.set_layout(4u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      sf.node(5u, 4u, {}, {100, 910, 120, 80});
      sf.set_layout(5u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      sf.set_visual(5u, NV_TABLE_VISUAL_Z_INDEX, 4u);
      sf.node(6u, 3u, {}, {150, 900, 150, 100});
      sf.set_layout(6u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      const NvSceneView v1 = sf.view();
      const auto s1 = nv::host::SceneReader::open(&v1);
      CHECK(s1.has_value(), "scroll-cull promotion scene opens");
      if (s1.has_value()) {
        const uint32_t scrollId = nv::host::testing::StickySceneFixture::nid(2u);
        const uint32_t stageId = nv::host::testing::StickySceneFixture::nid(5u);
        const uint32_t card2Id = nv::host::testing::StickySceneFixture::nid(6u);
        [rec syncFromScene:*s1];
        CHECK([rec nativeViewForNodeId:stageId] == nil, "offscreen z_index stage initially culled");
        if (mode == 0) {
          [rec updateScrollViewportForNodeId:scrollId offset:CGPointMake(0, 850) scene:*s1];
        } else {
          sf.add_scroll_offset(2u, 0.0f, 850.0f);
          sf.dirty.clear();
          NvSceneView v2 = sf.view();
          v2.frame_id = 2u;
          const auto s2 = nv::host::SceneReader::open(&v2);
          CHECK(s2.has_value(), "scroll-cull frame 2 opens");
          if (s2.has_value()) [rec syncFromScene:*s2];
        }
        NSScrollView *sv = (NSScrollView *)[rec nativeViewForNodeId:scrollId];
        NSView *stage = [rec nativeViewForNodeId:stageId];
        NSView *card2 = [rec nativeViewForNodeId:card2Id];
        CHECK(stage != nil && card2 != nil && stage.superview == sv.documentView,
              mode == 0 ? "updateScrollViewport immediately promotes scrolled-in z_index view"
                        : "finish_sync reconcile_all_scroll_bands immediately promotes scrolled-in z_index view");
        if (stage != nil && card2 != nil) {
          CHECK([sv.documentView.subviews indexOfObjectIdenticalTo:stage] >
                [sv.documentView.subviews indexOfObjectIdenticalTo:card2],
                "scrolled-in promoted stage stacks above sibling card2");
          CHECK([sv.documentView hitTest:NSMakePoint(180, 940)] == stage,
                "scrolled-in promoted stage wins hitTest over sibling card2");
        }
      }
    }

    // 6. Negative `z_index` promotes into SC behind non-SC siblings (and above SC background).
    // 7. Dynamic `z_index` / ancestor-clip transitions promote and un-promote cleanly.
    // 8. Flex/Grid CSS `order` tie-breaking with promoted and direct views.
    {
      StickyTestViewAdapter *a = [[StickyTestViewAdapter alloc] init];
      NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:a resources:noResources];
      nv::host::testing::StickySceneFixture df(16u);
      df.node(1u, 0u, {2u, 6u, 8u}, {0, 0, 300, 300});
      // (6) Neg z_index inside SC(2): Wrap(3) -> Neg(4, z=-2), Sib(5, z=0)
      df.node(2u, 1u, {3u, 5u}, {0, 0, 100, 100});
      df.set_visual(2u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
      df.node(3u, 2u, {4u}, {0, 0, 80, 80});
      df.node(4u, 3u, {}, {0, 0, 80, 80});
      df.set_layout(4u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      df.set_visual(4u, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(static_cast<int32_t>(-2)));
      df.node(5u, 2u, {}, {0, 0, 80, 80});
      // (7) Dynamic clip & z transition: DynWrap(6, block) -> DynChild(7, relative, z=5)
      df.node(6u, 1u, {7u}, {100, 0, 80, 80});
      df.set_layout(6u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
      df.node(7u, 6u, {}, {110, 10, 50, 50});
      df.set_layout(7u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
      df.set_visual(7u, NV_TABLE_VISUAL_Z_INDEX, 5u);
      // (8) Flex CSS `order` tie-breaking with promoted badges: FlexSC(8, isolate, flex) ->
      //     [CellA(9, order=2)->BadgeA(10, z=1), CellB(11, order=1)->BadgeB(12, z=1), DirectA(13, order=2), DirectB(14, order=1)]
      df.node(8u, 1u, {9u, 11u, 13u, 14u}, {0, 120, 200, 100});
      df.set_layout(8u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
      df.set_visual(8u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
      df.node(9u, 8u, {10u}, {0, 120, 80, 80}); df.set_layout(9u, NV_TABLE_LAYOUT_ORDER, 2u);
      df.node(10u, 9u, {}, {0, 120, 80, 80}); df.set_visual(10u, NV_TABLE_VISUAL_Z_INDEX, 1u);
      df.node(11u, 8u, {12u}, {0, 120, 80, 80}); df.set_layout(11u, NV_TABLE_LAYOUT_ORDER, 1u);
      df.node(12u, 11u, {}, {0, 120, 80, 80}); df.set_visual(12u, NV_TABLE_VISUAL_Z_INDEX, 1u);
      df.node(13u, 8u, {}, {100, 120, 60, 60}); df.set_layout(13u, NV_TABLE_LAYOUT_ORDER, 2u);
      df.node(14u, 8u, {}, {100, 120, 60, 60}); df.set_layout(14u, NV_TABLE_LAYOUT_ORDER, 1u);

      uint32_t fid = 1u;
      const auto syncDf = [&]() {
        NvSceneView v = df.view(); v.frame_id = fid++;
        const auto sc = nv::host::SceneReader::open(&v);
        CHECK(sc.has_value(), "combined z/clip/order scene opens");
        if (sc.has_value()) [rec syncFromScene:*sc];
      };
      syncDf();

      NSView *scNeg = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(2u)];
      NSView *vNeg = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(4u)];
      NSView *vSib = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(5u)];
      CHECK(vNeg.superview == scNeg, "negative z_index promotes into enclosing SC");
      CHECK([scNeg.subviews indexOfObjectIdenticalTo:vNeg] < [scNeg.subviews indexOfObjectIdenticalTo:vSib],
            "negative z_index sits behind normal sibling in SC");
      CHECK([scNeg hitTest:NSMakePoint(40, 40)] == vSib, "normal sibling wins hitTest over negative z_index");

      NSView *dynWrap = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(6u)];
      NSView *dynChild = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(7u)];
      CHECK(dynChild.superview == rec.contentContainerView && std::abs(dynChild.frame.origin.x - 110.0) <= 0.5,
            "dynChild initially promoted to root content with host-relative frame");

      // Clip on ancestor -> un-promotes back to dynWrap with local frame (10, 10)
      df.set_visual(6u, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
      df.dirty = {6u}; syncDf();
      CHECK(dynChild.superview == dynWrap && std::abs(dynChild.frame.origin.x - 10.0) <= 0.5,
            "ancestor overflow:hidden un-promotes dynChild back into dynWrap");

      // Remove clip -> re-promotes to root content
      df.set_visual(6u, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_VISIBLE);
      df.dirty = {6u}; syncDf();
      CHECK(dynChild.superview == rec.contentContainerView && std::abs(dynChild.frame.origin.x - 110.0) <= 0.5,
            "removing ancestor clip re-promotes dynChild");

      // Reset child to static z=0 inside block -> un-promotes cleanly
      df.set_layout(7u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STATIC);
      df.set_visual(7u, NV_TABLE_VISUAL_Z_INDEX, 0u);
      df.dirty = {7u}; syncDf();
      CHECK(dynChild.superview == dynWrap && std::abs(dynChild.frame.origin.x - 10.0) <= 0.5,
            "resetting to static in block un-promotes dynChild cleanly");

      // Flex CSS `order` tie-breaking (promoted badges & direct siblings)
      NSView *flexSc = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(8u)];
      NSView *badgeA = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(10u)];
      NSView *badgeB = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(12u)];
      NSView *directA = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(13u)];
      NSView *directB = [rec nativeViewForNodeId:nv::host::testing::StickySceneFixture::nid(14u)];
      CHECK(badgeA.superview == flexSc && badgeB.superview == flexSc, "both badges promoted to flex SC");
      CHECK([flexSc.subviews indexOfObjectIdenticalTo:badgeA] > [flexSc.subviews indexOfObjectIdenticalTo:badgeB],
            "promoted badge with CSS order=2 stacks above promoted badge with order=1");
      CHECK([rec.contentContainerView hitTest:NSMakePoint(40, 160)] == badgeA, "hitTest hits order=2 promoted badge over order=1");
      CHECK([flexSc.subviews indexOfObjectIdenticalTo:directA] > [flexSc.subviews indexOfObjectIdenticalTo:directB],
            "direct flex child with CSS order=2 stacks above direct flex child with order=1");
    }
  }
  return g_failed ? 1 : 0;
}

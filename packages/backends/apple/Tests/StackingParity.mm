// macOS AppKit comprehensive TDD suite for CSS 2.1 Appendix E stacking parity, Core Animation
// chrome layer zPosition ordering, sibling chrome repositioning, plugin SC hosting, RTL scroll
// rebasing, logical hidden ancestors, compositor-animation SC, and scroll-cull invalidation.
#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/paint_host_view.h>
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/scroll_cull.h>
#import <nv/apple/support.h>
#import <nv/apple/top_layer.h>

#include <nv/host/stacking.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <cmath>
#include <cstdint>
#include <cstdio>
#include <memory>
#include <string>
#include <unordered_set>
#include <vector>

@interface NvParityFlippedView : NvAppleContainerView
@end
@implementation NvParityFlippedView
- (BOOL)isFlipped { return YES; }
@end

@interface NvParityScrollView : NSScrollView
@property(nonatomic, assign) BOOL isRtl;
@end
@implementation NvParityScrollView
@end

@interface NvParityAdapter : NSObject <NvAppleComponentViewAdapter>
@property(nonatomic, strong) NSView *rootView;
@end

@implementation NvParityAdapter
- (instancetype)init {
  if ((self = [super init])) {
    _rootView = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 320, 240)];
    _rootView.wantsLayer = YES;
  }
  return self;
}
- (NSView *)nvHostRootView { return _rootView; }
- (NSView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  if (node.kind == nv::apple::NodeKind::Scroll) {
    NvParityScrollView *sv = [[NvParityScrollView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
    sv.isRtl = node.style.is_rtl ? YES : NO;
    NSView *doc = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 200, 120)];
    doc.wantsLayer = YES;
    sv.documentView = doc;
    return sv;
  }
  NvParityFlippedView *v = [[NvParityFlippedView alloc] initWithFrame:NSZeroRect];
  v.wantsLayer = YES;
  return v;
}
- (void)nvUpdateNativeView:(NSView *)view forNode:(const nv::apple::NodeView &)node {
  view.hidden = node.style.display_none ? YES : NO;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)view).nvVisibilityHidden = !node.style.visible;
  }
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size, false);
  nv::apple::apply_node_accessibility(view, node.kind, node.semantics);
  if ([view isKindOfClass:[NvParityScrollView class]]) {
    ((NvParityScrollView *)view).isRtl = node.style.is_rtl ? YES : NO;
  }
}
- (NSView *)nvChildContainerForParentView:(NSView *)parent {
  return [parent isKindOfClass:[NSScrollView class]] ? (((NSScrollView *)parent).documentView ?: parent) : parent;
}
- (BOOL)nvUpdateScrollView:(NSView *)view contentOffset:(CGPoint)offset explicitSeek:(BOOL)explicitSeek {
  (void)explicitSeek;
  if ([view isKindOfClass:[NvParityScrollView class]]) {
    NvParityScrollView *sv = (NvParityScrollView *)view;
    const float maxX = static_cast<float>(std::max<CGFloat>(0.0, sv.documentView.frame.size.width - sv.contentView.bounds.size.width));
    const float physX = nv::host::core_scroll_x_to_native(static_cast<float>(offset.x), maxX, sv.isRtl == YES);
    [sv.contentView scrollToPoint:NSMakePoint(physX, offset.y)];
    return YES;
  }
  return NO;
}
- (void)nvUpdateScrollView:(NSView *)view contentSize:(CGSize)size {
  if ([view isKindOfClass:[NSScrollView class]]) [((NSScrollView *)view).documentView setFrameSize:size];
}
- (void)nvEmitEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  (void)eventName; (void)payload;
}
@end

namespace {

using nv::host::testing::DenseTableBuf;
using nv::host::testing::StickySceneFixture;

int g_failed = 0;
#define CHECK(cond, msg)                                                     \
  do {                                                                       \
    if (!(cond)) {                                                           \
      std::fprintf(stderr, "FAIL (%s:%d): %s\n", __FILE__, __LINE__, (msg)); \
      ++g_failed;                                                            \
    }                                                                        \
  } while (0)

void clear_opt_field(DenseTableBuf &buf, uint32_t idx, NvFieldSpec f) {
  uint32_t wb = 0u, vw = 0u;
  (void)nv_field_opt_encode(f, 0, 0u, &wb, &vw);
  const uint32_t mask = f.bits >= 32u ? ~uint32_t{0} : ((uint32_t{1} << f.bits) - 1u);
  uint32_t *row = buf.words.data() + static_cast<size_t>(idx) * buf.desc.words;
  row[f.word] = (row[f.word] & ~(mask << f.shift)) | ((wb & mask) << f.shift);
  if (f.opt == NV_OPT_WIDE_BIT) row[f.val_word] = vw;
}

class MockGlassPlugin final : public nv::apple::NativeViewComponent {
 public:
  uint64_t table_key() const noexcept override { return nv::host::kGlassStackingTableKey.value; }
  void bind(const nv::host::SceneReader &) noexcept override {}
  NvPlatformView *create_view(const nv::apple::TablePluginContext &) override {
    NvParityFlippedView *outer = [[NvParityFlippedView alloc] initWithFrame:NSZeroRect];
    outer.wantsLayer = YES;
    NvParityFlippedView *inner = [[NvParityFlippedView alloc] initWithFrame:NSZeroRect];
    inner.wantsLayer = YES;
    [outer addSubview:inner];
    return outer;
  }
  void update_view(NvPlatformView *view, const nv::apple::TablePluginContext &) override {
    if (view.subviews.count > 0u) view.subviews[0].frame = view.bounds;
  }
  void destroy_view(NvPlatformView *, uint32_t) override {}
  NvPlatformView *child_container(NvPlatformView *view) const override {
    return view.subviews.count > 0u ? view.subviews[0] : nil;
  }
};

class MockBeforeBordersPaintPlugin final : public nv::apple::PaintComponent {
 public:
  static constexpr uint64_t kKey = nv::host::Key64::of("nv.test.paint_box").value;
  uint64_t table_key() const noexcept override { return kKey; }
  void bind(const nv::host::SceneReader &) noexcept override {}
  nv::apple::PaintPhase phase() const noexcept override { return nv::apple::PaintPhase::BeforeBorders; }
  void prepare_batch(const nv::host::SceneReader &, const nv::host::SceneTables &, const nv::host::TableReader &,
                     std::span<const uint32_t>, std::span<const uint32_t>, std::span<const uint32_t>,
                     nv::host::ResourceBinder &, NvAppleResourceProvider, NvAppleInvalidateNode, bool) override {}
  void paint(const nv::apple::PaintContext &) const noexcept override {}
};

int g_live_calls = 0;
std::string g_last_live;
void live_obs(const char *msg, bool) {
  ++g_live_calls;
  g_last_live = msg != nullptr ? msg : "";
}

void test_chrome_layer_zpositions_and_sibling_delegate() {
  NSView *parent = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  parent.wantsLayer = YES;
  NSView *box = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(20, 20, 100, 100)];
  box.wantsLayer = YES;
  [parent addSubview:box];

  // Test 1: Non-clipping box with backdropFilter, gradient paintHostLayer, customBorders, focusRing, outline.
  nv::apple::NodeStyle st{};
  st.visible = true;
  st.opacity = 1.0f;
  st.background_gradient = nv::host::BackgroundFill{
      .kind = nv::host::BackgroundFill::Kind::Linear,
      .angle_deg = 90.0f,
      .stops = {{0.0f, 0xFF0000FFu}, {1.0f, 0xFFFF0000u}},
  };
  st.resolved_borders.sides[0] = {4.0f, 0xFF00FF00u, NV_BORDER_STYLE_DASHED};
  st.resolved_borders.sides[1] = {2.0f, 0xFF00FF00u, NV_BORDER_STYLE_SOLID};
  st.resolved_borders.sides[2] = {2.0f, 0xFF00FF00u, NV_BORDER_STYLE_SOLID};
  st.resolved_borders.sides[3] = {2.0f, 0xFF00FF00u, NV_BORDER_STYLE_SOLID};
  st.resolved_borders.ring = {2.0f, 0xFF00FFFFu, 2.0f, 0xFFFFFFFFu, false};
  st.outline_rgba = 0xFFFF00FFu;
  st.outline_width = 2.0f;
  st.outline_offset = 4.0f;
  st.backdrop_filter.count = 1u;
  st.backdrop_filter.items[0].kind = NV_FILTER_STAGE_BLUR;
  st.backdrop_filter.items[0].f[0] = 4.0f;

  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 100), false);
  bool foundBackdrop = false, foundPaint = false, foundCustomBorders = false, foundRing = false, foundOutline = false;
  for (CALayer *sl in box.layer.sublayers) {
    if (sl.zPosition == -3.0) foundBackdrop = true;
    else if (sl.zPosition == -2.0 && [sl isKindOfClass:[CAGradientLayer class]]) foundPaint = true;
    else if (sl.zPosition == -1.0) foundCustomBorders = true;
    else if ([sl.name isEqualToString:@"nv.ring"] && sl.zPosition == 9999.0) foundRing = true;
    else if ([sl.name isEqualToString:@"nv.outline"] && sl.zPosition == 10000.0) foundOutline = true;
  }
  CHECK(foundBackdrop, "backdropLayer uses zPosition -3.0");
  CHECK(foundPaint, "paintHostLayer uses zPosition -2.0 (above backdropLayer, below customBorders)");
  CHECK(foundCustomBorders, "customBorders uses zPosition -1.0 (above paintHostLayer, below managed children 0.0)");
  CHECK(foundRing, "focusRing stays above managed children at zPosition 9999.0");
  CHECK(foundOutline, "outline stays above focusRing at zPosition 10000.0");

  // Test 2: Clipping box creates sibling focusRing + outline; AppKit layoutSublayersOfLayer repositions them right above box.
  st.clips_children = true;
  nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 100), false);
  NSView *sibAbove = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(20, 20, 100, 100)];
  sibAbove.wantsLayer = YES;
  [parent addSubview:sibAbove];
  [parent.layer addSublayer:box.layer];
  [parent.layer addSublayer:sibAbove.layer];
  CALayer *sibRing = nil, *sibOutline = nil;
  for (CALayer *sl in parent.layer.sublayers) {
    if ([sl.name isEqualToString:@"nv.ring.sibling"]) sibRing = sl;
    if ([sl.name isEqualToString:@"nv.outline.sibling"]) sibOutline = sl;
  }
  CHECK(sibRing != nil && sibOutline != nil, "clipping box hosts sibling ring & outline in parent layer");
  if (sibRing != nil && sibOutline != nil) {
    // Strand ring & outline above sibAbove (as AppKit does during deferred backing-layer reparent), then trigger delegate layout.
    [sibRing removeFromSuperlayer]; [parent.layer addSublayer:sibRing];
    [sibOutline removeFromSuperlayer]; [parent.layer addSublayer:sibOutline];
    [sibRing.delegate layoutSublayersOfLayer:sibRing];
    [sibOutline.delegate layoutSublayersOfLayer:sibOutline];
    NSArray<CALayer *> *subs = parent.layer.sublayers;
    const NSUInteger bi = [subs indexOfObjectIdenticalTo:box.layer];
    const NSUInteger ri = [subs indexOfObjectIdenticalTo:sibRing];
    const NSUInteger oi = [subs indexOfObjectIdenticalTo:sibOutline];
    const NSUInteger si = [subs indexOfObjectIdenticalTo:sibAbove.layer];
    CHECK(bi + 1u == ri && ri + 1u == oi && oi < si,
          "layoutSublayersOfLayer repositions sibling ring and outline directly above owner and below later siblings");

    // Removing paintHostLayer must keep paintOwner alive while sibling ring/outline remain delegated (High #6).
    st.background_gradient.reset();
    nv::apple::apply_common_layer_style(box.layer, st, CGSizeMake(100, 100), false);
    [sibRing removeFromSuperlayer]; [parent.layer addSublayer:sibRing];
    [sibOutline removeFromSuperlayer]; [parent.layer addSublayer:sibOutline];
    [sibRing.delegate layoutSublayersOfLayer:sibRing];
    [sibOutline.delegate layoutSublayersOfLayer:sibOutline];
    NSArray<CALayer *> *subs2 = parent.layer.sublayers;
    const NSUInteger bi2 = [subs2 indexOfObjectIdenticalTo:box.layer];
    const NSUInteger ri2 = [subs2 indexOfObjectIdenticalTo:sibRing];
    const NSUInteger oi2 = [subs2 indexOfObjectIdenticalTo:sibOutline];
    const NSUInteger si2 = [subs2 indexOfObjectIdenticalTo:sibAbove.layer];
    CHECK(bi2 + 1u == ri2 && ri2 + 1u == oi2 && oi2 < si2,
          "removePaint preserves paintOwner while sibling ring/outline remain attached");

    box.layer.doubleSided = NO;
    CATransform3D subT = CATransform3DIdentity;
    subT.m34 = -1.0 / 500.0;
    box.layer.sublayerTransform = subT;
    nv::apple::sync_outline_layer_host(box.layer);
    CHECK(!sibRing.doubleSided && CATransform3DEqualToTransform(sibRing.sublayerTransform, subT),
          "sibling focusRing mirrors doubleSided and sublayerTransform via mirror_layer_geometry");
  }
  // detach_view keeps sibling chrome from leaking in parent.layer when culled.
  nv::apple::detach_view(box);
  bool leaked = false;
  for (CALayer *sl in parent.layer.sublayers) {
    if ([sl.name isEqualToString:@"nv.ring.sibling"] || [sl.name isEqualToString:@"nv.outline.sibling"]) leaked = true;
  }
  CHECK(!leaked, "detach_view removes sibling focusRing and outline from previous parent layer");

  // Defect 3: adding sibling paintHostLayer on a box whose paintOwner is already held by sibling outline
  // must still attach paint.delegate = state, and drop_outline must preserve paintOwner for paintHostLayer.
  NSView *box2 = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(10, 10, 80, 80)];
  box2.wantsLayer = YES;
  [parent addSubview:box2];
  [parent.layer addSublayer:box2.layer];
  nv::apple::NodeStyle st2{};
  st2.visible = true; st2.opacity = 1.0f; st2.clips_children = true;
  st2.outline_rgba = 0xFF0000FFu; st2.outline_width = 2.0f; st2.outline_offset = 2.0f;
  nv::apple::apply_common_layer_style(box2.layer, st2, CGSizeMake(80, 80), false);
  CALayer *sibOutline2 = nil;
  for (CALayer *sl in parent.layer.sublayers) {
    if ([sl.name isEqualToString:@"nv.outline.sibling"]) sibOutline2 = sl;
  }
  CHECK(sibOutline2 != nil && sibOutline2.delegate != nil, "box2 installs sibling outline with delegate");
  st2.box_shadows = {nv::host::BoxShadow{0.0f, 4.0f, 8.0f, 2.0f, 0x80000000u, false}};
  nv::apple::apply_common_layer_style(box2.layer, st2, CGSizeMake(80, 80), false);
  CALayer *paintHost2 = nil;
  for (CALayer *sl in parent.layer.sublayers) {
    if (sl != box2.layer && sl != sibOutline2 && sl.delegate == sibOutline2.delegate) paintHost2 = sl;
  }
  CHECK(paintHost2 != nil, "sibling paintHostLayer receives state delegate even when paintOwner was already set");
  if (paintHost2 != nil) {
    [paintHost2 removeFromSuperlayer]; [parent.layer addSublayer:paintHost2];
    [paintHost2.delegate layoutSublayersOfLayer:paintHost2];
    NSArray<CALayer *> *s1 = parent.layer.sublayers;
    CHECK([s1 indexOfObjectIdenticalTo:paintHost2] < [s1 indexOfObjectIdenticalTo:box2.layer],
          "layoutSublayersOfLayer orders newly attached sibling paintHostLayer below owner");
    // Clearing outline hits drop_outline and must keep paintOwner alive while paintHost2 remains delegated.
    st2.outline_width = 0.0f;
    nv::apple::apply_common_layer_style(box2.layer, st2, CGSizeMake(80, 80), false);
    CHECK(sibOutline2.delegate == nil, "drop_outline detaches outline delegate");
    [paintHost2 removeFromSuperlayer]; [parent.layer addSublayer:paintHost2];
    [paintHost2.delegate layoutSublayersOfLayer:paintHost2];
    NSArray<CALayer *> *s2 = parent.layer.sublayers;
    CHECK([s2 indexOfObjectIdenticalTo:paintHost2] < [s2 indexOfObjectIdenticalTo:box2.layer],
          "drop_outline preserves paintOwner while sibling paintHostLayer remains attached");
  }
  nv::apple::detach_view(box2);
}

void test_stack_views_below_unmanaged_indicators() {
  NSView *container = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  NSView *indicator = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(190, 0, 6, 40)];
  NSView *m0 = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  NSView *m1 = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  // Unmanaged indicator currently sits BEFORE already-ordered managed views `[m0, m1]`.
  [container addSubview:indicator];
  [container addSubview:m0];
  [container addSubview:m1];
  std::unordered_set<const void *> managed{(__bridge const void *)m0, (__bridge const void *)m1};
  NSView *const desired[2] = {m0, m1};
  nv::apple::stack_views(container, desired, [&](NSView *v) { return managed.contains((__bridge const void *)v); }, true);
  NSArray<NSView *> *subs = container.subviews;
  CHECK(subs.count == 3u && subs[0] == m0 && subs[1] == m1 && subs[2] == indicator,
        "stack_views moves managed views strictly below unmanaged scroll indicator even when managed order already matched");

  // Non-scrollView container (`keep_below_unmanaged = false`): managed views stay above unmanaged background subview.
  NSView *c2 = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  NSView *bg = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 200, 200)];
  NSView *a = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  NSView *b = [[NvParityFlippedView alloc] initWithFrame:NSMakeRect(0, 0, 100, 100)];
  [c2 addSubview:bg]; [c2 addSubview:b]; [c2 addSubview:a];
  std::unordered_set<const void *> managed2{(__bridge const void *)a, (__bridge const void *)b};
  NSView *const desired2[2] = {a, b};
  nv::apple::stack_views(c2, desired2, [&](NSView *v) { return managed2.contains((__bridge const void *)v); }, false);
  NSArray<NSView *> *subs2 = c2.subviews;
  CHECK(subs2.count == 3u && subs2[0] == bg && subs2[1] == a && subs2[2] == b,
        "stack_views keeps managed views above unmanaged background subview when keep_below_unmanaged is false");
}

void test_display_toggle_clear_z_contents_and_rtl() {
  NvParityAdapter *adapter = [[NvParityAdapter alloc] init];
  NvAppleResourceProvider noRes = ^NSData *(uint32_t, uint64_t) { return nil; };
  NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter resources:noRes];

  // Frame 1: Parent(2, block) -> [ChildA(3, static, z=10), ChildB(4, static)] +
  //          FlexP(5, flex) -> [FlexZ0(6, static, z=0), FlexStatic(7, static)] +
  //          StaticWrap(8, block) -> Promoted(9, relative, z=5) +
  //          BorderShapeWrap(10, border_shape=99) -> BsChild(11, relative, z=5)
  StickySceneFixture f(14u);
  f.node(1u, 0u, {2u, 5u, 8u, 10u}, {0, 0, 320, 240});
  f.set_layout(1u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
  f.node(2u, 1u, {3u, 4u}, {0, 0, 100, 60});
  f.set_layout(2u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
  f.node(3u, 2u, {}, {0, 0, 60, 40});
  f.set_visual(3u, NV_TABLE_VISUAL_Z_INDEX, 10u);
  f.node(4u, 2u, {}, {0, 0, 60, 40});

  f.node(5u, 1u, {6u, 7u}, {100, 0, 100, 60});
  f.set_layout(5u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
  f.set_visual(5u, NV_TABLE_VISUAL_ISOLATION, NV_ISOLATION_ISOLATE);
  f.node(6u, 5u, {}, {100, 0, 60, 40});
  f.set_visual(6u, NV_TABLE_VISUAL_Z_INDEX, 0u);
  f.node(7u, 5u, {}, {100, 0, 60, 40});

  f.node(8u, 1u, {9u}, {0, 80, 100, 60});
  f.node(9u, 8u, {}, {15, 95, 50, 30});
  f.set_layout(9u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(9u, NV_TABLE_VISUAL_Z_INDEX, 5u);

  f.node(10u, 1u, {11u}, {120, 80, 100, 60});
  f.set_visual(10u, NV_TABLE_VISUAL_BORDER_SHAPE, 99u);
  f.node(11u, 10u, {}, {130, 90, 50, 30});
  f.set_layout(11u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(11u, NV_TABLE_VISUAL_Z_INDEX, 5u);

  uint32_t fid = 1u;
  auto sync = [&]() {
    NvSceneView v = f.view(); v.frame_id = fid++;
    const auto sc = nv::host::SceneReader::open(&v);
    CHECK(sc.has_value(), "parity scene opens");
    if (sc.has_value()) [rec syncFromScene:*sc];
  };
  sync();

  NSView *p2 = [rec nativeViewForNodeId:StickySceneFixture::nid(2u)];
  NSView *c3 = [rec nativeViewForNodeId:StickySceneFixture::nid(3u)];
  NSView *c4 = [rec nativeViewForNodeId:StickySceneFixture::nid(4u)];
  NSView *p5 = [rec nativeViewForNodeId:StickySceneFixture::nid(5u)];
  NSView *c6 = [rec nativeViewForNodeId:StickySceneFixture::nid(6u)];
  NSView *c7 = [rec nativeViewForNodeId:StickySceneFixture::nid(7u)];
  NSView *w8 = [rec nativeViewForNodeId:StickySceneFixture::nid(8u)];
  NSView *c9 = [rec nativeViewForNodeId:StickySceneFixture::nid(9u)];
  NSView *c11 = [rec nativeViewForNodeId:StickySceneFixture::nid(11u)];

  CHECK([p2.subviews indexOfObjectIdenticalTo:c4] > [p2.subviews indexOfObjectIdenticalTo:c3],
        "block parent: static child with z=10 stays behind later sibling");
  CHECK([p5.subviews indexOfObjectIdenticalTo:c6] > [p5.subviews indexOfObjectIdenticalTo:c7],
        "flex parent: z=0 creates Step 8 SC above later static sibling");
  CHECK(c11.superview == rec.contentContainerView,
        "border_shape with overflow:visible does NOT trap promoted child");

  // Frame 2: Toggle parent(2) block -> flex WITHOUT dirtying child(3) (High #2)!
  // Also clear z_index from 0 back to auto on FlexZ0(6) (Low #15)!
  // Also move StaticWrap(8) and Promoted(9) while promoted, then un-promote to verify local rect recomputation (Medium #9a)!
  f.set_layout(2u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_FLEX);
  clear_opt_field(f.visual, 6u, NV_TABLE_VISUAL_Z_INDEX);
  f.rects[8u] = {40, 100, 100, 60};
  f.rects[9u] = {65, 130, 50, 30};  // new local = (25, 30) relative to moved wrapper(8)
  f.dirty = {2u, 6u, 8u};
  sync();

  CHECK(c3.superview == rec.contentContainerView,
        "toggling parent display block->flex without dirtying child immediately promotes child with z=10");
  CHECK([p5.subviews indexOfObjectIdenticalTo:c7] > [p5.subviews indexOfObjectIdenticalTo:c6],
        "clearing z_index from 0 back to auto inside flex returns child to rank 0 behind later static");
  CHECK(c9.superview == rec.contentContainerView && std::abs(c9.frame.origin.x - 65.0) <= 0.5 &&
            std::abs(c9.frame.origin.y - 130.0) <= 0.5,
        "moving static wrapper updates promoted child's host-relative frame");

  // Frame 3: Toggle parent(2) flex -> block without dirtying child(3), AND clip wrapper(8) to un-promote c9!
  f.set_layout(2u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);
  f.set_visual(8u, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_HIDDEN);
  f.dirty = {2u, 8u};
  sync();

  CHECK(c3.superview == p2 && [p2.subviews indexOfObjectIdenticalTo:c4] > [p2.subviews indexOfObjectIdenticalTo:c3],
        "toggling parent display flex->block without dirtying child un-promotes and restores static rank");
  CHECK(c9.superview == w8 && std::abs(c9.frame.origin.x - 25.0) <= 0.5 && std::abs(c9.frame.origin.y - 30.0) <= 0.5,
        "un-promotion recomputes fresh local coords relative to moved wrapper (25, 30)");

  // Frame 4: StaticWrap(8) un-clips and becomes display: contents -> c9 re-promotes / stays in root at (65, 130).
  f.set_visual(8u, NV_TABLE_VISUAL_OVERFLOW_X, NV_OVERFLOW_VISIBLE);
  f.facts.box_kinds[8u] = NV_BOX_KIND_CONTENTS;
  f.dirty = {8u, 1u};
  sync();
  CHECK(c9.superview == rec.contentContainerView && std::abs(c9.frame.origin.x - 65.0) <= 0.5,
        "wrapper becoming display:contents keeps promoted child properly positioned in root");
}

void test_plugins_rtl_hidden_anim_and_cull_skip() {
  NvParityAdapter *adapter = [[NvParityAdapter alloc] init];
  NvAppleResourceProvider noRes = ^NSData *(uint32_t, uint64_t) { return nil; };
  NvAppleSceneReconciler *rec = [[NvAppleSceneReconciler alloc] initWithAdapter:adapter resources:noRes];
  [rec registerTablePlugin:std::make_shared<MockGlassPlugin>()];
  [rec registerTablePlugin:std::make_shared<MockBeforeBordersPaintPlugin>()];

  // Scene:
  // Root(1) -> Glass(2, nv.glass) -> Wrap(3) -> GlassGrandchild(4, relative, z=3)
  //         -> PaintBox(5, paint) -> PaintChild(6, relative, z=4)
  //         -> RtlScroll(7, scroll, RTL) -> RtlWrap(8, x=-200..200) -> RtlPromoted(9, relative, z=2, x=-150)
  //         -> HiddenWrap(10, visibility:hidden) -> LivePromoted(11, relative, z=2, aria-live=polite)
  //         -> AnimWrap(12) -> AnimNode(13, compositor opacity anim)
  StickySceneFixture f(16u);
  DenseTableBuf a11y(NV_TABLE_ACCESSIBILITY_DESC, 6u, 16u);
  f.node(1u, 0u, {2u, 5u, 7u, 10u, 12u}, {0, 0, 320, 240});
  f.set_layout(1u, NV_TABLE_LAYOUT_DISPLAY, NV_DISPLAY_BLOCK);

  // Glass(2) -> Wrap(3) -> Grandchild(4)
  std::vector<uint32_t> glassWords(16u, 0u);
  NvTableView glassTv{};
  glassTv.key_lo = static_cast<uint32_t>(nv::host::kGlassStackingTableKey.value);
  glassTv.key_hi = static_cast<uint32_t>(nv::host::kGlassStackingTableKey.value >> 32u);
  glassTv.slot = 4u; glassTv.words = 1u; glassTv.row_count = 16u; glassTv.rows = glassWords.data();
  f.extra_tables.push_back(glassTv);
  f.node(2u, 1u, {3u}, {0, 0, 120, 60});
  f.rows[2u].primary_slot = 4u; f.mark_table(2u, 4u);
  f.node(3u, 2u, {4u}, {0, 0, 100, 50});
  f.node(4u, 3u, {}, {10, 10, 40, 20});
  f.set_layout(4u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(4u, NV_TABLE_VISUAL_Z_INDEX, 3u);

  // Non-SC PaintComponent(5) -> PaintChild(6) passes through to Root!
  std::vector<uint32_t> paintWords(16u, 0u);
  NvTableView paintTv{};
  paintTv.key_lo = static_cast<uint32_t>(MockBeforeBordersPaintPlugin::kKey);
  paintTv.key_hi = static_cast<uint32_t>(MockBeforeBordersPaintPlugin::kKey >> 32u);
  paintTv.slot = 5u; paintTv.words = 1u; paintTv.row_count = 16u; paintTv.rows = paintWords.data();
  f.extra_tables.push_back(paintTv);
  f.node(5u, 1u, {6u}, {140, 0, 100, 60});
  f.rows[5u].primary_slot = 5u; f.mark_table(5u, 5u);
  f.node(6u, 5u, {}, {150, 10, 40, 20});
  f.set_layout(6u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(6u, NV_TABLE_VISUAL_Z_INDEX, 4u);

  // Rebasing RTL scroll container(7, w=200) -> RtlWrap(8, x=-200, w=400) -> RtlPromoted(9, x=-80, w=40)
  f.node(7u, 1u, {8u}, {0, 70, 200, 80});
  f.set_scroll(7u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_HORIZONTAL);
  f.set_layout(7u, NV_TABLE_LAYOUT_DIRECTION, NV_DIRECTION_RTL);
  f.facts.layout_direction[7u] = NV_LAYOUT_DIR_RTL;
  f.node(8u, 7u, {9u}, {-200, 70, 400, 80});
  f.facts.layout_direction[8u] = NV_LAYOUT_DIR_RTL;
  f.node(9u, 8u, {}, {-80, 80, 40, 30});
  f.set_layout(9u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(9u, NV_TABLE_VISUAL_Z_INDEX, 2u);
  f.facts.layout_direction[9u] = NV_LAYOUT_DIR_RTL;

  // Logical hidden ancestor (visibility: hidden on wrapper 10) suppresses live announcement on promoted child 11.
  f.node(10u, 1u, {11u}, {0, 160, 100, 40});
  f.set_visual(10u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_HIDDEN);
  f.node(11u, 10u, {}, {10, 165, 50, 20});
  f.set_layout(11u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_RELATIVE);
  f.set_visual(11u, NV_TABLE_VISUAL_Z_INDEX, 2u);
  f.set_visual(11u, NV_TABLE_VISUAL_VISIBILITY, NV_VISIBILITY_VISIBLE);

  // Active compositor opacity animation on node 13 promotes it as Step 8 into Root.
  f.node(12u, 1u, {13u}, {120, 160, 100, 40});
  f.node(13u, 12u, {}, {130, 165, 50, 20});
  f.add_compositor_anim(13u, NV_COMP_ANIM_PROP_OPACITY);

  f.extra_tables.push_back(a11y.view());
  NvSceneView v = f.view();
  const auto sc = nv::host::SceneReader::open(&v);
  CHECK(sc.has_value(), "plugin/rtl/hidden/anim scene opens");
  if (sc.has_value()) {
    [rec syncFromScene:*sc];
    NSView *glassOuter = [rec nativeViewForNodeId:StickySceneFixture::nid(2u)];
    NSView *glassChild = [rec nativeViewForNodeId:StickySceneFixture::nid(4u)];
    NSView *paintChild = [rec nativeViewForNodeId:StickySceneFixture::nid(6u)];
    NSScrollView *rtlSv = (NSScrollView *)[rec nativeViewForNodeId:StickySceneFixture::nid(7u)];
    NSView *rtlPromoted = [rec nativeViewForNodeId:StickySceneFixture::nid(9u)];
    NSView *livePromoted = [rec nativeViewForNodeId:StickySceneFixture::nid(11u)];
    NSView *animNode = [rec nativeViewForNodeId:StickySceneFixture::nid(13u)];

    CHECK(glassOuter != nil && glassOuter.subviews.count == 1u && glassChild.superview == glassOuter.subviews[0],
          "nv.glass StopAtHost promotes grandchild into glass child_container");
    CHECK(paintChild.superview == rec.contentContainerView,
          "non-SC PaintComponent PassThrough allows child promotion into root");
    // RTL scroll shift is +200 (`min_x = -200`), so node 9 at `x = -80` rebases to `x = 120`.
    CHECK(rtlPromoted != nil && rtlPromoted.superview == rtlSv.documentView && std::abs(rtlPromoted.frame.origin.x - 120.0) <= 0.5,
          "promoted child inside rebasing RTL scroll container gets shifted x=120");

    // Verify `update_live_region_announcement` walks logical parent view (`HiddenWrap` 10) even while promoted!
    g_live_calls = 0; g_last_live.clear();
    nv::apple::set_live_announcement_observer(&live_obs);
    nv::apple::NodeSemantics liveSem{};
    liveSem.live = NV_ARIA_LIVE_POLITE;
    liveSem.label = "Hidden Alert";
    nv::apple::update_live_region_announcement(livePromoted, liveSem);
    CHECK(g_live_calls == 0, "logical hidden wrapper suppresses live-region announcement on promoted child");
    nv::apple::set_live_announcement_observer(nullptr);

    CHECK(animNode.superview == rec.contentContainerView,
          "active compositor opacity animation creates Step 8 SC and promotes across static wrapper");

    // forceResync + empty-delta frame must NOT hit scrollOnlyNoop and must re-reconcile stacking (Medium #1).
    NSView *animWrap = [rec nativeViewForNodeId:StickySceneFixture::nid(12u)];
    [animNode removeFromSuperview];
    [animWrap addSubview:animNode];
    [rec forceResync];
    NvSceneView v2 = f.view(); v2.frame_id = 2u;
    const auto sc2 = nv::host::SceneReader::open(&v2);
    CHECK(sc2.has_value(), "forceResync empty-delta scene opens");
    if (sc2.has_value()) [rec syncFromScene:*sc2];
    CHECK(animNode.superview == rec.contentContainerView,
          "forceResync bypasses scrollOnlyNoop and reconciles stacking promotions on empty-delta frame");
    CHECK(std::abs(rtlPromoted.frame.origin.x - 120.0) <= 0.5,
          "RTL scroll promoted child keeps exact shifted x=120 across steady-state resync (no double-shift)");
  }

  // `can_skip_cull_sync` invalidates when a culled node gains `position: sticky` or `nv.transform` (Medium #9d).
  struct MockHandle {
    bool culled = true;
    bool has_applied_scroll = false;
    float last_applied_scroll_x = 0.0f, last_applied_scroll_y = 0.0f;
  };
  struct MockTree {
    std::unordered_map<uint32_t, MockHandle> m;
    MockHandle *find(uint32_t id) { auto it = m.find(id); return it != m.end() ? &it->second : nullptr; }
  } mockTree;
  StickySceneFixture cf(6u);
  cf.node(1u, 0u, {2u}, {0, 0, 200, 200});
  cf.node(2u, 1u, {3u}, {0, 0, 200, 200});
  cf.set_scroll(2u, NV_TABLE_SCROLL_AXES, NV_SCROLL_AXES_VERTICAL);
  cf.node(3u, 2u, {}, {0, 1200, 100, 40});
  mockTree.m[StickySceneFixture::nid(2u)] = MockHandle{false, false, 0.0f, 0.0f};
  mockTree.m[StickySceneFixture::nid(3u)] = MockHandle{true, false, 0.0f, 0.0f};
  nv::apple::ScrollCullPlanner cull;
  nv::apple::ScrollViewportBand band{};
  band.scroll_index = 2u;
  band.viewport_w = 200.0f;
  band.viewport_h = 200.0f;
  cull.bands[StickySceneFixture::nid(2u)] = band;
  cull.cull_mask.assign(6u, 0u);
  cull.cull_mask[3u] = 1u;

  cf.dirty = {3u};
  {
    NvSceneView v0 = cf.view();
    auto s0 = nv::host::SceneReader::open(&v0);
    nv::host::SceneTables t0; t0.bind(*s0);
    CHECK(nv::apple::can_skip_cull_sync(cull, *s0, &t0, &mockTree, true, false),
          "plain dirty culled child still allows skipping cull sync");
  }
  cf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STICKY);
  {
    NvSceneView v1 = cf.view();
    auto s1 = nv::host::SceneReader::open(&v1);
    nv::host::SceneTables t1; t1.bind(*s1);
    CHECK(!nv::apple::can_skip_cull_sync(cull, *s1, &t1, &mockTree, true, false),
          "culled node gaining position:sticky invalidates can_skip_cull_sync");
  }
  cf.set_layout(3u, NV_TABLE_LAYOUT_POSITION, NV_POSITION_STATIC);
  cf.set_transform_f32(3u, NV_TABLE_TRANSFORM_TRANSLATE_X, 8.0f);
  {
    NvSceneView v2 = cf.view();
    auto s2 = nv::host::SceneReader::open(&v2);
    nv::host::SceneTables t2; t2.bind(*s2);
    CHECK(!nv::apple::can_skip_cull_sync(cull, *s2, &t2, &mockTree, true, false),
          "culled node gaining nv.transform invalidates can_skip_cull_sync");
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_chrome_layer_zpositions_and_sibling_delegate();
    test_stack_views_below_unmanaged_indicators();
    test_display_toggle_clear_z_contents_and_rtl();
    test_plugins_rtl_hidden_anim_and_cull_skip();
  }
  if (g_failed == 0) {
    std::printf("nv_apple_stacking_parity_test: all checks passed\n");
    return 0;
  }
  std::fprintf(stderr, "nv_apple_stacking_parity_test: %d failure(s)\n", g_failed);
  return 1;
}

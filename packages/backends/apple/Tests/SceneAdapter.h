// Plain AppKit views for a `NvAppleSceneReconciler` under test, and `CHECK`.
#pragma once

#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#import <nv/apple/component_view_base.h>
#import <nv/apple/scene_reconciler.h>
#import <nv/apple/support.h>

#include <nv/host/sticky.hpp>
#include <nv/host/testing/sticky_fixture.hpp>

#include <algorithm>
#include <cstdint>
#include <cstdio>

@interface NvTestFlippedView : NvAppleContainerView
@end
@implementation NvTestFlippedView
- (BOOL)isFlipped { return YES; }
@end

@interface NvTestScrollView : NSScrollView
@property(nonatomic, assign) BOOL isRtl;
@end
@implementation NvTestScrollView
@end

@interface NvTestSceneAdapter : NSObject <NvAppleComponentViewAdapter>
@property(nonatomic, strong) NSView *rootView;
@property(nonatomic, assign) uint32_t lastUpdatedNodeId;
@property(nonatomic, assign) uint32_t lastUpdatedSceneEpoch;
@property(nonatomic, assign) size_t lastUpdatedBorderShapeLen;
- (instancetype)initWithSize:(NSSize)size;
@end

@implementation NvTestSceneAdapter
- (instancetype)initWithSize:(NSSize)size {
  if ((self = [super init])) {
    _rootView = [[NvTestFlippedView alloc] initWithFrame:NSMakeRect(0, 0, size.width, size.height)];
    _rootView.wantsLayer = YES;
  }
  return self;
}
- (NSView *)nvHostRootView { return _rootView; }
- (NSView *)nvCreateNativeViewForNode:(const nv::apple::NodeView &)node {
  if (node.kind == nv::apple::NodeKind::Scroll) {
    NvTestScrollView *sv = [[NvTestScrollView alloc] initWithFrame:_rootView.bounds];
    sv.isRtl = node.style.is_rtl ? YES : NO;
    NSView *doc = [[NvTestFlippedView alloc] initWithFrame:_rootView.bounds];
    doc.wantsLayer = YES;
    sv.documentView = doc;
    return sv;
  }
  NSView *v = [[NvTestFlippedView alloc] initWithFrame:NSZeroRect];
  v.wantsLayer = YES;
  return v;
}
- (void)nvUpdateNativeView:(NSView *)view forNode:(const nv::apple::NodeView &)node {
  _lastUpdatedNodeId = node.node_id;
  _lastUpdatedSceneEpoch = node.style.scene_epoch;
  _lastUpdatedBorderShapeLen = node.style.border_shape_bytes.size();
  view.hidden = node.style.display_none ? YES : NO;
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    ((NvAppleContainerView *)view).nvVisibilityHidden = !node.style.visible;
  }
  nv::apple::apply_common_layer_style(view.layer, node.style, node.frame.size, false);
  nv::apple::apply_node_accessibility(view, node.kind, node.semantics);
  if ([view isKindOfClass:[NvTestScrollView class]]) {
    ((NvTestScrollView *)view).isRtl = node.style.is_rtl ? YES : NO;
  }
}
- (NSView *)nvChildContainerForParentView:(NSView *)parent {
  return [parent isKindOfClass:[NSScrollView class]] ? (((NSScrollView *)parent).documentView ?: parent) : parent;
}
- (BOOL)nvUpdateScrollView:(NSView *)view contentOffset:(CGPoint)offset explicitSeek:(BOOL)explicitSeek {
  (void)explicitSeek;
  if ([view isKindOfClass:[NvTestScrollView class]]) {
    NvTestScrollView *sv = (NvTestScrollView *)view;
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

int g_failed = 0;
#define CHECK(cond, msg)                                                     \
  do {                                                                       \
    if (!(cond)) {                                                           \
      std::fprintf(stderr, "FAIL (%s:%d): %s\n", __FILE__, __LINE__, (msg)); \
      ++g_failed;                                                            \
    }                                                                        \
  } while (0)

/// What `main` returns, after a line that says how it went.
[[maybe_unused]] int finish_checks(const char *name) {
  if (g_failed == 0) {
    std::printf("%s: all checks passed\n", name);
    return 0;
  }
  std::fprintf(stderr, "%s: %d failure(s)\n", name, g_failed);
  return 1;
}

}  // namespace

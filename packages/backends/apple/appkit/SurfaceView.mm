#import <TargetConditionals.h>
#if TARGET_OS_OSX
#import "SurfaceViewInternal.h"
#import "../component/HostInternal.h"
#import <nv/apple/component_host.h>
#import <nv/apple/node_press.h>
#import <nv/apple/mac_label_field.h>

#include <nv/generated/nv_tables.generated.h>
#include <nv/host/scrollbar.hpp>
#include <nv/host/sticky.hpp>

#include <algorithm>
#include <cmath>

using nv::apple::MacDropTargetInfo;
using nv::apple::NodeKind;
using nv::apple::NodeView;

/// `NSScrollView` subclass enforcing per-axis `overscroll-behavior: contain | none` boundary
/// containment against ancestor `NSScrollView`s and tracking live scroll gestures so app
/// re-renders never snap active rubber-band elasticity back to clamped bounds.
@interface NvMacScrollView : NSScrollView
@property (nonatomic, assign) uint32_t nvNodeId;
@property (nonatomic, weak, nullable) NvAppleComponentHost *nvFocusHost;
@property (nonatomic, assign) BOOL nvFocusable;
@property (nonatomic, assign) uint8_t nvScrollAxes;
@property (nonatomic, assign) uint8_t nvOverscrollBehaviorX;
@property (nonatomic, assign) uint8_t nvOverscrollBehaviorY;
@property (nonatomic, assign) float nvFadingEdgeLength;
@property (nonatomic, assign) BOOL nvScrollPaging;
@property (nonatomic, assign) uint8_t nvScrollSnapAxis;
@property (nonatomic, assign) float nvLiveScrollStartX;
@property (nonatomic, assign) float nvLiveScrollStartY;
@property (nonatomic, assign) BOOL nvWantsScrollSnap;
@property (nonatomic, assign) BOOL nvWantsScrollPrepare;
@property (nonatomic, assign) BOOL nvSuppressLiveScrollEnd;
@property (nonatomic, assign) BOOL nvIsRtl;
- (void)nvSyncFadingEdgeMask;
@end

@implementation NvMacScrollView

/// Overriding `-scrollWheel:` for `overscroll-behavior` edge containment would otherwise cause
/// AppKit to disable responsive scrolling and `prepareContentInRect:`; preserve native responsive
/// scrolling explicitly.
+ (BOOL)isCompatibleWithResponsiveScrolling { return YES; }

- (BOOL)acceptsFirstResponder { return self.nvFocusable; }
- (BOOL)canBecomeKeyView { return self.nvFocusable && !self.isHiddenOrHasHiddenAncestor; }
- (BOOL)becomeFirstResponder {
  return nv::apple::notify_responder_focus([super becomeFirstResponder], self.nvFocusHost, self.nvNodeId, YES);
}
- (BOOL)resignFirstResponder {
  return nv::apple::notify_responder_focus([super resignFirstResponder], self.nvFocusHost, self.nvNodeId, NO);
}

- (BOOL)wantsUpdateLayer { return YES; }
- (void)updateLayer {
  // NSScrollView resets the backing color during display. Preserve the resolved fill, including
  // nil when a gradient or border shape paints the background.
  CGColorRef fill = CGColorRetain(self.layer.backgroundColor);
  [super updateLayer];
  self.layer.backgroundColor = fill;
  CGColorRelease(fill);
}
- (void)layout {
  [super layout];
  if (self.nvFadingEdgeLength > 0.0f) [self nvSyncFadingEdgeMask];
}
- (NSView *)hitTest:(NSPoint)point {
  if (self.hidden || self.superview == nil) return nil;
  NSPoint mapped = point;
  if (!nv::apple::untransform_point_for_subview(self, point, &mapped)) return nil;
  const NSPoint local = [self convertPoint:mapped fromView:self.superview];
  if (!nv::apple::clip_path_contains_point(self.layer, local, self.bounds.size) ||
      !nv::apple::box_shape_contains_point(self.layer, local, self.bounds.size)) return nil;
  return [super hitTest:mapped];
}
- (nullable NSView *)_nvHitTest:(NSPoint)point outsetCandidate:(NSView *_Nullable *_Nonnull)outset {
  (void)outset;
  return [self hitTest:point];
}
- (void)nvSyncFadingEdgeMask {
  self.contentView.wantsLayer = YES;
  const NSSize doc = self.documentView != nil ? self.documentView.frame.size : NSZeroSize;
  const NSRect clip = self.contentView.bounds;
  nv::apple::apply_scroll_fading_edge_mask(
      self.contentView.layer, self.nvScrollAxes, self.nvFadingEdgeLength, clip.size, clip.origin, doc);
}
- (void)scrollWheel:(NSEvent *)event {
  if (self.superview.enclosingScrollView != nil && self.documentView != nil) {
    const bool allowX =
        self.nvScrollAxes == NV_SCROLL_AXES_HORIZONTAL || self.nvScrollAxes == NV_SCROLL_AXES_BOTH;
    const bool allowY =
        self.nvScrollAxes == NV_SCROLL_AXES_VERTICAL || self.nvScrollAxes == NV_SCROLL_AXES_BOTH;
    const NSSize doc = self.documentView.frame.size;
    const NSSize clip = self.contentView.bounds.size;
    const CGFloat maxX = std::max<CGFloat>(0.0, doc.width - clip.width);
    const CGFloat maxY = std::max<CGFloat>(0.0, doc.height - clip.height);
    const NSPoint cur = self.contentView.bounds.origin;
    const CGFloat dx = event.scrollingDeltaX;
    const CGFloat dy = event.scrollingDeltaY;
    // AppKit positive scrollingDelta moves content toward 0 (up/left); negative toward max (down/right).
    const bool canScrollX = allowX && std::abs(dx) > 1e-4 &&
                            ((dx > 0.0 && cur.x > 0.5) || (dx < 0.0 && cur.x < maxX - 0.5));
    const bool canScrollY = allowY && std::abs(dy) > 1e-4 &&
                            ((dy > 0.0 && cur.y > 0.5) || (dy < 0.0 && cur.y < maxY - 0.5));
    if (!canScrollX && !canScrollY) {
      const bool atEdgeX = allowX && std::abs(dx) > 1e-4 &&
                           ((dx > 0.0 && cur.x <= 0.5) || (dx < 0.0 && cur.x >= maxX - 0.5));
      const bool atEdgeY = allowY && std::abs(dy) > 1e-4 &&
                           ((dy > 0.0 && cur.y <= 0.5) || (dy < 0.0 && cur.y >= maxY - 0.5));
      const bool blockX = atEdgeX && self.nvOverscrollBehaviorX != NV_OVERSCROLL_BEHAVIOR_AUTO;
      const bool blockY = atEdgeY && self.nvOverscrollBehaviorY != NV_OVERSCROLL_BEHAVIOR_AUTO;
      if (blockX || blockY) return;
    }
  }
  [super scrollWheel:event];
}

@end

/// Document view for `NvMacScrollView`: preserves AppKit responsive scrolling and forwards
/// `prepareContentInRect:` synchronously to `NvAppleComponentHost` when subscribed.
@interface NvMacScrollDocumentView : NvAppleContainerView
@property (nonatomic, weak, nullable) NvAppKitSurfaceView *nvSurfaceView;
@property (nonatomic, weak, nullable) NvMacScrollView *nvScrollView;
- (void)nvResetLastPreparedRect;
@end

@implementation NvMacScrollDocumentView {
  BOOL _hasLastPreparedRect;
  NSRect _lastPreparedRect;
}

- (void)nvResetLastPreparedRect {
  _hasLastPreparedRect = NO;
  _lastPreparedRect = NSZeroRect;
}

- (void)setNvNodeId:(uint32_t)nvNodeId {
  if (self.nvNodeId != nvNodeId) [self nvResetLastPreparedRect];
  [super setNvNodeId:nvNodeId];
}

- (void)prepareContentInRect:(NSRect)rect {
  [super prepareContentInRect:rect];
  NvMacScrollView *scroll = self.nvScrollView;
  if (scroll == nil && [self.enclosingScrollView isKindOfClass:[NvMacScrollView class]]) {
    scroll = (NvMacScrollView *)self.enclosingScrollView;
  }
  NvAppKitSurfaceView *surface = self.nvSurfaceView;
  if (scroll == nil || !scroll.nvWantsScrollPrepare || surface == nil || surface->_updatingScrollFrame) return;
  if (!std::isfinite(rect.origin.x) || !std::isfinite(rect.origin.y) ||
      !std::isfinite(rect.size.width) || !std::isfinite(rect.size.height) ||
      !(rect.size.width > 0.0) || !(rect.size.height > 0.0)) {
    return;
  }
  const NSRect bounds = self.bounds;
  if (!std::isfinite(bounds.origin.x) || !std::isfinite(bounds.origin.y) ||
      !std::isfinite(bounds.size.width) || !std::isfinite(bounds.size.height) ||
      !(bounds.size.width > 0.0) || !(bounds.size.height > 0.0)) {
    return;
  }
  const NSRect clamped = NSIntersectionRect(rect, bounds);
  if (!std::isfinite(clamped.origin.x) || !std::isfinite(clamped.origin.y) ||
      !std::isfinite(clamped.size.width) || !std::isfinite(clamped.size.height) ||
      !(clamped.size.width > 0.0) || !(clamped.size.height > 0.0)) {
    return;
  }
  NvAppleComponentHost *host = surface.nvHost;
  if (host == nil) return;
  const uint32_t nodeId = scroll.nvNodeId != 0u ? scroll.nvNodeId : [host nodeIdForNativeView:scroll];
  if (nodeId == 0u || surface->_disabledNodes.contains(nodeId) || [host isSubtreeDisabledForNodeId:nodeId]) return;
  if (_hasLastPreparedRect &&
      std::abs(clamped.origin.x - _lastPreparedRect.origin.x) <= 0.5 &&
      std::abs(clamped.origin.y - _lastPreparedRect.origin.y) <= 0.5 &&
      std::abs(clamped.size.width - _lastPreparedRect.size.width) <= 0.5 &&
      std::abs(clamped.size.height - _lastPreparedRect.size.height) <= 0.5) {
    return;
  }
  _hasLastPreparedRect = YES;
  _lastPreparedRect = clamped;
  [host dispatchScrollPrepareOnNodeId:nodeId
                                    x:static_cast<float>(clamped.origin.x)
                                    y:static_cast<float>(clamped.origin.y)
                                width:static_cast<float>(clamped.size.width)
                               height:static_cast<float>(clamped.size.height)];
}

@end

@implementation NvAppKitSurfaceView

- (void)dealloc {
  [self _clearCachedDragPayload];
  if (_dragTypesRegistered) [self unregisterDraggedTypes];
  [[NSNotificationCenter defaultCenter] removeObserver:self];
}

- (BOOL)isFlipped {
  return YES;
}

- (NSSize)intrinsicContentSize {
  CGSize size = CGSizeZero;
  if ([self measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&size]) {
    return NSMakeSize(size.width, size.height);
  }
  if ([self.nvHost getRootLayoutSize:&size]) return NSMakeSize(size.width, size.height);
  return [super intrinsicContentSize];
}

- (BOOL)propagateBoundsToNvHost {
  const BOOL rendered = [super propagateBoundsToNvHost];
  if (rendered) _viewportRenderedInPass = YES;
  return rendered;
}

- (BOOL)_canRenderMetricsSync {
  return (self.nvHost.isAppAttached || self.nvHost.isPaired) && !self.nvHost.isReconciling;
}

- (void)viewDidMoveToWindow {
  NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
  NSArray<NSNotificationName> *notes = @[
    NSWindowDidChangeScreenNotification, NSWindowDidResizeNotification, NSWindowDidMoveNotification,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification];
  for (NSNotificationName name in notes) [nc removeObserver:self name:name object:nil];
  _viewportRenderedInPass = NO;
  const BOOL metricsChanged = self.window != nil ? [self _pushMacDisplayMetrics] : NO;
  [super viewDidMoveToWindow];
  if (self.window != nil) {
    for (NSNotificationName name in notes) [nc addObserver:self selector:@selector(_syncMacDisplayMetrics) name:name object:self.window];
    if (metricsChanged && !_viewportRenderedInPass && [self _canRenderMetricsSync]) [self.nvHost renderFrame];
  }
}

- (void)layout {
  [super layout];
  const BOOL metricsChanged = [self _pushMacDisplayMetrics];
  const BOOL viewportRendered = [self propagateBoundsToNvHost];
  if (metricsChanged && !viewportRendered && [self _canRenderMetricsSync]) [self.nvHost renderFrame];
}

- (void)_syncMacDisplayMetrics {
  if ([self _pushMacDisplayMetrics] && [self _canRenderMetricsSync]) [self.nvHost renderFrame];
}

- (BOOL)_pushMacDisplayMetrics {
  const BOOL cutoutChanged = [self _pushMacDisplayCutout];
  const BOOL cornersChanged = self.window != nil &&
      _displayCorners.push(self.nvHost, NV_EVENT_WINDOW_DISPLAY_CORNERS, nv::apple::mac_display_corners(self));
  return cutoutChanged || cornersChanged;
}

- (BOOL)_pushMacDisplayCutout {
  NSWindow *win = self.window;
  if (win == nil) return NO;
  NvDisplayCutoutReport report{};
  NSScreen *screen = win.screen;
  if (@available(macOS 12.0, *)) {
    // The camera housing is what the two menu bar halves beside it leave free.
    const NSRect left = screen.auxiliaryTopLeftArea, right = screen.auxiliaryTopRightArea;
    const NSRect housing = NSMakeRect(NSMaxX(left), NSMinY(left), NSMinX(right) - NSMaxX(left), NSHeight(left));
    const NSRect view = [win convertRectToScreen:[self convertRect:self.bounds toView:nil]];
    if (!NSIsEmptyRect(left) && !NSIsEmptyRect(right) && NSIntersectsRect(housing, view)) {
      // AppKit's screen origin is at the bottom, the report's at the top left.
      const NSRect frame = screen.frame;
      report.safe_top = static_cast<float>(screen.safeAreaInsets.top);
      report.window_width = static_cast<float>(NSWidth(frame));
      report.window_height = static_cast<float>(NSHeight(frame));
      report.surface_x = static_cast<float>(NSMinX(view) - NSMinX(frame));
      report.surface_y = static_cast<float>(NSMaxY(frame) - NSMaxY(view));
      report.surface_width = static_cast<float>(NSWidth(view));
      report.surface_height = static_cast<float>(NSHeight(view));
      report.source = NV_DISPLAY_CUTOUT_SOURCE_MACBOOK;
      report.rect_count = 1u;
      report.rects[0].x = static_cast<float>(NSMinX(housing) - NSMinX(frame));
      report.rects[0].y = static_cast<float>(NSMaxY(frame) - NSMaxY(housing));
      report.rects[0].width = static_cast<float>(NSWidth(housing));
      report.rects[0].height = static_cast<float>(NSHeight(housing));
    }
  }
  return _cutout.push(self.nvHost, NV_EVENT_WINDOW_DISPLAY_CUTOUT_REPORT, report);
}

#pragma mark - NvAppleComponentViewAdapter (AppKit)

- (NSView *)nvCreateNativeViewForNode:(const NodeView &)node {
  switch (node.kind) {
    case NodeKind::Text: {
      return [[NvAppleStaticTextView alloc] initWithFrame:NSZeroRect];
    }
    case NodeKind::Scroll: {
      NvMacScrollView *scroll = [[NvMacScrollView alloc] initWithFrame:NSZeroRect];
      scroll.hasVerticalScroller = YES;
      scroll.drawsBackground = NO;
      scroll.automaticallyAdjustsContentInsets = NO;
      scroll.contentInsets = NSEdgeInsetsZero;
      scroll.wantsLayer = YES;
      NvMacScrollDocumentView *doc = [[NvMacScrollDocumentView alloc] initWithFrame:NSZeroRect];
      doc.nvNodeId = node.node_id;
      doc.nvSurfaceView = self;
      doc.nvScrollView = scroll;
      doc.wantsLayer = YES;
      scroll.documentView = doc;
      scroll.contentView.postsBoundsChangedNotifications = YES;
      NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
      [nc addObserver:self
             selector:@selector(_handleScrollViewBoundsChanged:)
                 name:NSViewBoundsDidChangeNotification
               object:scroll.contentView];
      [nc addObserver:self
             selector:@selector(_handleScrollViewWillStartLiveScroll:)
                 name:NSScrollViewWillStartLiveScrollNotification
               object:scroll];
      [nc addObserver:self
             selector:@selector(_handleScrollViewDidEndLiveScroll:)
                 name:NSScrollViewDidEndLiveScrollNotification
               object:scroll];
      return scroll;
    }
    case NodeKind::Container: {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:NSZeroRect];
      container.nvNodeId = node.node_id;
      container.nvFocusHost = self.nvHost;
      container.wantsLayer = YES;
      return container;
    }
  }
  return [[NvAppleContainerView alloc] initWithFrame:NSZeroRect];
}

- (void)nvUpdateNativeView:(NSView *)view forNode:(const NodeView &)node {
  [super nvUpdateNativeView:view forNode:node];
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    NvAppleContainerView *c = (NvAppleContainerView *)view;
    c.nvNodeId = node.node_id;
    c.nvFocusHost = self.nvHost;
  }
  if ([view isKindOfClass:[NvAppleStaticTextView class]]) {
    NvAppleStaticTextView *lbl = (NvAppleStaticTextView *)view;
    const nv::apple::TextSpec spec = nv::apple::text_spec_from_style(node.style);
    const BOOL selectable = (node.style.user_select == NV_USER_SELECT_TEXT ||
                             node.style.user_select == NV_USER_SELECT_ALL) ? YES : NO;
    lbl.nvSelectable = selectable;
    lbl.nvSelectAll = (node.style.user_select == NV_USER_SELECT_ALL) ? YES : NO;
    lbl.nvNoWrap = (node.style.white_space == NV_WHITE_SPACE_NO_WRAP ||
                    node.style.white_space == NV_WHITE_SPACE_PRE) ? YES : NO;
    lbl.nvVisibilityHidden = !node.style.visible ? YES : NO;
    lbl.nvPointerEventsNone = node.style.pointer_events_none ? YES : NO;
    lbl.nvMaxLines = node.style.max_lines;
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nv::apple::attributed_text(node.text, spec);
    if (![lbl.attributedStringValue isEqualToAttributedString:attributed]) {
      lbl.attributedStringValue = attributed;
    }
  }

  if (node.kind == NodeKind::Scroll && [view isKindOfClass:[NSScrollView class]]) {
    NSScrollView *scroll = (NSScrollView *)view;
    if ([scroll.documentView isKindOfClass:[NvAppleContainerView class]]) {
      ((NvAppleContainerView *)scroll.documentView).nvNodeId = node.node_id;
    }
    if ([scroll isKindOfClass:[NvMacScrollView class]]) {
      NvMacScrollView *nvScroll = (NvMacScrollView *)scroll;
      nvScroll.nvNodeId = node.node_id;
      nvScroll.nvFocusHost = self.nvHost;
      nvScroll.nvFocusable = node.semantics.focusable;
      nvScroll.nvScrollAxes = node.scroll_axes;
      nvScroll.nvOverscrollBehaviorX = node.overscroll_behavior_x;
      nvScroll.nvOverscrollBehaviorY = node.overscroll_behavior_y;
      nvScroll.nvFadingEdgeLength = node.scroll_fading_edge_length;
      nvScroll.nvScrollPaging = node.scroll_paging ? YES : NO;
      nvScroll.nvScrollSnapAxis = node.scroll_snap_axis;
      nvScroll.nvWantsScrollSnap = (node.scroll_events & NV_SCROLL_EVENT_SET_SNAP) != 0u ? YES : NO;
      const BOOL wantsPrepare = (node.scroll_events & NV_SCROLL_EVENT_SET_PREPARE) != 0u ? YES : NO;
      if (nvScroll.nvWantsScrollPrepare != wantsPrepare && !wantsPrepare &&
          [scroll.documentView isKindOfClass:[NvMacScrollDocumentView class]]) {
        [(NvMacScrollDocumentView *)scroll.documentView nvResetLastPreparedRect];
      }
      nvScroll.nvWantsScrollPrepare = wantsPrepare;
      [nvScroll nvSyncFadingEdgeMask];
    }
    const bool allow_x =
        node.scroll_axes == NV_SCROLL_AXES_HORIZONTAL || node.scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y =
        node.scroll_axes == NV_SCROLL_AXES_VERTICAL || node.scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool hide_bars = node.scrollbars == NV_SCROLLBARS_NEVER;
    scroll.hasHorizontalScroller = allow_x && !hide_bars;
    scroll.hasVerticalScroller = allow_y && !hide_bars;
    scroll.autohidesScrollers = node.scrollbars != NV_SCROLLBARS_ALWAYS;
    scroll.horizontalScrollElasticity =
        (node.overscroll_behavior_x == NV_OVERSCROLL_BEHAVIOR_NONE) ? NSScrollElasticityNone
        : node.scroll_bounce                                         ? NSScrollElasticityAllowed
                                                                     : NSScrollElasticityAutomatic;
    scroll.verticalScrollElasticity =
        (node.overscroll_behavior_y == NV_OVERSCROLL_BEHAVIOR_NONE) ? NSScrollElasticityNone
        : node.scroll_bounce                                         ? NSScrollElasticityAllowed
                                                                     : NSScrollElasticityAutomatic;
    if ([scroll isKindOfClass:[NvMacScrollView class]]) ((NvMacScrollView *)scroll).nvIsRtl = node.style.is_rtl ? YES : NO;
  }

  if (node.interactive && !node.semantics.disabled && !node.style.pointer_events_none && node.style.visible) {
    if (!nv::apple::takes_node_presses(view)) {
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeClick:)]];
    }
  } else if (nv::apple::takes_node_presses(view)) {
    for (NSGestureRecognizer *gr in [view.gestureRecognizers copy]) {
      if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
    }
  }

  if (node.semantics.disabled) {
    _disabledNodes.insert(node.node_id);
  } else {
    _disabledNodes.erase(node.node_id);
  }
  const bool isOpaqueBlocker =
      ((node.style.background_rgba >> 24u) & 0xFFu) > 0u ||
      (node.style.background_wide_color.has_value() && node.style.background_wide_color->is_visible()) ||
      node.semantics.modal || node.semantics.disabled;
  if (isOpaqueBlocker) {
    _opaqueBlockers.insert(node.node_id);
  } else {
    _opaqueBlockers.erase(node.node_id);
  }

  const bool wantsDrop = !node.semantics.disabled && node.drag_accept != 0u;
  if (wantsDrop) {
    _dropTargets[node.node_id] = MacDropTargetInfo{node.drag_events, node.drag_accept, node.drop_effect};
  } else {
    _dropTargets.erase(node.node_id);
    if (_activeDropNode == node.node_id) {
      _activeDropNode = 0u;
      _activeDragSession = 0u;
    }
  }
  [self _syncRegisteredDraggedTypes];
}

- (void)nvWillDestroyNativeView:(NSView *)view forNodeId:(uint32_t)nodeId {
  if (nodeId != 0u) {
    _dropTargets.erase(nodeId);
    _disabledNodes.erase(nodeId);
    _opaqueBlockers.erase(nodeId);
    if (_activeDropNode == nodeId) {
      _activeDropNode = 0u;
      _activeDragSession = 0u;
    }
    [self _syncRegisteredDraggedTypes];
  }
  if ([view isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)view).nvFocusHost = nil;
  if ([view isKindOfClass:[NvMacScrollView class]]) ((NvMacScrollView *)view).nvFocusHost = nil;
  if ([view isKindOfClass:[NSScrollView class]]) {
    NSView *doc = ((NSScrollView *)view).documentView;
    if ([doc isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)doc).nvFocusHost = nil;
    if ([doc isKindOfClass:[NvMacScrollDocumentView class]]) {
      NvMacScrollDocumentView *macDoc = (NvMacScrollDocumentView *)doc;
      macDoc.nvSurfaceView = nil;
      macDoc.nvScrollView = nil;
      [macDoc nvResetLastPreparedRect];
    }
    NSNotificationCenter *nc = [NSNotificationCenter defaultCenter];
    [nc removeObserver:self
                  name:NSViewBoundsDidChangeNotification
                object:((NSScrollView *)view).contentView];
    [nc removeObserver:self
                  name:NSScrollViewWillStartLiveScrollNotification
                object:view];
    [nc removeObserver:self
                  name:NSScrollViewDidEndLiveScrollNotification
                object:view];
  }
}

- (NSView *)nvChildContainerForParentView:(NSView *)parentView {
  if ([parentView isKindOfClass:[NSScrollView class]] && ((NSScrollView *)parentView).documentView != nil) {
    return ((NSScrollView *)parentView).documentView;
  }
  return parentView;
}

- (void)nvUpdateScrollView:(NSView *)scrollView contentSize:(CGSize)contentSize {
  if (![scrollView isKindOfClass:[NSScrollView class]]) return;
  NSScrollView *scroll = (NSScrollView *)scrollView;
  const NSRect next = NSMakeRect(0.0, 0.0, contentSize.width, contentSize.height);
  if (scroll.documentView != nil && !NSEqualRects(scroll.documentView.frame, next)) {
    _updatingScrollFrame = YES;
    scroll.documentView.frame = next;
    _updatingScrollFrame = NO;
    if ([scroll.documentView isKindOfClass:[NvMacScrollDocumentView class]]) {
      [(NvMacScrollDocumentView *)scroll.documentView nvResetLastPreparedRect];
    }
  }
  if ([scroll isKindOfClass:[NvMacScrollView class]] && ((NvMacScrollView *)scroll).nvFadingEdgeLength > 0.0f) {
    [(NvMacScrollView *)scroll nvSyncFadingEdgeMask];
  }
}

- (BOOL)nvUpdateScrollView:(NSView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek {
  if (![scrollView isKindOfClass:[NSScrollView class]]) return YES;
  NSScrollView *scroll = (NSScrollView *)scrollView;
  if (scroll.documentView == nil) return YES;
  if (explicitSeek && [scroll isKindOfClass:[NvMacScrollView class]]) {
    ((NvMacScrollView *)scroll).nvSuppressLiveScrollEnd = YES;
  }
  const NSSize docSize = scroll.documentView.frame.size;
  const NSSize clipSize = scroll.contentView.bounds.size;
  const CGFloat maxX = std::max<CGFloat>(0.0, docSize.width - clipSize.width);
  const CGFloat maxY = std::max<CGFloat>(0.0, docSize.height - clipSize.height);
  const NSPoint cur = scroll.contentView.bounds.origin;
  if (!explicitSeek) {
    const BOOL outOfBounds = cur.x < -0.5 || cur.x > maxX + 0.5 || cur.y < -0.5 || cur.y > maxY + 0.5;
    if (outOfBounds) return NO;
  }
  const BOOL isRtl = [scroll isKindOfClass:[NvMacScrollView class]] && ((NvMacScrollView *)scroll).nvIsRtl;
  const NSPoint target = NSMakePoint(
      static_cast<CGFloat>(nv::host::core_scroll_x_to_native(static_cast<float>(contentOffset.x), static_cast<float>(maxX), isRtl == YES)),
      std::clamp(contentOffset.y, static_cast<CGFloat>(0.0), maxY));
  if (std::abs(cur.x - target.x) <= 0.5 && std::abs(cur.y - target.y) <= 0.5) return YES;
  _updatingScrollFrame = YES; [scroll.contentView scrollToPoint:target]; [scroll reflectScrolledClipView:scroll.contentView]; _updatingScrollFrame = NO;
  if ([scroll isKindOfClass:[NvMacScrollView class]] && ((NvMacScrollView *)scroll).nvFadingEdgeLength > 0.0f) {
    [(NvMacScrollView *)scroll nvSyncFadingEdgeMask];
  }
  return YES;
}

#pragma mark - Input

- (void)_handleScrollViewBoundsChanged:(NSNotification *)note {
  if (_updatingScrollFrame || ![note.object isKindOfClass:[NSClipView class]]) return;
  NSClipView *clip = (NSClipView *)note.object;
  if (![clip.superview isKindOfClass:[NSScrollView class]]) return;
  NSScrollView *scroll = (NSScrollView *)clip.superview;
  if ([scroll isKindOfClass:[NvMacScrollView class]] && ((NvMacScrollView *)scroll).nvFadingEdgeLength > 0.0f) {
    [(NvMacScrollView *)scroll nvSyncFadingEdgeMask];
  }
  const uint32_t nodeId = [self.nvHost nodeIdForNativeView:scroll];
  if (nodeId == 0u) return;
  const NSSize doc = scroll.documentView != nil ? scroll.documentView.frame.size : NSZeroSize;
  const BOOL isRtl = [scroll isKindOfClass:[NvMacScrollView class]] && ((NvMacScrollView *)scroll).nvIsRtl;
  const float maxX = static_cast<float>(std::max<CGFloat>(0.0, doc.width - clip.bounds.size.width));
  [self.nvHost dispatchScrollOnNodeId:nodeId
      x:nv::host::native_scroll_x_to_core(static_cast<float>(clip.bounds.origin.x), maxX, isRtl == YES)
      y:static_cast<float>(clip.bounds.origin.y) contentWidth:static_cast<float>(doc.width) contentHeight:static_cast<float>(doc.height)];
}

- (void)_handleScrollViewWillStartLiveScroll:(NSNotification *)note {
  if ([note.object isKindOfClass:[NvMacScrollView class]]) {
    NvMacScrollView *scroll = (NvMacScrollView *)note.object;
    scroll.nvSuppressLiveScrollEnd = NO;
    const NSRect clip = scroll.contentView.bounds;
    const NSSize doc = scroll.documentView != nil ? scroll.documentView.frame.size : NSZeroSize;
    const float maxX = static_cast<float>(std::max<CGFloat>(0.0, doc.width - clip.size.width));
    scroll.nvLiveScrollStartX = nv::host::native_scroll_x_to_core(static_cast<float>(clip.origin.x), maxX, scroll.nvIsRtl == YES);
    scroll.nvLiveScrollStartY = static_cast<float>(clip.origin.y);
  }
}

- (void)_handleScrollViewDidEndLiveScroll:(NSNotification *)note {
  if (_updatingScrollFrame || ![note.object isKindOfClass:[NvMacScrollView class]]) return;
  NvMacScrollView *scroll = (NvMacScrollView *)note.object;
  if (scroll.nvSuppressLiveScrollEnd) { scroll.nvSuppressLiveScrollEnd = NO; return; }
  const BOOL hasItemSnap = scroll.nvScrollSnapAxis != NV_SCROLL_SNAP_AXIS_NONE;
  if (!scroll.nvScrollPaging && !hasItemSnap) return;
  const uint32_t nodeId = scroll.nvNodeId != 0u ? scroll.nvNodeId : [self.nvHost nodeIdForNativeView:scroll];
  if (nodeId == 0u || _disabledNodes.contains(nodeId) || [self.nvHost isSubtreeDisabledForNodeId:nodeId]) return;
  const NSSize doc = scroll.documentView != nil ? scroll.documentView.frame.size : NSZeroSize;
  const NSRect clip = scroll.contentView.bounds;
  const float maxX = static_cast<float>(std::max<CGFloat>(0.0, doc.width - clip.size.width));
  const bool isRtl = scroll.nvIsRtl == YES;
  const float curX = nv::host::native_scroll_x_to_core(static_cast<float>(clip.origin.x), maxX, isRtl);
  const float curY = static_cast<float>(clip.origin.y);
  const nv::host::SceneScrollSnapResult snap = [self.nvHost resolveScrollSnapForNodeId:nodeId
      currentX:scroll.nvLiveScrollStartX currentY:scroll.nvLiveScrollStartY projectedX:curX projectedY:curY
      velocityX:curX - scroll.nvLiveScrollStartX velocityY:curY - scroll.nvLiveScrollStartY
      viewportWidth:static_cast<float>(clip.size.width) viewportHeight:static_cast<float>(clip.size.height)
      contentWidth:static_cast<float>(doc.width) contentHeight:static_cast<float>(doc.height) forceMandatory:NO];
  if (std::abs(snap.x - curX) > 0.5f || std::abs(snap.y - curY) > 0.5f) {
    const float physX = nv::host::core_scroll_x_to_native(snap.x, maxX, isRtl);
    if (NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion || scroll.window == nil || !scroll.window.isVisible) {
      _updatingScrollFrame = YES;
      [scroll.contentView scrollToPoint:NSMakePoint(physX, snap.y)];
      [scroll reflectScrolledClipView:scroll.contentView];
      _updatingScrollFrame = NO;
      [scroll nvSyncFadingEdgeMask];
    } else {
      [NSAnimationContext runAnimationGroup:^(NSAnimationContext *ctx) {
        ctx.duration = 0.22;
        ctx.timingFunction = [CAMediaTimingFunction functionWithName:kCAMediaTimingFunctionEaseOut];
        ctx.allowsImplicitAnimation = YES;
        [scroll.contentView.animator setBoundsOrigin:NSMakePoint(physX, snap.y)];
      } completionHandler:^{
        [scroll reflectScrolledClipView:scroll.contentView];
        [scroll nvSyncFadingEdgeMask];
      }];
    }
    [self.nvHost dispatchScrollOnNodeId:nodeId x:snap.x y:snap.y contentWidth:static_cast<float>(doc.width) contentHeight:static_cast<float>(doc.height)];
  }
  if ((scroll.nvScrollPaging || (hasItemSnap && snap.snapped())) && scroll.nvWantsScrollSnap &&
      !_disabledNodes.contains(nodeId) && ![self.nvHost isSubtreeDisabledForNodeId:nodeId] &&
      [self.nvHost nodeIdForNativeView:scroll] == nodeId) {
    [self.nvHost dispatchScrollSnapOnNodeId:nodeId x:snap.x y:snap.y contentWidth:static_cast<float>(doc.width)
                              contentHeight:static_cast<float>(doc.height) itemIndexPlusOne:snap.item_index_plus_one];
  }
}

- (void)_handleNodeClick:(NvAppleNodePressRecognizer *)recognizer {
  if (recognizer.view == nil || [self.nvHost _consumeRawPointerRelease]) return;
  if ([recognizer.view isKindOfClass:[NvAppleStaticTextView class]] &&
      ((NvAppleStaticTextView *)recognizer.view).nvActiveSelectionEditor != nil) {
    return;
  }
  const uint32_t nodeId = [recognizer.view isKindOfClass:[NvAppleContainerView class]]
                              ? ((NvAppleContainerView *)recognizer.view).nvNodeId
                              : [self.nvHost nodeIdForNativeView:recognizer.view];
  if (nodeId == 0u || _disabledNodes.contains(nodeId)) return;
  const NSPoint pt = [recognizer locationInView:recognizer.view];
  if (!nv::apple::clip_path_contains_point(recognizer.view.layer, pt, recognizer.view.bounds.size) ||
      !nv::apple::box_shape_contains_point(recognizer.view.layer, pt, recognizer.view.bounds.size)) return;
  [self simulatePressOnNodeId:nodeId atPoint:pt];
}

- (void)nvSyncPressRecognizerForPluginView:(NSView *)view
                                    nodeId:(uint32_t)nodeId
                               interactive:(BOOL)interactive {
  (void)nodeId;
  if (interactive) {
    if (!nv::apple::takes_node_presses(view)) {
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeClick:)]];
    }
  } else if (nv::apple::takes_node_presses(view)) {
    for (NSGestureRecognizer *gr in [view.gestureRecognizers copy]) {
      if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
    }
  }
}

@end
#endif

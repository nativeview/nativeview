#import <TargetConditionals.h>
#if !TARGET_OS_OSX && !TARGET_OS_WATCH
#import <nv/apple/uikit_surface_view.h>
#import "../component/HostInternal.h"
#import <nv/apple/component_host.h>
#import <nv/apple/host_scroll.h>
#import <nv/apple/keyboard_observer.h>
#import <nv/apple/node_press.h>
#import <nv/apple/scroll_sync.h>
#import <nv/apple/text_fast_path.h>
#import <nv/apple/text_layout.h>

#include <nv/generated/nv_tables.generated.h>

#include <algorithm>
#include <cmath>

using nv::apple::NodeKind;
using nv::apple::NodeView;

/// Transparent child host inside `NvIosScrollView` so fading-edge masks apply strictly to scrolling
/// content while UIKit's `_UIScrollViewScrollIndicator` subviews and `UIScrollView` box chrome stay
/// outside the mask. Passes empty-space hits through to `NvIosScrollView` identically to direct kids.
@interface NvIosScrollContentView : UIView
@end

@implementation NvIosScrollContentView
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  if (self.hidden || !self.userInteractionEnabled || self.alpha <= 0.01) return nil;
  UIView *outset = nil;
  if (UIView *exact = nv::apple::hit_test_subviews(self, point, event, &outset)) return exact;
  return outset;
}
@end

@interface NvIosScrollView : UIScrollView <NvScrollContentHost>
@property (nonatomic, strong, readonly) UIView *nvContentView;
@property (nonatomic, assign) uint8_t nvScrollAxes;
@property (nonatomic, assign) float nvFadingEdgeLength;
@property (nonatomic, assign) BOOL nvScrollPaging;
@property (nonatomic, assign) uint8_t nvScrollSnapAxis;
@property (nonatomic, assign) BOOL nvWantsScrollSnap;
@property (nonatomic, assign) BOOL nvWantsScrollPrepare;
@property (nonatomic, assign) BOOL nvScrollDisabled;
@property (nonatomic, assign) BOOL nvIsRtl;
- (void)nvSyncContentViewFrame;
- (void)nvSyncFadingEdgeMask;
@end

@implementation NvIosScrollView
- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    _nvContentView = [[NvIosScrollContentView alloc] initWithFrame:CGRectZero];
    _nvContentView.backgroundColor = UIColor.clearColor;
    _nvContentView.opaque = NO;
    _nvContentView.clipsToBounds = NO;
    _nvContentView.userInteractionEnabled = YES;
    [self insertSubview:_nvContentView atIndex:0];
  }
  return self;
}
- (void)nvSyncContentViewFrame {
  const CGRect next = CGRectMake(
      0.0, 0.0,
      std::max(self.bounds.size.width, self.contentSize.width),
      std::max(self.bounds.size.height, self.contentSize.height));
  if (!CGRectEqualToRect(_nvContentView.frame, next)) _nvContentView.frame = next;
  if (self.subviews.firstObject != _nvContentView) [self sendSubviewToBack:_nvContentView];
}
- (void)nvSyncFadingEdgeMask {
  nv::apple::sync_box_paint(self.layer, self.bounds.size);
  nv::apple::sync_scroll_layer_masks(self.layer, self.bounds.size, self.contentOffset);
  [self nvSyncContentViewFrame];
  nv::apple::apply_scroll_fading_edge_mask(
      self.nvContentView.layer, self.nvScrollAxes, self.nvFadingEdgeLength,
      self.bounds.size, self.contentOffset, self.contentSize, self.nvIsRtl == YES);
}
- (void)layoutSubviews {
  [super layoutSubviews];
  [self nvSyncFadingEdgeMask];
}
- (UIView *)hitTest:(CGPoint)point withEvent:(UIEvent *)event {
  const CGPoint viewportPt = CGPointMake(point.x - self.contentOffset.x, point.y - self.contentOffset.y);
  if (!nv::apple::clip_path_contains_point(self.layer, viewportPt, self.bounds.size) ||
      !nv::apple::box_shape_contains_point(self.layer, viewportPt, self.bounds.size)) return nil;
  return [super hitTest:point withEvent:event];
}
- (BOOL)touchesShouldCancelInContentView:(UIView *)view {
  if (nv::apple::owns_continuous_drag(view)) return NO;
  if ([view isKindOfClass:[UIControl class]]) return YES;
  return [super touchesShouldCancelInContentView:view];
}
@end

@interface NvUiKitSurfaceView () <UIScrollViewDelegate>
@end

@implementation NvUiKitSurfaceView {
  BOOL _hasSeededInitialSafeArea;
  BOOL _viewportRenderedInPass;
  NvAppleKeyboardObserver *_windowInsetsObserver;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    if (self.nvHost != nil) {
      _windowInsetsObserver = [[NvAppleKeyboardObserver alloc] initWithView:self host:self.nvHost];
    }
  }
  return self;
}

- (void)dealloc {
  [_windowInsetsObserver invalidate];
}

- (BOOL)_canRenderInsetsSync {
  return (self.nvHost.isAppAttached || self.nvHost.isPaired) && !self.nvHost.isReconciling;
}

- (BOOL)_pushWindowInsets:(UIEdgeInsets)insets {
  const BOOL saChanged = [_windowInsetsObserver pushSafeAreaInsets:insets];
  const BOOL cutoutChanged = [_windowInsetsObserver pushDisplayCutoutForView:self safeAreaInsets:insets];
  const BOOL cornersChanged = [_windowInsetsObserver pushDisplayCornersForView:self safeAreaInsets:insets];
  return saChanged || cutoutChanged || cornersChanged;
}

- (BOOL)_syncCurrentSafeAreaRespectingSeed {
  const UIEdgeInsets sa = self.safeAreaInsets;
  const BOOL saNonZero = sa.top > 0.0 || sa.right > 0.0 || sa.bottom > 0.0 || sa.left > 0.0;
  if (_hasSeededInitialSafeArea && !saNonZero) {
    return [_windowInsetsObserver pushDisplayCornersForView:self safeAreaInsets:sa];
  }
  _hasSeededInitialSafeArea = NO;
  return [self _pushWindowInsets:sa];
}

- (BOOL)propagateBoundsToNvHost {
  const BOOL rendered = [super propagateBoundsToNvHost];
  if (rendered) _viewportRenderedInPass = YES;
  return rendered;
}

- (void)seedInitialSafeAreaInsets:(UIEdgeInsets)insets {
  if (insets.top > 0.0 || insets.right > 0.0 || insets.bottom > 0.0 || insets.left > 0.0) {
    if ([self _pushWindowInsets:insets]) {
      _hasSeededInitialSafeArea = YES;
    }
  }
}

- (void)didMoveToWindow {
  // Push insets BEFORE `[super didMoveToWindow]` so `ViewBase::didMoveToWindow ->
  // propagateBoundsToNvHost -> renderFrame` sees valid insets on frame 1 (including SwiftUI).
  const BOOL insetsChanged = self.window != nil ? [self _syncCurrentSafeAreaRespectingSeed] : NO;
  _viewportRenderedInPass = NO;
  [super didMoveToWindow];
  if (self.window != nil) {
    [_windowInsetsObserver syncInteractiveKeyboardLayoutGuide];
  }
  if (insetsChanged && !_viewportRenderedInPass && [self _canRenderInsetsSync]) {
    [self.nvHost renderFrame];
  }
}

- (void)nvResetForRecycle {
  _hasSeededInitialSafeArea = NO;
  self.nvKeyboardResizeInset = 0.0;
  [_windowInsetsObserver resetForRecycle];
}

#if defined(NV_WITH_RN_FABRIC) && NV_WITH_RN_FABRIC
- (void)prepareForRecycle {
  [super prepareForRecycle];
  [self nvResetForRecycle];
}
#endif

- (void)safeAreaInsetsDidChange {
  [super safeAreaInsetsDidChange];
  _hasSeededInitialSafeArea = NO;
  if ([self _pushWindowInsets:self.safeAreaInsets] && [self _canRenderInsetsSync]) {
    [self.nvHost renderFrame];
  }
}

- (void)layoutSubviews {
  // Push safe-area and display cutout BEFORE `[super layoutSubviews]` (`propagateBoundsToNvHost`)
  // so viewport resizes / rotations render one atomic frame with the updated insets.
  const BOOL insetsChanged = [self _syncCurrentSafeAreaRespectingSeed];
  _viewportRenderedInPass = NO;
  [super layoutSubviews];
  if (insetsChanged && !_viewportRenderedInPass && [self _canRenderInsetsSync]) {
    [self.nvHost renderFrame];
  }
  [_windowInsetsObserver syncInteractiveKeyboardLayoutGuide];
  [_windowInsetsObserver revealFocusedFieldIfOccluded];
}

- (CGSize)sizeThatFits:(CGSize)size {
  CGSize measured = CGSizeZero;
  if ([self measureNvSurfaceWithMaxWidth:size.width maxHeight:size.height outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nvHost getRootLayoutSize:&root] ? root : [super sizeThatFits:size];
}

- (CGSize)intrinsicContentSize {
  CGSize measured = CGSizeZero;
  if ([self measureNvSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nvHost getRootLayoutSize:&root] ? root : [super intrinsicContentSize];
}

#pragma mark - NvAppleComponentViewAdapter (UIKit)

- (UIView *)nvCreateNativeViewForNode:(const NodeView &)node {
  UIView *view = nil;
  switch (node.kind) {
    case NodeKind::Text: {
      const bool selectable = (node.style.user_select == NV_USER_SELECT_TEXT ||
                               node.style.user_select == NV_USER_SELECT_ALL);
      if (selectable) {
        view = [[NvIosSelectableTextView alloc] initWithFrame:CGRectZero];
      } else {
        view = [[NvIosLabelView alloc] initWithFrame:CGRectZero];
      }
      break;
    }
    case NodeKind::Scroll: {
      NvIosScrollView *scroll = [[NvIosScrollView alloc] initWithFrame:CGRectZero];
      scroll.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
      scroll.delegate = self;
      view = scroll;
      break;
    }
    case NodeKind::Container: {
      NvAppleContainerView *container = [[NvAppleContainerView alloc] initWithFrame:CGRectZero];
      container.nvNodeId = node.node_id;
      container.nvFocusHost = self.nvHost;
      view = container;
      break;
    }
  }
  view.tag = static_cast<NSInteger>(node.node_id);
  return view;
}

- (void)nvWillDestroyNativeView:(UIView *)view forNodeId:(uint32_t)nodeId {
  (void)nodeId;
  if ([view isKindOfClass:[NvAppleContainerView class]]) ((NvAppleContainerView *)view).nvFocusHost = nil;
  if ([view isKindOfClass:[NvIosScrollView class]]) {
    nv::apple::remove_layer_style(((NvIosScrollView *)view).nvContentView.layer);
  }
  if ([view isKindOfClass:[UIScrollView class]] && ![view isKindOfClass:[NvIosSelectableTextView class]]) {
    ((UIScrollView *)view).delegate = nil;
  }
}

- (UIView *)nvChildContainerForParentView:(UIView *)parentView {
  if ([parentView isKindOfClass:[NvIosScrollView class]]) {
    return ((NvIosScrollView *)parentView).nvContentView;
  }
  return parentView;
}

- (void)nvUpdateNativeView:(UIView *)view forNode:(const NodeView &)node {
  [super nvUpdateNativeView:view forNode:node];
  view.tag = static_cast<NSInteger>(node.node_id);
  if ([view isKindOfClass:[NvAppleContainerView class]]) {
    NvAppleContainerView *c = (NvAppleContainerView *)view;
    c.nvNodeId = node.node_id;
    c.nvFocusHost = self.nvHost;
  }
  if ([view isKindOfClass:[NvIosLabelView class]]) {
    NvIosLabelView *lbl = (NvIosLabelView *)view;
    const nv::apple::TextSpec spec = nv::apple::text_spec_from_style(node.style);
    lbl.nvMaxLines = node.style.max_lines;
    lbl.nvNoWrap = node.style.white_space == NV_WHITE_SPACE_NO_WRAP ? YES : NO;
    const BOOL overline = (node.style.text_decoration & NV_TEXT_DECORATION_OVERLINE) != 0u;
    lbl.nvOverline = overline;
    lbl.nvOverlineRgba = overline ? node.style.text_rgba : 0xFF000000u;
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nv::apple::attributed_text(node.text, spec);
    if (![lbl.attributedText isEqualToAttributedString:attributed]) {
      lbl.attributedText = attributed;
    }
  } else if ([view isKindOfClass:[NvIosSelectableTextView class]]) {
    NvIosSelectableTextView *tv = (NvIosSelectableTextView *)view;
    const nv::apple::TextSpec spec = nv::apple::text_spec_from_style(node.style);
    const bool singleLineNoWrap = node.style.white_space == NV_WHITE_SPACE_NO_WRAP;
    const NSLineBreakMode lb = nv::apple::line_break_mode_for(spec, false);
    const NSUInteger maxLines = singleLineNoWrap ? 1u : static_cast<NSUInteger>(node.style.max_lines);
    tv.nvLineBreakMode = lb;
    tv.nvMaxLines = maxLines;
    tv.nvNoWrap = singleLineNoWrap ? YES : NO;
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nv::apple::attributed_text(node.text, spec);
    if (![tv.attributedText isEqualToAttributedString:attributed]) {
      tv.attributedText = attributed;
    }
  }

  if (node.kind == NodeKind::Scroll && [view isKindOfClass:[UIScrollView class]]) {
    UIScrollView *scroll = (UIScrollView *)view;
    const bool allow_x =
        node.scroll_axes == NV_SCROLL_AXES_HORIZONTAL || node.scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool allow_y =
        node.scroll_axes == NV_SCROLL_AXES_VERTICAL || node.scroll_axes == NV_SCROLL_AXES_BOTH;
    const bool hide_bars = node.scrollbars == NV_SCROLLBARS_NEVER;
    scroll.showsHorizontalScrollIndicator = allow_x && !hide_bars;
    scroll.showsVerticalScrollIndicator = allow_y && !hide_bars;
    const bool none_x = !allow_x || node.overscroll_behavior_x == NV_OVERSCROLL_BEHAVIOR_NONE;
    const bool none_y = !allow_y || node.overscroll_behavior_y == NV_OVERSCROLL_BEHAVIOR_NONE;
    scroll.bounces = !(none_x && none_y);
    scroll.alwaysBounceHorizontal =
        allow_x && node.scroll_bounce && node.overscroll_behavior_x != NV_OVERSCROLL_BEHAVIOR_NONE;
    scroll.alwaysBounceVertical =
        allow_y && node.scroll_bounce && node.overscroll_behavior_y != NV_OVERSCROLL_BEHAVIOR_NONE;
#if !TARGET_OS_TV
    scroll.pagingEnabled = (node.scroll_paging && node.scroll_snap_axis == NV_SCROLL_SNAP_AXIS_NONE) ? YES : NO;
    UIScrollViewKeyboardDismissMode dismissMode = UIScrollViewKeyboardDismissModeNone;
    if (node.scroll_keyboard_dismiss_mode == NV_KEYBOARD_DISMISS_MODE_ON_DRAG) {
      dismissMode = UIScrollViewKeyboardDismissModeOnDrag;
    } else if (node.scroll_keyboard_dismiss_mode == NV_KEYBOARD_DISMISS_MODE_INTERACTIVE) {
      dismissMode = UIScrollViewKeyboardDismissModeInteractive;
    }
    if (scroll.keyboardDismissMode != dismissMode) {
      scroll.keyboardDismissMode = dismissMode;
    }
#endif
    if ([scroll isKindOfClass:[NvIosScrollView class]]) {
      NvIosScrollView *nvScroll = (NvIosScrollView *)scroll;
      nvScroll.nvScrollAxes = node.scroll_axes;
      nvScroll.nvFadingEdgeLength = node.scroll_fading_edge_length;
      nvScroll.nvScrollPaging = node.scroll_paging ? YES : NO;
      nvScroll.nvScrollSnapAxis = node.scroll_snap_axis;
      nvScroll.nvWantsScrollSnap = (node.scroll_events & NV_SCROLL_EVENT_SET_SNAP) != 0u ? YES : NO;
      nvScroll.nvWantsScrollPrepare = (node.scroll_events & NV_SCROLL_EVENT_SET_PREPARE) != 0u ? YES : NO;
      nvScroll.nvScrollDisabled = node.semantics.disabled ? YES : NO;
      nvScroll.nvIsRtl = node.style.is_rtl ? YES : NO;
      [nvScroll nvSyncFadingEdgeMask];
    }
  }

  const BOOL isContainer = [view isKindOfClass:[NvAppleContainerView class]];
  view.userInteractionEnabled = isContainer || (!node.style.pointer_events_none && node.style.visible &&
      (node.interactive || node.kind == NodeKind::Scroll || [view isKindOfClass:[NvIosSelectableTextView class]]));
  if (node.interactive && !node.semantics.disabled && !node.style.pointer_events_none && node.style.visible) {
    if (!nv::apple::takes_node_presses(view)) {
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeTap:)]];
    }
  } else if (nv::apple::takes_node_presses(view)) {
    for (UIGestureRecognizer *gr in [view.gestureRecognizers copy]) {
      if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
    }
  }
}

- (void)nvSyncPressRecognizerForPluginView:(UIView *)view
                                    nodeId:(uint32_t)nodeId
                               interactive:(BOOL)interactive {
  view.tag = static_cast<NSInteger>(nodeId);
  view.userInteractionEnabled = YES;
  if (interactive) {
    if (!nv::apple::takes_node_presses(view)) {
      [view addGestureRecognizer:[[NvAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeTap:)]];
    }
  } else if (nv::apple::takes_node_presses(view)) {
    for (UIGestureRecognizer *gr in [view.gestureRecognizers copy]) {
      if ([gr isKindOfClass:[NvAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
    }
  }
}

- (void)nvUpdateScrollView:(UIView *)scrollView contentSize:(CGSize)contentSize {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  if (!CGSizeEqualToSize(scroll.contentSize, contentSize)) {
    const nv::apple::HostScroll by_host;
    scroll.contentSize = contentSize;
  }
  if ([scroll isKindOfClass:[NvIosScrollView class]]) [(NvIosScrollView *)scroll nvSyncFadingEdgeMask];
}

- (BOOL)nvUpdateScrollView:(UIView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return YES;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  const CGFloat maxX = std::max<CGFloat>(0.0, scroll.contentSize.width - scroll.bounds.size.width);
  const CGFloat maxY = std::max<CGFloat>(0.0, scroll.contentSize.height - scroll.bounds.size.height);
  const CGPoint cur = scroll.contentOffset;
  if (!explicitSeek) {
    const BOOL outOfBounds = cur.x < -0.5 || cur.x > maxX + 0.5 || cur.y < -0.5 || cur.y > maxY + 0.5;
    if (outOfBounds) return NO;
  }
  const BOOL isRtl = [scroll isKindOfClass:[NvIosScrollView class]] && ((NvIosScrollView *)scroll).nvIsRtl;
  const CGFloat targetX = static_cast<CGFloat>(nv::host::core_scroll_x_to_native(
      static_cast<float>(contentOffset.x), static_cast<float>(maxX), isRtl == YES));
  const CGPoint target = CGPointMake(targetX, std::clamp(contentOffset.y, static_cast<CGFloat>(0.0), maxY));
  if (std::abs(cur.x - target.x) <= 0.5 && std::abs(cur.y - target.y) <= 0.5) {
    return YES;
  }
  {
    const nv::apple::HostScroll by_host;
    scroll.contentOffset = target;
  }
  if ([scroll isKindOfClass:[NvIosScrollView class]]) [(NvIosScrollView *)scroll nvSyncFadingEdgeMask];
  return YES;
}

#pragma mark - Input

- (void)scrollViewDidScroll:(UIScrollView *)scrollView {
  if ([scrollView isKindOfClass:[NvIosScrollView class]]) [(NvIosScrollView *)scrollView nvSyncFadingEdgeMask];
  if (nv::apple::HostScroll::is_active() || [scrollView isKindOfClass:[NvIosSelectableTextView class]]) return;
  const auto nodeId = static_cast<uint32_t>(scrollView.tag);
  if (nodeId == 0u) return;
  const BOOL isRtl = [scrollView isKindOfClass:[NvIosScrollView class]] && ((NvIosScrollView *)scrollView).nvIsRtl;
  const float maxX = static_cast<float>(std::max<CGFloat>(0.0, scrollView.contentSize.width - scrollView.bounds.size.width));
  const float coreX = nv::host::native_scroll_x_to_core(static_cast<float>(scrollView.contentOffset.x), maxX, isRtl == YES);
  [self.nvHost dispatchScrollOnNodeId:nodeId
                                     x:coreX
                                     y:static_cast<float>(scrollView.contentOffset.y)
                          contentWidth:static_cast<float>(scrollView.contentSize.width)
                         contentHeight:static_cast<float>(scrollView.contentSize.height)];
}

- (void)_emitScrollSnapIfNeeded:(UIScrollView *)scrollView {
  if (nv::apple::HostScroll::is_active() || ![scrollView isKindOfClass:[NvIosScrollView class]]) return;
  NvIosScrollView *nvScroll = (NvIosScrollView *)scrollView;
  const BOOL hasItemSnap = nvScroll.nvScrollSnapAxis != NV_SCROLL_SNAP_AXIS_NONE;
  if ((!nvScroll.nvScrollPaging && !hasItemSnap) || !nvScroll.nvWantsScrollSnap || nvScroll.nvScrollDisabled) return;
  const auto nodeId = static_cast<uint32_t>(scrollView.tag);
  if (nodeId == 0u) return;
  const float vpW = static_cast<float>(scrollView.bounds.size.width);
  const float vpH = static_cast<float>(scrollView.bounds.size.height);
  const float cw = static_cast<float>(scrollView.contentSize.width);
  const float ch = static_cast<float>(scrollView.contentSize.height);
  const float maxX = std::max(0.0f, cw - vpW);
  const float ox = nv::host::native_scroll_x_to_core(static_cast<float>(scrollView.contentOffset.x), maxX, nvScroll.nvIsRtl == YES);
  const float oy = static_cast<float>(scrollView.contentOffset.y);
  uint32_t itemIndexPlusOne = 0u;
  if (hasItemSnap) {
    const auto resolved = [self.nvHost resolveScrollSnapForNodeId:nodeId
                                                         currentX:ox currentY:oy projectedX:ox projectedY:oy
                                                        velocityX:0.0f velocityY:0.0f
                                                    viewportWidth:vpW viewportHeight:vpH
                                                     contentWidth:cw contentHeight:ch forceMandatory:YES];
    itemIndexPlusOne = resolved.item_index_plus_one;
  }
  [self.nvHost dispatchScrollSnapOnNodeId:nodeId x:ox y:oy contentWidth:cw contentHeight:ch itemIndexPlusOne:itemIndexPlusOne];
}

- (void)scrollViewWillEndDragging:(UIScrollView *)scrollView
                     withVelocity:(CGPoint)velocity
              targetContentOffset:(inout CGPoint *)targetContentOffset {
  if (nv::apple::HostScroll::is_active() || targetContentOffset == nullptr || ![scrollView isKindOfClass:[NvIosScrollView class]]) {
    return;
  }
  NvIosScrollView *nvScroll = (NvIosScrollView *)scrollView;
  if (nvScroll.nvScrollDisabled) return;
  const auto nodeId = static_cast<uint32_t>(scrollView.tag);
  if (nodeId == 0u) return;

  if (nvScroll.nvScrollSnapAxis != NV_SCROLL_SNAP_AXIS_NONE) {
    const float vpW = static_cast<float>(scrollView.bounds.size.width);
    const float vpH = static_cast<float>(scrollView.bounds.size.height);
    const float cw = static_cast<float>(scrollView.contentSize.width);
    const float ch = static_cast<float>(scrollView.contentSize.height);
    const float maxX = std::max(0.0f, cw - vpW);
    const bool isRtl = nvScroll.nvIsRtl == YES;
    const auto snap = [self.nvHost resolveScrollSnapForNodeId:nodeId
                                                     currentX:nv::host::native_scroll_x_to_core(static_cast<float>(scrollView.contentOffset.x), maxX, isRtl)
                                                     currentY:static_cast<float>(scrollView.contentOffset.y)
                                                   projectedX:nv::host::native_scroll_x_to_core(static_cast<float>(targetContentOffset->x), maxX, isRtl)
                                                   projectedY:static_cast<float>(targetContentOffset->y)
                                                    velocityX:static_cast<float>(velocity.x * 1000.0)
                                                    velocityY:static_cast<float>(velocity.y * 1000.0)
                                                viewportWidth:vpW viewportHeight:vpH contentWidth:cw contentHeight:ch forceMandatory:NO];
    if (snap.snapped_x) targetContentOffset->x = nv::host::core_scroll_x_to_native(snap.x, maxX, isRtl);
    if (snap.snapped_y) targetContentOffset->y = snap.y;
  }

  if (!nvScroll.nvWantsScrollPrepare) return;
  const CGPoint target = *targetContentOffset;
  const auto prep = nv::apple::fling_prepare_rect(
      nvScroll.nvScrollAxes,
      static_cast<float>(scrollView.contentOffset.x),
      static_cast<float>(scrollView.contentOffset.y),
      static_cast<float>(target.x),
      static_cast<float>(target.y),
      static_cast<float>(scrollView.bounds.size.width),
      static_cast<float>(scrollView.bounds.size.height),
      static_cast<float>(scrollView.contentSize.width),
      static_cast<float>(scrollView.contentSize.height));
  if (!prep.has_value()) return;
  [self.nvHost dispatchScrollPrepareOnNodeId:nodeId x:prep->x y:prep->y width:prep->width height:prep->height];
}

- (void)scrollViewWillBeginDragging:(UIScrollView *)scrollView {
#if !TARGET_OS_TV
  // Read here and not with the styles: what is snapped to can mount, or go, without the container changing.
  if ([scrollView isKindOfClass:[NvIosScrollView class]]) {
    const bool stops = ((NvIosScrollView *)scrollView).nvScrollSnapAxis != NV_SCROLL_SNAP_AXIS_NONE &&
                       [self.nvHost scrollNodeHasAlwaysStop:static_cast<uint32_t>(scrollView.tag)];
    scrollView.decelerationRate = stops ? UIScrollViewDecelerationRateFast : UIScrollViewDecelerationRateNormal;
  }
  if (scrollView.keyboardDismissMode == UIScrollViewKeyboardDismissModeInteractive) {
    [_windowInsetsObserver beginInteractiveTracking];
  }
#else
  (void)scrollView;
#endif
}

- (void)scrollViewDidEndDragging:(UIScrollView *)scrollView willDecelerate:(BOOL)decelerate {
#if !TARGET_OS_TV
  if (scrollView.keyboardDismissMode == UIScrollViewKeyboardDismissModeInteractive) {
    [_windowInsetsObserver endInteractiveTracking];
  }
#endif
  if (!decelerate) [self _emitScrollSnapIfNeeded:scrollView];
}

- (void)scrollViewDidEndDecelerating:(UIScrollView *)scrollView {
  [self _emitScrollSnapIfNeeded:scrollView];
}

- (void)_handleNodeTap:(UITapGestureRecognizer *)recognizer {
  if (recognizer.view == nil || [self.nvHost _consumeRawPointerRelease]) return;
  const CGPoint pt = [recognizer locationInView:recognizer.view];
  if (!nv::apple::clip_path_contains_point(recognizer.view.layer, pt, recognizer.view.bounds.size) ||
      !nv::apple::box_shape_contains_point(recognizer.view.layer, pt, recognizer.view.bounds.size)) return;
  [self simulatePressOnNodeId:static_cast<uint32_t>(recognizer.view.tag) atPoint:pt];
}

@end
#endif

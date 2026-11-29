#import "RCTNveMacComponentView.h"
#import "NveAppleCanvasView.h"
#import "NveAppleSvgView.h"
#import "NveAppleComponentHost.h"
#import "NveAppleNodePress.h"

#include <nve/generated/nve_tables.generated.h>
#include <nve/host/drag_events.hpp>

#include <unordered_map>
#include <unordered_set>

using nve::apple::NodeKind;
using nve::apple::NodeView;

namespace {

struct MacDropTargetInfo {
  uint32_t events{0u};
  uint8_t accept{0u};
  uint8_t drop_effect{0u};
};

struct MacDropHitResult {
  uint32_t target{0u};
  uint8_t effect{NVE_DROP_EFFECT_NONE};
  bool blocked{false};
};

NSDragOperation mac_drag_operation(uint8_t drop_effect) noexcept {
  switch (drop_effect) {
    case NVE_DROP_EFFECT_COPY: return NSDragOperationCopy;
    case NVE_DROP_EFFECT_MOVE: return NSDragOperationMove;
    case NVE_DROP_EFFECT_LINK: return NSDragOperationLink;
    default: return NSDragOperationNone;
  }
}

NSArray<NSString *> *file_paths_from_pasteboard(NSPasteboard *pb) {
  if (pb == nil) return nil;
  NSArray *urls = [pb readObjectsForClasses:@[ [NSURL class] ]
                                    options:@{NSPasteboardURLReadingFileURLsOnlyKey : @YES}];
  if (urls.count == 0u) return nil;
  NSMutableArray<NSString *> *out = [NSMutableArray arrayWithCapacity:urls.count];
  for (id item in urls) {
    if ([item isKindOfClass:[NSURL class]] && ((NSURL *)item).isFileURL) {
      NSString *p = ((NSURL *)item).path;
      if (p.length > 0u) [out addObject:p];
    }
  }
  return out.count > 0u ? out : nil;
}

}  // namespace

/// `NSScrollView` subclass enforcing per-axis `overscroll-behavior: contain | none` boundary
/// containment against ancestor `NSScrollView`s and tracking live scroll gestures so app
/// re-renders never snap active rubber-band elasticity back to clamped bounds.
@interface NveMacScrollView : NSScrollView
@property (nonatomic, assign) uint8_t nveScrollAxes;
@property (nonatomic, assign) uint8_t nveOverscrollBehaviorX;
@property (nonatomic, assign) uint8_t nveOverscrollBehaviorY;
@property (nonatomic, assign) BOOL nveLiveScrolling;
@end

@implementation NveMacScrollView

- (void)scrollWheel:(NSEvent *)event {
  if (self.superview.enclosingScrollView != nil && self.documentView != nil) {
    const bool allowX =
        self.nveScrollAxes == NVE_SCROLL_AXES_HORIZONTAL || self.nveScrollAxes == NVE_SCROLL_AXES_BOTH;
    const bool allowY =
        self.nveScrollAxes == NVE_SCROLL_AXES_VERTICAL || self.nveScrollAxes == NVE_SCROLL_AXES_BOTH;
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
      const bool blockX = atEdgeX && self.nveOverscrollBehaviorX != NVE_OVERSCROLL_BEHAVIOR_AUTO;
      const bool blockY = atEdgeY && self.nveOverscrollBehaviorY != NVE_OVERSCROLL_BEHAVIOR_AUTO;
      if (blockX || blockY) return;
    }
  }
  [super scrollWheel:event];
}

@end

/// Non-editable label passing mouse hit-testing through to interactive ancestors unless it has
/// its own gesture recognizers; also paints `NVE_TEXT_DECORATION_OVERLINE` when enabled.
@interface NveLabelTextField : NSTextField
@property (nonatomic, assign) BOOL nveOverline;
@property (nonatomic, strong, nullable) NSColor *nveOverlineColor;
@end

@implementation NveLabelTextField
- (NSView *)hitTest:(NSPoint)point {
  return (self.selectable || nve::apple::takes_node_presses(self)) ? [super hitTest:point] : nil;
}

- (void)drawRect:(NSRect)dirtyRect {
  [super drawRect:dirtyRect];
  if (self.nveOverline && self.stringValue.length > 0 && self.bounds.size.width > 0.0) {
    NSColor *col = self.nveOverlineColor ?: self.textColor ?: NSColor.labelColor;
    [col setFill];
    // Pixel-aligned 1 pt stroke on the top edge (view is flipped): a half-point offset smears it
    // over two device rows at 1x and leaves device row 0 empty at 2x.
    NSRectFill(NSMakeRect(2.0, 0.0, std::max(0.0, self.bounds.size.width - 4.0), 1.0));
  }
}
@end

@interface RCTNveMacComponentView () <NSTextFieldDelegate, NSDraggingDestination>
@end

@implementation RCTNveMacComponentView {
  BOOL _updatingScrollFrame;
  std::unordered_map<uint32_t, MacDropTargetInfo> _dropTargets;
  std::unordered_set<uint32_t> _disabledNodes;
  std::unordered_set<uint32_t> _opaqueBlockers;
  BOOL _dragTypesRegistered;
  uint32_t _activeDropNode;
  uint32_t _dragSessionSeq;
  uint32_t _activeDragSession;
  BOOL _hasCachedDragPayload;
  NSInteger _cachedDragSeq;
  NSArray<NSString *> *_cachedDragFiles;
  NSString *_cachedDragText;
}

- (void)dealloc {
  [self _clearCachedDragPayload];
  if (_dragTypesRegistered) [self unregisterDraggedTypes];
  [[NSNotificationCenter defaultCenter] removeObserver:self];
}

- (void)_clearCachedDragPayload {
  _hasCachedDragPayload = NO;
  _cachedDragSeq = 0;
  _cachedDragFiles = nil;
  _cachedDragText = nil;
}

- (void)_syncRegisteredDraggedTypes {
  if (!_dropTargets.empty() && !_dragTypesRegistered) {
    [self registerForDraggedTypes:@[ NSPasteboardTypeFileURL, NSPasteboardTypeString ]];
    _dragTypesRegistered = YES;
  } else if (_dropTargets.empty() && _dragTypesRegistered) {
    [self unregisterDraggedTypes];
    _dragTypesRegistered = NO;
    _activeDropNode = 0u;
    _activeDragSession = 0u;
    [self _clearCachedDragPayload];
  }
}

- (BOOL)_isNodeOrAncestorDisabled:(uint32_t)nodeId {
  if (nodeId == 0u) return NO;
  if (_disabledNodes.contains(nodeId)) return YES;
  NSView *cur = [self.nveHost nativeViewForNodeId:nodeId];
  while (cur != nil && cur != self) {
    const uint32_t nid = [self.nveHost nodeIdForNativeView:cur];
    if (nid != 0u && _disabledNodes.contains(nid)) return YES;
    cur = cur.superview;
  }
  return NO;
}

- (MacDropHitResult)_dropTargetInView:(NSView *)container
                           localPoint:(NSPoint)pt
                             hasFiles:(BOOL)hasFiles
                              hasText:(BOOL)hasText {
  if (container == self.nveHost.contentContainerView && [self.nveHost hasOpenModalOverlay]) {
    return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, true};
  }
  const uint32_t containerId = container != self ? [self.nveHost nodeIdForNativeView:container] : 0u;
  // Reached through an overflow-visible ancestor, `pt` may lie outside `container`'s own box:
  // then only its overflowing children can take (or block) the drop, as `-hitTest:` decides.
  const bool inside = container == self || NSPointInRect(pt, container.bounds);
  const bool containerOpaqueBlocker = inside && containerId != 0u && _opaqueBlockers.contains(containerId) &&
                                      ![container isKindOfClass:[NveLabelTextField class]];
  if (containerId != 0u && _disabledNodes.contains(containerId)) {
    return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, containerOpaqueBlocker};
  }

  bool blocked = false;
  NSView *childHolder = [self nveChildContainerForParentView:container];
  NSPoint childPt = pt;
  if (childHolder != container && [container isKindOfClass:[NSScrollView class]]) {
    NSScrollView *sv = (NSScrollView *)container;
    childPt = NSMakePoint(pt.x + sv.contentView.bounds.origin.x, pt.y + sv.contentView.bounds.origin.y);
  }
  NSArray<NSView *> *subs = childHolder.subviews;
  for (NSInteger i = static_cast<NSInteger>(subs.count) - 1; i >= 0; --i) {
    NSView *sub = subs[static_cast<NSUInteger>(i)];
    if (sub.hidden || sub.alphaValue <= 0.001 ||
        (!NSPointInRect(childPt, sub.frame) && nve::apple::clips_overflow(sub))) {
      continue;
    }
    const NSPoint subPt = NSMakePoint(childPt.x - sub.frame.origin.x, childPt.y - sub.frame.origin.y);
    const MacDropHitResult subHit = [self _dropTargetInView:sub
                                                 localPoint:subPt
                                                   hasFiles:hasFiles
                                                    hasText:hasText];
    if (subHit.target != 0u) return subHit;
    // Propagate opaque-blocker hits upward through transparent wrappers to stop lower siblings
    // underneath, while still letting an enclosing DropZone accept drops over its own children.
    if (subHit.blocked) {
      blocked = true;
      break;
    }
  }
  if (inside && containerId != 0u) {
    if (const auto it = _dropTargets.find(containerId); it != _dropTargets.end()) {
      const MacDropTargetInfo &info = it->second;
      if (nve::host::drag_accepts_external_drop(info.accept, info.events, hasFiles == YES, hasText == YES,
                                                hasFiles == YES)) {
        return MacDropHitResult{containerId, nve::host::effective_drop_effect(info.drop_effect), true};
      }
    }
  }
  return MacDropHitResult{0u, NVE_DROP_EFFECT_NONE, blocked || containerOpaqueBlocker};
}

- (BOOL)isFlipped {
  return YES;
}

- (NSSize)intrinsicContentSize {
  CGSize size = CGSizeZero;
  if ([self.nveHost getRootLayoutSize:&size]) return NSMakeSize(size.width, size.height);
  return [super intrinsicContentSize];
}

- (void)layout {
  [super layout];
  [self propagateBoundsToNveHost];
}

- (void)handleNveEvent:(NSString *)eventName payload:(NSDictionary<NSString *, id> *)payload {
  [super handleNveEvent:eventName payload:payload];
  id<RCTNveMacComponentViewDelegate> delegate = self.delegate;
  if ([delegate respondsToSelector:@selector(nveComponentView:didEmitEvent:payload:)]) {
    [delegate nveComponentView:self didEmitEvent:eventName payload:payload];
  }
}

#pragma mark - NveAppleComponentViewAdapter (AppKit)

- (NSView *)nveCreateNativeViewForNode:(const NodeView &)node {
  switch (node.kind) {
    case NodeKind::Text: {
      NveLabelTextField *label = [[NveLabelTextField alloc] initWithFrame:NSZeroRect];
      label.editable = NO;
      label.selectable = NO;
      label.bordered = NO;
      label.drawsBackground = NO;
      label.usesSingleLineMode = NO;
      label.lineBreakMode = NSLineBreakByWordWrapping;
      label.cell.wraps = YES;
      label.cell.scrollable = NO;
      label.wantsLayer = YES;
      return label;
    }
    case NodeKind::Image: {
      NveAppleImageView *image = [[NveAppleImageView alloc] initWithFrame:NSZeroRect];
      image.imageFrameStyle = NSImageFrameNone;
      image.imageAlignment = NSImageAlignCenter;
      image.wantsLayer = YES;
      return image;
    }
    case NodeKind::TextInput: {
      NSTextField *input = node.semantics.secure_text_entry ? [[NSSecureTextField alloc] initWithFrame:NSZeroRect]
                                                            : [[NSTextField alloc] initWithFrame:NSZeroRect];
      input.editable = YES;
      input.bezeled = YES;
      input.delegate = self;
      input.wantsLayer = YES;
      return input;
    }
    case NodeKind::Scroll: {
      NveMacScrollView *scroll = [[NveMacScrollView alloc] initWithFrame:NSZeroRect];
      scroll.hasVerticalScroller = YES;
      scroll.drawsBackground = NO;
      scroll.wantsLayer = YES;
      NveAppleContainerView *doc = [[NveAppleContainerView alloc] initWithFrame:NSZeroRect];
      doc.nveNodeId = node.node_id;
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
    case NodeKind::Canvas: {
      NveAppleCanvasView *canvas = [[NveAppleCanvasView alloc] initWithFrame:NSZeroRect];
      canvas.wantsLayer = YES;
      return canvas;
    }
    case NodeKind::Svg:
      return [[NveAppleSvgView alloc] initWithFrame:NSZeroRect];
    case NodeKind::Container: {
      NveAppleContainerView *container = [[NveAppleContainerView alloc] initWithFrame:NSZeroRect];
      container.nveNodeId = node.node_id;
      container.wantsLayer = YES;
      return container;
    }
  }
  return [[NveAppleContainerView alloc] initWithFrame:NSZeroRect];
}

- (void)nveUpdateNativeView:(NSView *)view forNode:(const NodeView &)node image:(id)image {
  [super nveUpdateNativeView:view forNode:node image:image];
  if ([view isKindOfClass:[NveAppleContainerView class]]) ((NveAppleContainerView *)view).nveNodeId = node.node_id;
  if ([view isKindOfClass:[NveAppleImageView class]]) {
    nve::apple::update_image_view((NveAppleImageView *)view, image, node.image_fit, node.style.border_radius);
    // A cleared tint must clear the view's tint too, not keep the last one.
    ((NveAppleImageView *)view).contentTintColor =
        (node.image_tint_rgba >> 24u) != 0u ? nve::apple::color_from_rgba(node.image_tint_rgba) : nil;
  } else if ([view isKindOfClass:[NSTextField class]]) {
    NSTextField *field = (NSTextField *)view;
    NSColor *color = nve::apple::color_from_rgba(node.style.text_rgba);
    NSFont *font = nve::apple::platform_font(
        node.style.font_size, node.style.font_weight, node.style.italic, node.style.font_family);
    if (node.kind == NodeKind::TextInput) {
      [self.nveHost setTextInputMaxLength:node.semantics.max_length forNodeId:node.node_id];
      NSString *nextVal = nve::apple::nsstring_from_sv(node.text);
      const BOOL hasMarked = nve::apple::is_text_input_composing_ime(field);
      const BOOL shouldWrite = [self.nveHost shouldApplyAppText:nextVal
                                                       toNodeId:node.node_id
                                                      shownText:(field.stringValue ?: @"")
                                                  hasMarkedText:hasMarked];
      nve::apple::apply_text_input_props(field, node.text, node.semantics, shouldWrite == YES);
      field.textColor = color;
      field.font = font;
    } else {
      const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
      const bool singleLineNoWrap = node.style.white_space == NVE_WHITE_SPACE_NO_WRAP;
      const bool preservePre = node.style.white_space == NVE_WHITE_SPACE_PRE;
      field.usesSingleLineMode = singleLineNoWrap ? YES : NO;
      field.cell.wraps = (singleLineNoWrap || preservePre) ? NO : YES;
      field.lineBreakMode = nve::apple::line_break_mode_for(spec, false);
      field.maximumNumberOfLines = singleLineNoWrap ? 1 : static_cast<NSInteger>(node.style.max_lines);
      field.alignment = node.style.text_align == NVE_TEXT_ALIGN_CENTER ? NSTextAlignmentCenter
                        : (node.style.text_align == NVE_TEXT_ALIGN_RIGHT || node.style.text_align == NVE_TEXT_ALIGN_END)
                            ? NSTextAlignmentRight
                            : NSTextAlignmentLeft;
      field.selectable = (node.style.user_select == NVE_USER_SELECT_TEXT ||
                          node.style.user_select == NVE_USER_SELECT_ALL)
                             ? YES
                             : NO;
      field.textColor = color;
      field.font = font;
      if ([field isKindOfClass:[NveLabelTextField class]]) {
        NveLabelTextField *lbl = (NveLabelTextField *)field;
        const BOOL overline = (node.style.text_decoration & NVE_TEXT_DECORATION_OVERLINE) != 0u;
        if (lbl.nveOverline != overline || lbl.nveOverlineColor != color) {
          lbl.nveOverline = overline;
          lbl.nveOverlineColor = color;
          [lbl setNeedsDisplay:YES];
        }
      }
      NSAttributedString *attributed =
          node.attributed_text != nil ? node.attributed_text : nve::apple::attributed_text(node.text, spec);
      if (![field.attributedStringValue isEqualToAttributedString:attributed]) {
        field.attributedStringValue = attributed;
      }
    }
  }

  if (node.kind == NodeKind::Scroll && [view isKindOfClass:[NSScrollView class]]) {
    NSScrollView *scroll = (NSScrollView *)view;
    if ([scroll isKindOfClass:[NveMacScrollView class]]) {
      NveMacScrollView *nveScroll = (NveMacScrollView *)scroll;
      nveScroll.nveScrollAxes = node.scroll_axes;
      nveScroll.nveOverscrollBehaviorX = node.overscroll_behavior_x;
      nveScroll.nveOverscrollBehaviorY = node.overscroll_behavior_y;
    }
    const bool allow_x =
        node.scroll_axes == NVE_SCROLL_AXES_HORIZONTAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool allow_y =
        node.scroll_axes == NVE_SCROLL_AXES_VERTICAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool hide_bars = node.scrollbars == NVE_SCROLLBARS_NEVER;
    scroll.hasHorizontalScroller = allow_x && !hide_bars;
    scroll.hasVerticalScroller = allow_y && !hide_bars;
    scroll.autohidesScrollers = node.scrollbars != NVE_SCROLLBARS_ALWAYS;
    scroll.horizontalScrollElasticity =
        (node.overscroll_behavior_x == NVE_OVERSCROLL_BEHAVIOR_NONE) ? NSScrollElasticityNone
        : node.scroll_bounce                                         ? NSScrollElasticityAllowed
                                                                     : NSScrollElasticityAutomatic;
    scroll.verticalScrollElasticity =
        (node.overscroll_behavior_y == NVE_OVERSCROLL_BEHAVIOR_NONE) ? NSScrollElasticityNone
        : node.scroll_bounce                                         ? NSScrollElasticityAllowed
                                                                     : NSScrollElasticityAutomatic;
  }

  NSArray<NSGestureRecognizer *> *clicks = [view.gestureRecognizers
      filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^BOOL(id gr, NSDictionary *) {
        return [gr isKindOfClass:[NveAppleNodePressRecognizer class]];
      }]];
  if (node.interactive && clicks.count == 0) {
    [view addGestureRecognizer:[[NveAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeClick:)]];
  } else if (!node.interactive) {
    for (NSGestureRecognizer *gr in clicks) [view removeGestureRecognizer:gr];
  }

  if (node.semantics.disabled) {
    _disabledNodes.insert(node.node_id);
  } else {
    _disabledNodes.erase(node.node_id);
  }
  const bool isOpaqueBlocker =
      ((node.style.background_rgba >> 24u) & 0xFFu) > 0u || node.semantics.modal || node.semantics.disabled;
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

- (void)nveWillDestroyNativeView:(NSView *)view forNodeId:(uint32_t)nodeId {
  [self.nveHost clearTextInputStateForNodeId:nodeId];
  _dropTargets.erase(nodeId);
  _disabledNodes.erase(nodeId);
  _opaqueBlockers.erase(nodeId);
  if (_activeDropNode == nodeId) {
    _activeDropNode = 0u;
    _activeDragSession = 0u;
  }
  [self _syncRegisteredDraggedTypes];
  if ([view isKindOfClass:[NSTextField class]]) ((NSTextField *)view).delegate = nil;
  if ([view isKindOfClass:[NSScrollView class]]) {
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

- (NSView *)nveChildContainerForParentView:(NSView *)parentView {
  if ([parentView isKindOfClass:[NSScrollView class]] && ((NSScrollView *)parentView).documentView != nil) {
    return ((NSScrollView *)parentView).documentView;
  }
  return parentView;
}

- (void)nveUpdateScrollView:(NSView *)scrollView contentSize:(CGSize)contentSize {
  if (![scrollView isKindOfClass:[NSScrollView class]]) return;
  NSScrollView *scroll = (NSScrollView *)scrollView;
  const NSRect next = NSMakeRect(0.0, 0.0, contentSize.width, contentSize.height);
  if (scroll.documentView != nil && !NSEqualRects(scroll.documentView.frame, next)) {
    _updatingScrollFrame = YES;
    scroll.documentView.frame = next;
    _updatingScrollFrame = NO;
  }
}

- (void)nveUpdateScrollView:(NSView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek {
  if (![scrollView isKindOfClass:[NSScrollView class]]) return;
  NSScrollView *scroll = (NSScrollView *)scrollView;
  if (scroll.documentView == nil) return;
  const NSSize docSize = scroll.documentView.frame.size;
  const NSSize clipSize = scroll.contentView.bounds.size;
  const CGFloat maxX = std::max<CGFloat>(0.0, docSize.width - clipSize.width);
  const CGFloat maxY = std::max<CGFloat>(0.0, docSize.height - clipSize.height);
  const NSPoint cur = scroll.contentView.bounds.origin;
  if (!explicitSeek) {
    const BOOL live = [scroll isKindOfClass:[NveMacScrollView class]] && ((NveMacScrollView *)scroll).nveLiveScrolling;
    const BOOL outOfBounds = cur.x < -0.5 || cur.x > maxX + 0.5 || cur.y < -0.5 || cur.y > maxY + 0.5;
    if (live || outOfBounds) return;
  }
  const NSPoint target = NSMakePoint(std::clamp(contentOffset.x, static_cast<CGFloat>(0.0), maxX),
                                     std::clamp(contentOffset.y, static_cast<CGFloat>(0.0), maxY));
  if (std::abs(cur.x - target.x) <= 0.5 && std::abs(cur.y - target.y) <= 0.5) return;
  _updatingScrollFrame = YES;
  [scroll.contentView scrollToPoint:target];
  [scroll reflectScrolledClipView:scroll.contentView];
  _updatingScrollFrame = NO;
}

#pragma mark - Input

- (void)_handleScrollViewWillStartLiveScroll:(NSNotification *)note {
  if ([note.object isKindOfClass:[NveMacScrollView class]]) {
    ((NveMacScrollView *)note.object).nveLiveScrolling = YES;
  }
}

- (void)_handleScrollViewDidEndLiveScroll:(NSNotification *)note {
  if ([note.object isKindOfClass:[NveMacScrollView class]]) {
    ((NveMacScrollView *)note.object).nveLiveScrolling = NO;
  }
}

- (void)_handleScrollViewBoundsChanged:(NSNotification *)note {
  if (_updatingScrollFrame || ![note.object isKindOfClass:[NSClipView class]]) return;
  NSClipView *clip = (NSClipView *)note.object;
  if (![clip.superview isKindOfClass:[NSScrollView class]]) return;
  NSScrollView *scroll = (NSScrollView *)clip.superview;
  const uint32_t nodeId = [self.nveHost nodeIdForNativeView:scroll];
  if (nodeId == 0u) return;
  const NSSize doc = scroll.documentView != nil ? scroll.documentView.frame.size : NSZeroSize;
  [self.nveHost dispatchScrollOnNodeId:nodeId
                                     x:static_cast<float>(clip.bounds.origin.x)
                                     y:static_cast<float>(clip.bounds.origin.y)
                          contentWidth:static_cast<float>(doc.width)
                         contentHeight:static_cast<float>(doc.height)];
}

- (uint32_t)_nodeIdForControl:(id)object {
  return [object isKindOfClass:[NSTextField class]] ? [self.nveHost nodeIdForNativeView:(NSTextField *)object] : 0u;
}

- (void)controlTextDidBeginEditing:(NSNotification *)obj {
  if (const uint32_t nodeId = [self _nodeIdForControl:obj.object]) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:YES];
  }
}

- (void)controlTextDidEndEditing:(NSNotification *)obj {
  if (const uint32_t nodeId = [self _nodeIdForControl:obj.object]) {
    [self.nveHost handleTextInputFocusOnNodeId:nodeId focused:NO];
  }
}

- (void)controlTextDidChange:(NSNotification *)obj {
  if (![obj.object isKindOfClass:[NSTextField class]]) return;
  NSTextField *field = (NSTextField *)obj.object;
  const uint32_t nodeId = [self _nodeIdForControl:field];
  if (nodeId == 0u) return;
  id rawEditor = obj.userInfo[@"NSFieldEditor"] ?: field.currentEditor;
  NSTextView *editor = [rawEditor isKindOfClass:[NSTextView class]] ? (NSTextView *)rawEditor : nil;
  BOOL hasMarked = NO;
  NSString *markedText = nil;
  if (editor != nil) {
    const NSRange r = editor.markedRange;
    hasMarked = editor.hasMarkedText || r.length > 0;
    if (hasMarked && r.location != NSNotFound && r.location + r.length <= editor.string.length) {
      markedText = [editor.string substringWithRange:r];
    }
  }
  __weak NSTextField *weakField = field;
  [self.nveHost handleTextInputEditOnNodeId:nodeId
                                       text:(field.stringValue ?: @"")
                              hasMarkedText:hasMarked
                                 markedText:markedText
                                  writeBack:^(NSString *nextText) {
                                    if (weakField != nil) nve::apple::write_text_input_preserving_selection(weakField, nextText);
                                  }];
}

- (BOOL)control:(NSControl *)control textView:(NSTextView *)textView doCommandBySelector:(SEL)commandSelector {
  if (commandSelector != @selector(insertNewline:)) return NO;
  if (![control isKindOfClass:[NSTextField class]]) return NO;
  NSTextField *field = (NSTextField *)control;
  if (!field.usesSingleLineMode || !field.editable || !field.enabled) return NO;
  const uint32_t nodeId = [self _nodeIdForControl:field];
  if (nodeId == 0u) return NO;
  const BOOL hasMarked = textView != nil && (textView.hasMarkedText || textView.markedRange.length > 0);
  return [self.nveHost handleTextInputSubmitOnNodeId:nodeId text:(field.stringValue ?: @"") hasMarkedText:hasMarked];
}

- (void)_handleNodeClick:(NveAppleNodePressRecognizer *)recognizer {
  if (recognizer.view == nil) return;
  const uint32_t nodeId = [recognizer.view isKindOfClass:[NveAppleContainerView class]]
                              ? ((NveAppleContainerView *)recognizer.view).nveNodeId
                              : [self.nveHost nodeIdForNativeView:recognizer.view];
  if (nodeId == 0u) return;
  [self simulatePressOnNodeId:nodeId atPoint:[recognizer locationInView:recognizer.view]];
}

#pragma mark - External OS Drag & Drop (NSDraggingDestination)

- (NSDragOperation)handleExternalDragUpdatedAtPoint:(NSPoint)point
                                          filePaths:(nullable NSArray<NSString *> *)filePaths
                                               text:(nullable NSString *)text {
  const BOOL hasFiles = filePaths.count > 0u;
  const BOOL hasText = text.length > 0u;
  const MacDropHitResult hit = [self _dropTargetInView:self
                                            localPoint:point
                                              hasFiles:hasFiles
                                               hasText:hasText];
  const uint32_t target = hit.target;
  uint8_t effect = hit.effect;
  const float x = static_cast<float>(point.x);
  const float y = static_cast<float>(point.y);
  if (target != _activeDropNode) {
    if (_activeDropNode != 0u) {
      const uint32_t prev = _activeDropNode;
      const uint32_t prevSess = _activeDragSession;
      _activeDropNode = 0u;
      (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                             nodeId:prev
                                                  x:x
                                                  y:y
                                          sessionId:prevSess
                                         dropEffect:NVE_DROP_EFFECT_NONE
                                          filePaths:nil
                                               text:nil];
    }
    // Re-verify `target` after synchronous `DRAG_LEAVE` dispatch in case the handler unmounted
    // or disabled it.
    if (target != 0u) {
      const auto it = _dropTargets.find(target);
      if (it == _dropTargets.end() || [self _isNodeOrAncestorDisabled:target] ||
          !nve::host::drag_accepts_external_drop(it->second.accept, it->second.events, hasFiles == YES, hasText == YES,
                                                 hasFiles == YES)) {
        _activeDragSession = 0u;
        return NSDragOperationNone;
      }
      effect = nve::host::effective_drop_effect(it->second.drop_effect);
      if (_activeDragSession == 0u) _activeDragSession = ++_dragSessionSeq;
      _activeDropNode = target;
      (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_ENTER
                                             nodeId:target
                                                  x:x
                                                  y:y
                                          sessionId:_activeDragSession
                                         dropEffect:effect
                                          filePaths:filePaths
                                               text:text];
    } else {
      _activeDragSession = 0u;
    }
  } else if (target != 0u) {
    (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_OVER
                                           nodeId:target
                                                x:x
                                                y:y
                                        sessionId:_activeDragSession
                                       dropEffect:effect
                                        filePaths:nil
                                             text:nil];
  }
  return target != 0u ? mac_drag_operation(effect) : NSDragOperationNone;
}

- (void)handleExternalDragExited {
  [self _clearCachedDragPayload];
  if (_activeDropNode == 0u) return;
  const uint32_t prev = _activeDropNode;
  const uint32_t prevSess = _activeDragSession;
  _activeDropNode = 0u;
  _activeDragSession = 0u;
  (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                         nodeId:prev
                                              x:-1.0f
                                              y:-1.0f
                                      sessionId:prevSess
                                     dropEffect:NVE_DROP_EFFECT_NONE
                                      filePaths:nil
                                           text:nil];
}

- (BOOL)handleExternalDropAtPoint:(NSPoint)point
                        filePaths:(nullable NSArray<NSString *> *)filePaths
                             text:(nullable NSString *)text {
  [self _clearCachedDragPayload];
  const BOOL hasFiles = filePaths.count > 0u;
  const BOOL hasText = text.length > 0u;
  const MacDropHitResult hit = [self _dropTargetInView:self
                                            localPoint:point
                                              hasFiles:hasFiles
                                               hasText:hasText];
  uint32_t target = hit.target;
  uint8_t effect = hit.effect;
  const uint32_t prev = _activeDropNode;
  const uint32_t sess = _activeDragSession != 0u ? _activeDragSession : ++_dragSessionSeq;
  _activeDropNode = 0u;
  _activeDragSession = 0u;
  const float x = static_cast<float>(point.x);
  const float y = static_cast<float>(point.y);
  if (prev != 0u && target != prev) {
    (void)[self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DRAG_LEAVE
                                           nodeId:prev
                                                x:x
                                                y:y
                                        sessionId:sess
                                       dropEffect:NVE_DROP_EFFECT_NONE
                                        filePaths:nil
                                             text:nil];
    if (target != 0u) {
      const auto it = _dropTargets.find(target);
      if (it == _dropTargets.end() || [self _isNodeOrAncestorDisabled:target] ||
          !nve::host::drag_accepts_external_drop(it->second.accept, it->second.events, hasFiles == YES, hasText == YES,
                                                 hasFiles == YES)) {
        target = 0u;
      } else {
        effect = nve::host::effective_drop_effect(it->second.drop_effect);
      }
    }
  }
  if (target == 0u) return NO;
  return [self.nveHost dispatchExternalDragEvent:NVE_DRAG_DROP_EVENT_DROP
                                          nodeId:target
                                               x:x
                                               y:y
                                       sessionId:sess
                                      dropEffect:effect
                                       filePaths:filePaths
                                            text:text];
}

- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)sender {
  NSPasteboard *pb = sender.draggingPasteboard;
  _cachedDragSeq = sender.draggingSequenceNumber;
  _cachedDragFiles = file_paths_from_pasteboard(pb);
  _cachedDragText = [pb stringForType:NSPasteboardTypeString];
  _hasCachedDragPayload = YES;
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDragUpdatedAtPoint:localPt filePaths:_cachedDragFiles text:_cachedDragText];
}

- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)sender {
  if (!_hasCachedDragPayload || _cachedDragSeq != sender.draggingSequenceNumber) {
    NSPasteboard *pb = sender.draggingPasteboard;
    _cachedDragSeq = sender.draggingSequenceNumber;
    _cachedDragFiles = file_paths_from_pasteboard(pb);
    _cachedDragText = [pb stringForType:NSPasteboardTypeString];
    _hasCachedDragPayload = YES;
  }
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDragUpdatedAtPoint:localPt filePaths:_cachedDragFiles text:_cachedDragText];
}

- (void)draggingExited:(id<NSDraggingInfo>)sender {
  (void)sender;
  [self handleExternalDragExited];
}

- (BOOL)performDragOperation:(id<NSDraggingInfo>)sender {
  NSPasteboard *pb = sender.draggingPasteboard;
  NSArray<NSString *> *files = (_hasCachedDragPayload && _cachedDragSeq == sender.draggingSequenceNumber)
                                   ? _cachedDragFiles
                                   : file_paths_from_pasteboard(pb);
  NSString *text = (_hasCachedDragPayload && _cachedDragSeq == sender.draggingSequenceNumber)
                       ? _cachedDragText
                       : [pb stringForType:NSPasteboardTypeString];
  const NSPoint localPt = [self convertPoint:sender.draggingLocation fromView:nil];
  return [self handleExternalDropAtPoint:localPt filePaths:files text:text];
}

@end

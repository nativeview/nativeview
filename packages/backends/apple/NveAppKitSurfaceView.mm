#import "NveAppKitSurfaceViewInternal.h"
#import "NveAppleCanvasView.h"
#import "NveAppleComponentHost.h"
#import "NveAppleNodePress.h"
#import "NveAppleSvgView.h"
#import "NveMacInputField.h"
#import "NveMacLabelField.h"

#include <nve/generated/nve_tables.generated.h>

#include <algorithm>
#include <cmath>

using nve::apple::MacDropTargetInfo;
using nve::apple::NodeKind;
using nve::apple::NodeView;

/// `NSScrollView` subclass enforcing per-axis `overscroll-behavior: contain | none` boundary
/// containment against ancestor `NSScrollView`s and tracking live scroll gestures so app
/// re-renders never snap active rubber-band elasticity back to clamped bounds.
@interface NveMacScrollView : NSScrollView
@property (nonatomic, assign) uint8_t nveScrollAxes;
@property (nonatomic, assign) uint8_t nveOverscrollBehaviorX;
@property (nonatomic, assign) uint8_t nveOverscrollBehaviorY;
@property (nonatomic, assign) BOOL nveLiveScrolling;
@property (nonatomic, assign) uint32_t nveBackgroundRgba;
@end

@implementation NveMacScrollView {
  NSColor *_nveBackgroundColor;
}

- (BOOL)wantsUpdateLayer { return YES; }
- (void)updateLayer { [super updateLayer]; self.layer.backgroundColor = _nveBackgroundColor.CGColor; }
- (void)setNveBackgroundRgba:(uint32_t)rgba {
  if (_nveBackgroundRgba == rgba && ((rgba >> 24u) == 0u) == (_nveBackgroundColor == nil)) return;
  _nveBackgroundRgba = rgba;
  _nveBackgroundColor = (rgba >> 24u) != 0u ? nve::apple::color_from_rgba(rgba) : nil;
  self.layer.backgroundColor = _nveBackgroundColor.CGColor;
  [self setNeedsDisplay:YES];
}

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

@implementation NveAppKitSurfaceView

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
  if ([self measureNveSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&size]) {
    return NSMakeSize(size.width, size.height);
  }
  if ([self.nveHost getRootLayoutSize:&size]) return NSMakeSize(size.width, size.height);
  return [super intrinsicContentSize];
}

- (void)layout {
  [super layout];
  [self propagateBoundsToNveHost];
}

#pragma mark - NveAppleComponentViewAdapter (AppKit)

- (NSView *)nveCreateNativeViewForNode:(const NodeView &)node {
  switch (node.kind) {
    case NodeKind::Text:
      return [[NveLabelTextField alloc] initWithFrame:NSZeroRect];
    case NodeKind::Image: {
      NveAppleImageView *image = [[NveAppleImageView alloc] initWithFrame:NSZeroRect];
      image.imageFrameStyle = NSImageFrameNone;
      image.imageAlignment = NSImageAlignCenter;
      image.wantsLayer = YES;
      return image;
    }
    case NodeKind::TextInput: {
      NSTextField *input = nve::apple::make_input_field(node.semantics.secure_text_entry);
      input.delegate = self;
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
      NSString *nextVal = nve::apple::nsstring_from_utf8_or_empty(node.text);
      const BOOL hasMarked = nve::apple::is_text_input_composing_ime(field);
      const BOOL shouldWrite = [self.nveHost shouldApplyAppText:nextVal
                                                       toNodeId:node.node_id
                                                      shownText:(field.stringValue ?: @"")
                                                  hasMarkedText:hasMarked];
      nve::apple::apply_text_input_props(field, node.text, node.semantics, shouldWrite == YES);
      field.textColor = color;
      field.font = font;
    } else {
      // A label draws its attributed string (font, color, alignment, wrap mode, line height all in
      // its attributes) through `NveLabelCell`; field-level font / color / alignment setters would
      // only rewrite that string on every update. Wrapping still steers the field editor.
      const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
      const bool singleLineNoWrap = node.style.white_space == NVE_WHITE_SPACE_NO_WRAP;
      const bool preservePre = node.style.white_space == NVE_WHITE_SPACE_PRE;
      field.usesSingleLineMode = singleLineNoWrap ? YES : NO;
      field.cell.wraps = (singleLineNoWrap || preservePre) ? NO : YES;
      field.selectable = (node.style.user_select == NVE_USER_SELECT_TEXT ||
                          node.style.user_select == NVE_USER_SELECT_ALL)
                             ? YES
                             : NO;
      if ([field isKindOfClass:[NveLabelTextField class]]) {
        NveLabelTextField *lbl = (NveLabelTextField *)field;
        lbl.nveMaxLines = node.style.max_lines;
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
      nveScroll.nveBackgroundRgba = node.style.background_rgba;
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

@end

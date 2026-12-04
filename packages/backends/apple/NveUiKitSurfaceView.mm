#import "NveUiKitSurfaceView.h"
#import "NveAppleComponentHost.h"
#import "NveAppleKeyboardObserver.h"
#import "NveAppleNodePress.h"
#import "NveAppleTextLayout.h"

#include <nve/generated/nve_tables.generated.h>

#include <algorithm>
#include <cmath>

using nve::apple::NodeKind;
using nve::apple::NodeView;

/// Non-selectable label drawing its attributed text through `NveAppleTextLayout` (the zero-inset
/// TextKit layout `native_paragraph_measure` sized it with, CSS baselines included) at its top-left
/// instead of `UILabel`'s own vertically centered layout; also paints `NVE_TEXT_DECORATION_OVERLINE`
/// on its top edge.
@interface NveIosLabelView : UILabel
/// The node's `max_lines` (`0` = unlimited), as `native_paragraph_measure` sees it.
@property (nonatomic, assign) uint32_t nveMaxLines;
@property (nonatomic, assign) BOOL nveOverline;
@property (nonatomic, strong, nullable) UIColor *nveOverlineColor;
@end

@implementation NveIosLabelView {
  NveAppleTextLayout *_layout;  // the last drawn layout, reused while text, width, and line cap hold
}

- (void)drawTextInRect:(CGRect)rect {
  (void)rect;
  NSAttributedString *text = self.attributedText;
  const CGFloat width = self.bounds.size.width;
  if (text.length == 0u || width <= 0.0) return;
  if (_layout == nil || ![_layout isLayoutOfText:text width:width maxLines:self.nveMaxLines]) {
    _layout = [[NveAppleTextLayout alloc] initWithText:text width:width maxLines:self.nveMaxLines];
  }
  [_layout drawAtPoint:CGPointZero];
  if (self.nveOverline) {
    CGContextRef ctx = UIGraphicsGetCurrentContext();
    if (ctx != nullptr) {
      UIColor *col = self.nveOverlineColor ?: UIColor.labelColor;
      CGContextSaveGState(ctx);
      CGContextSetFillColorWithColor(ctx, col.CGColor);
      CGContextFillRect(ctx, CGRectMake(0.0, 0.0, width, 1.0));
      CGContextRestoreGState(ctx);
    }
  }
}
@end

/// Read-only, non-scrolling `UITextView` mounted strictly for `NodeKind::Text` nodes with
/// `user-select: text | all` so iOS provides native touch selection handles, loupe, and Copy/Look Up
/// without inflating every non-selectable label (`NveIosLabelView`).
@interface NveIosSelectableTextView : UITextView
@end

@implementation NveIosSelectableTextView
- (instancetype)initWithFrame:(CGRect)frame textContainer:(NSTextContainer *)textContainer {
  if ((self = [super initWithFrame:frame textContainer:textContainer])) {
    self.editable = NO;
    self.selectable = YES;
    self.scrollEnabled = NO;
    self.backgroundColor = UIColor.clearColor;
    self.textContainerInset = UIEdgeInsetsZero;
    self.textContainer.lineFragmentPadding = 0.0;
    self.contentInset = UIEdgeInsetsZero;
    self.showsVerticalScrollIndicator = NO;
    self.showsHorizontalScrollIndicator = NO;
    self.dataDetectorTypes = UIDataDetectorTypeNone;
  }
  return self;
}
@end

@interface NveUiKitSurfaceView () <UIScrollViewDelegate>
@end

@implementation NveUiKitSurfaceView {
  BOOL _updatingScrollFrame;
  NveAppleKeyboardObserver *_windowInsetsObserver;
}

- (instancetype)initWithFrame:(CGRect)frame {
  if ((self = [super initWithFrame:frame])) {
    if (self.nveHost != nil) {
      _windowInsetsObserver = [[NveAppleKeyboardObserver alloc] initWithView:self host:self.nveHost];
    }
  }
  return self;
}

- (void)dealloc {
  [_windowInsetsObserver invalidate];
}

- (void)didMoveToWindow {
  [super didMoveToWindow];
  if (self.window != nil) {
    [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
  }
}

- (void)safeAreaInsetsDidChange {
  [super safeAreaInsetsDidChange];
  [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
}

- (void)layoutSubviews {
  [super layoutSubviews];
  [_windowInsetsObserver pushSafeAreaInsets:self.safeAreaInsets];
  [_windowInsetsObserver syncInteractiveKeyboardLayoutGuide];
}

- (CGSize)sizeThatFits:(CGSize)size {
  CGSize measured = CGSizeZero;
  if ([self measureNveSurfaceWithMaxWidth:size.width maxHeight:size.height outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nveHost getRootLayoutSize:&root] ? root : [super sizeThatFits:size];
}

- (CGSize)intrinsicContentSize {
  CGSize measured = CGSizeZero;
  if ([self measureNveSurfaceWithMaxWidth:0.0 maxHeight:0.0 outSize:&measured]) return measured;
  CGSize root = CGSizeZero;
  return [self.nveHost getRootLayoutSize:&root] ? root : [super intrinsicContentSize];
}

#pragma mark - NveAppleComponentViewAdapter (UIKit)

- (UIView *)nveCreateNativeViewForNode:(const NodeView &)node {
  UIView *view = nil;
  switch (node.kind) {
    case NodeKind::Text: {
      const bool selectable = (node.style.user_select == NVE_USER_SELECT_TEXT ||
                               node.style.user_select == NVE_USER_SELECT_ALL);
      if (selectable) {
        view = [[NveIosSelectableTextView alloc] initWithFrame:CGRectZero textContainer:nil];
      } else {
        NveIosLabelView *label = [[NveIosLabelView alloc] initWithFrame:CGRectZero];
        label.numberOfLines = 0;
        view = label;
      }
      break;
    }
    case NodeKind::Scroll: {
      UIScrollView *scroll = [[UIScrollView alloc] initWithFrame:CGRectZero];
      scroll.delegate = self;
      view = scroll;
      break;
    }
    case NodeKind::Container:
      view = [[NveAppleContainerView alloc] initWithFrame:CGRectZero];
      break;
  }
  view.tag = static_cast<NSInteger>(node.node_id);
  return view;
}

- (void)nveWillDestroyNativeView:(UIView *)view forNodeId:(uint32_t)nodeId {
  (void)nodeId;
  if ([view isKindOfClass:[UIScrollView class]] && ![view isKindOfClass:[NveIosSelectableTextView class]]) {
    ((UIScrollView *)view).delegate = nil;
  }
}

- (void)nveUpdateNativeView:(UIView *)view forNode:(const NodeView &)node {
  [super nveUpdateNativeView:view forNode:node];
  view.tag = static_cast<NSInteger>(node.node_id);
  if ([view isKindOfClass:[UILabel class]]) {
    // The label draws its attributed string (font, color, alignment, wrap mode, line height all in
    // its attributes) through `NveAppleTextLayout`; `UILabel`'s font / color / alignment setters
    // would only rewrite that string on every update.
    UILabel *label = (UILabel *)view;
    UIColor *color = nve::apple::color_from_rgba(node.style.text_rgba);
    const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
    if ([label isKindOfClass:[NveIosLabelView class]]) {
      NveIosLabelView *lbl = (NveIosLabelView *)label;
      if (lbl.nveMaxLines != node.style.max_lines) {
        lbl.nveMaxLines = node.style.max_lines;
        [lbl setNeedsDisplay];
      }
      const BOOL overline = (node.style.text_decoration & NVE_TEXT_DECORATION_OVERLINE) != 0u;
      if (lbl.nveOverline != overline || lbl.nveOverlineColor != color) {
        lbl.nveOverline = overline;
        lbl.nveOverlineColor = color;
        [lbl setNeedsDisplay];
      }
    }
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nve::apple::attributed_text(node.text, spec);
    if (![label.attributedText isEqualToAttributedString:attributed]) {
      label.attributedText = attributed;
    }
  } else if ([view isKindOfClass:[NveIosSelectableTextView class]]) {
    NveIosSelectableTextView *tv = (NveIosSelectableTextView *)view;
    const nve::apple::TextSpec spec = nve::apple::text_spec_from_style(node.style);
    const bool singleLineNoWrap = node.style.white_space == NVE_WHITE_SPACE_NO_WRAP;
    tv.textContainer.lineBreakMode = nve::apple::line_break_mode_for(spec, false);
    tv.textContainer.maximumNumberOfLines = singleLineNoWrap ? 1u : static_cast<NSUInteger>(node.style.max_lines);
    NSAttributedString *attributed =
        node.attributed_text != nil ? node.attributed_text : nve::apple::attributed_text(node.text, spec);
    if (![tv.attributedText isEqualToAttributedString:attributed]) {
      tv.attributedText = attributed;
    }
  }

  if (node.kind == NodeKind::Scroll && [view isKindOfClass:[UIScrollView class]]) {
    UIScrollView *scroll = (UIScrollView *)view;
    const bool allow_x =
        node.scroll_axes == NVE_SCROLL_AXES_HORIZONTAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool allow_y =
        node.scroll_axes == NVE_SCROLL_AXES_VERTICAL || node.scroll_axes == NVE_SCROLL_AXES_BOTH;
    const bool hide_bars = node.scrollbars == NVE_SCROLLBARS_NEVER;
    scroll.showsHorizontalScrollIndicator = allow_x && !hide_bars;
    scroll.showsVerticalScrollIndicator = allow_y && !hide_bars;
    const bool none_x = !allow_x || node.overscroll_behavior_x == NVE_OVERSCROLL_BEHAVIOR_NONE;
    const bool none_y = !allow_y || node.overscroll_behavior_y == NVE_OVERSCROLL_BEHAVIOR_NONE;
    scroll.bounces = !(none_x && none_y);
    scroll.alwaysBounceHorizontal =
        allow_x && node.scroll_bounce && node.overscroll_behavior_x != NVE_OVERSCROLL_BEHAVIOR_NONE;
    scroll.alwaysBounceVertical =
        allow_y && node.scroll_bounce && node.overscroll_behavior_y != NVE_OVERSCROLL_BEHAVIOR_NONE;
  }

  view.userInteractionEnabled = node.interactive || node.kind == NodeKind::Scroll ||
                                node.kind == NodeKind::Container || [view isKindOfClass:[NveIosSelectableTextView class]];
  if (node.interactive) {
    if (!nve::apple::takes_node_presses(view)) {
      [view addGestureRecognizer:[[NveAppleNodePressRecognizer alloc] initWithTarget:self action:@selector(_handleNodeTap:)]];
    }
  } else if (nve::apple::takes_node_presses(view)) {
    for (UIGestureRecognizer *gr in [view.gestureRecognizers copy]) {
      if ([gr isKindOfClass:[NveAppleNodePressRecognizer class]]) [view removeGestureRecognizer:gr];
    }
  }
}

- (void)nveUpdateScrollView:(UIView *)scrollView contentSize:(CGSize)contentSize {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  if (CGSizeEqualToSize(scroll.contentSize, contentSize)) return;
  _updatingScrollFrame = YES;
  scroll.contentSize = contentSize;
  _updatingScrollFrame = NO;
}

- (void)nveUpdateScrollView:(UIView *)scrollView
              contentOffset:(CGPoint)contentOffset
               explicitSeek:(BOOL)explicitSeek {
  if (![scrollView isKindOfClass:[UIScrollView class]]) return;
  UIScrollView *scroll = (UIScrollView *)scrollView;
  const CGFloat maxX = std::max<CGFloat>(0.0, scroll.contentSize.width - scroll.bounds.size.width);
  const CGFloat maxY = std::max<CGFloat>(0.0, scroll.contentSize.height - scroll.bounds.size.height);
  const CGPoint cur = scroll.contentOffset;
  if (!explicitSeek) {
    const BOOL outOfBounds = cur.x < -0.5 || cur.x > maxX + 0.5 || cur.y < -0.5 || cur.y > maxY + 0.5;
    if (scroll.isTracking || scroll.isDragging || scroll.isDecelerating || outOfBounds) return;
  }
  const CGPoint target = CGPointMake(std::clamp(contentOffset.x, static_cast<CGFloat>(0.0), maxX),
                                     std::clamp(contentOffset.y, static_cast<CGFloat>(0.0), maxY));
  if (std::abs(cur.x - target.x) <= 0.5 && std::abs(cur.y - target.y) <= 0.5) {
    return;
  }
  _updatingScrollFrame = YES;
  scroll.contentOffset = target;
  _updatingScrollFrame = NO;
}

#pragma mark - Input

- (void)scrollViewDidScroll:(UIScrollView *)scrollView {
  if (_updatingScrollFrame || [scrollView isKindOfClass:[NveIosSelectableTextView class]]) return;
  const auto nodeId = static_cast<uint32_t>(scrollView.tag);
  if (nodeId == 0u) return;
  [self.nveHost dispatchScrollOnNodeId:nodeId
                                     x:static_cast<float>(scrollView.contentOffset.x)
                                     y:static_cast<float>(scrollView.contentOffset.y)
                          contentWidth:static_cast<float>(scrollView.contentSize.width)
                         contentHeight:static_cast<float>(scrollView.contentSize.height)];
}

- (void)_handleNodeTap:(UITapGestureRecognizer *)recognizer {
  if (recognizer.view == nil) return;
  [self simulatePressOnNodeId:static_cast<uint32_t>(recognizer.view.tag) atPoint:[recognizer locationInView:recognizer.view]];
}

@end

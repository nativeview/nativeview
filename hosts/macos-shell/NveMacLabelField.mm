#import "NveMacLabelField.h"
#import "NveAppleNodePress.h"
#import "NveAppleSupport.h"
#import "NveAppleTextLayout.h"

#include <cmath>

@implementation NveLabelCell {
  NveAppleTextLayout *_layout;  // the last drawn layout, reused while text, width, and line cap hold
}

- (uint32_t)nveMaxLines {
  NSView *control = self.controlView;
  return [control isKindOfClass:[NveLabelTextField class]] ? ((NveLabelTextField *)control).nveMaxLines : 0u;
}

- (NveAppleTextLayout *)nveLayoutForWidth:(CGFloat)width {
  NSAttributedString *text = self.attributedStringValue;
  const uint32_t maxLines = self.nveMaxLines;
  if (_layout == nil || ![_layout isLayoutOfText:text width:width maxLines:maxLines]) {
    _layout = [[NveAppleTextLayout alloc] initWithText:text width:width maxLines:maxLines];
  }
  return _layout;
}

- (NSRect)titleRectForBounds:(NSRect)rect {
  return rect;
}

- (NSSize)cellSizeForBounds:(NSRect)rect {
  const CGSize size = nve::apple::attributed_text_size(self.attributedStringValue, rect.size.width, self.nveMaxLines);
  return NSMakeSize(std::ceil(size.width), std::ceil(size.height));
}

- (void)drawInteriorWithFrame:(NSRect)cellFrame inView:(NSView *)controlView {
  // While selected, the field editor draws the text over this cell.
  if ([controlView isKindOfClass:[NSControl class]] && ((NSControl *)controlView).currentEditor != nil) return;
  if (self.attributedStringValue.length == 0u || cellFrame.size.width <= 0.0) return;
  [[self nveLayoutForWidth:cellFrame.size.width] drawAtPoint:cellFrame.origin];
}

/// The field editor lays text out as plain TextKit: its own `lineFragmentPadding` on each side and
/// fixed line heights anchored at the bottom. Outsetting its frame by that padding and lifting it
/// by the layout's first-line lift keeps selected text where `drawInteriorWithFrame:` drew it.
- (NSRect)nveEditorFrame:(NSRect)rect editor:(NSText *)editor {
  const CGFloat pad =
      [editor isKindOfClass:[NSTextView class]] ? ((NSTextView *)editor).textContainer.lineFragmentPadding : 0.0;
  NSRect frame = NSInsetRect(rect, -pad, 0.0);
  frame.origin.y -= [self nveLayoutForWidth:rect.size.width].firstLineLift;
  return frame;
}

- (void)selectWithFrame:(NSRect)rect
                 inView:(NSView *)controlView
                 editor:(NSText *)textObj
               delegate:(id)delegate
                  start:(NSInteger)selStart
                 length:(NSInteger)selLength {
  [super selectWithFrame:[self nveEditorFrame:rect editor:textObj]
                  inView:controlView
                  editor:textObj
                delegate:delegate
                   start:selStart
                  length:selLength];
}

- (void)editWithFrame:(NSRect)rect
               inView:(NSView *)controlView
               editor:(NSText *)textObj
             delegate:(id)delegate
                event:(NSEvent *)event {
  [super editWithFrame:[self nveEditorFrame:rect editor:textObj] inView:controlView editor:textObj delegate:delegate event:event];
}

@end

@implementation NveLabelTextField

+ (Class)cellClass {
  return [NveLabelCell class];
}

- (instancetype)initWithFrame:(NSRect)frameRect {
  if ((self = [super initWithFrame:frameRect])) {
    self.editable = NO;
    self.selectable = NO;
    self.bordered = NO;
    self.drawsBackground = NO;
    self.usesSingleLineMode = NO;
    self.lineBreakMode = NSLineBreakByWordWrapping;
    self.cell.wraps = YES;
    self.cell.scrollable = NO;
    self.wantsLayer = YES;
  }
  return self;
}

- (void)setNveMaxLines:(uint32_t)maxLines {
  if (_nveMaxLines == maxLines) return;
  _nveMaxLines = maxLines;
  [self invalidateIntrinsicContentSize];
  [self setNeedsDisplay:YES];
}

- (NSView *)hitTest:(NSPoint)point {
  return (self.selectable || nve::apple::takes_node_presses(self)) ? [super hitTest:point] : nil;
}

- (void)drawRect:(NSRect)dirtyRect {
  [super drawRect:dirtyRect];
  if (self.nveOverline && self.stringValue.length > 0 && self.bounds.size.width > 0.0) {
    NSColor *col = self.nveOverlineColor ?: NSColor.labelColor;
    [col setFill];
    // Pixel-aligned 1 pt stroke on the top edge (view is flipped) across the zero-inset text box:
    // a half-point offset smears it over two device rows at 1x and leaves device row 0 empty at 2x.
    NSRectFill(NSMakeRect(0.0, 0.0, self.bounds.size.width, 1.0));
  }
}

@end

#import "NveMacInputField.h"

#if TARGET_OS_OSX

namespace {

/// The line fragment padding AppKit lays text field text out with, drawn and in the field editor
/// (inside the cell's drawing rect; `macos_text_fit_test` pins it against CSS placement).
constexpr CGFloat kTextFieldLinePadding = 2.0;

/// Where a cell lays out (draws, and places its field editor for) text in `bounds`: the content
/// box (`bounds` when there is none yet) widened by the horizontal inset AppKit adds inside that
/// rect (`inset`: what the stock cell's drawing rect has), so glyphs start at the content edge;
/// a single line vertically centered in it.
NSRect input_text_rect(NSRect bounds, CGRect content, CGFloat inset, NSFont *font, bool single_line) {
  NSRect rect = CGRectIsEmpty(content) ? bounds : NSOffsetRect(content, NSMinX(bounds), NSMinY(bounds));
  rect = NSInsetRect(rect, -(inset + kTextFieldLinePadding), 0.0);
  if (single_line && font != nil) {
    static NSLayoutManager *const metrics = [[NSLayoutManager alloc] init];
    const CGFloat line = [metrics defaultLineHeightForFont:font];  // the field editor's line box
    rect.origin.y += (rect.size.height - line) * 0.5;               // controls are flipped
    rect.size.height = line;
  }
  return rect;
}

}  // namespace

// One body for both cell classes (`NSSecureTextFieldCell` is not an `NSTextFieldCell` we can
// subclass once for both).
#define NVE_INPUT_CELL_BODY                                                                   \
  -(NSRect)drawingRectForBounds : (NSRect)rect {                                              \
    const CGFloat inset = NSMinX([super drawingRectForBounds:rect]) - NSMinX(rect);           \
    return input_text_rect(rect, _nveContentBox, inset, self.font, !self.wraps);              \
  }                                                                                           \
  -(void)editWithFrame : (NSRect)rect inView : (NSView *)view editor : (NSText *)editor       \
                delegate : (id)delegate event : (NSEvent *)event {                            \
    [super editWithFrame:[self nveEditorFrame:rect] inView:view editor:editor delegate:delegate event:event]; \
  }                                                                                           \
  -(void)selectWithFrame : (NSRect)rect inView : (NSView *)view editor : (NSText *)editor     \
                delegate : (id)delegate start : (NSInteger)start length : (NSInteger)length { \
    [super selectWithFrame:[self nveEditorFrame:rect] inView:view editor:editor delegate:delegate \
                     start:start length:length];                                              \
  }                                                                                           \
  /* The stock cell lays the editor out at its drawing rect of the frame it is given. */     \
  -(NSRect)nveEditorFrame : (NSRect)rect {                                                    \
    const NSRect stock = [super drawingRectForBounds:rect];                                   \
    const NSRect text = [self drawingRectForBounds:rect];                                     \
    return NSOffsetRect(rect, NSMinX(text) - NSMinX(stock), NSMinY(text) - NSMinY(stock));    \
  }

#define NVE_INPUT_FIELD_BODY(CellClass)                                                       \
  +(Class)cellClass {                                                                         \
    return [CellClass class];                                                                 \
  }                                                                                           \
  -(CGRect)nveContentBox {                                                                    \
    return ((CellClass *)self.cell).nveContentBox;                                            \
  }                                                                                           \
  -(void)setNveContentBox : (CGRect)contentBox {                                              \
    CellClass *cell = (CellClass *)self.cell;                                                 \
    if (CGRectEqualToRect(cell.nveContentBox, contentBox)) return;                            \
    cell.nveContentBox = contentBox;                                                          \
    [self setNeedsDisplay:YES];                                                               \
  }

@interface NveInputCell : NSTextFieldCell
@property (nonatomic, assign) CGRect nveContentBox;
@end

@interface NveSecureInputCell : NSSecureTextFieldCell
@property (nonatomic, assign) CGRect nveContentBox;
@end

@implementation NveInputCell
NVE_INPUT_CELL_BODY
@end

@implementation NveSecureInputCell
NVE_INPUT_CELL_BODY
@end

@implementation NveInputTextField
NVE_INPUT_FIELD_BODY(NveInputCell)
@end

@implementation NveSecureInputTextField
NVE_INPUT_FIELD_BODY(NveSecureInputCell)
@end

namespace nve::text_input::apple {

NSTextField *make_input_field(bool secure) {
  NSTextField *input = secure ? [[NveSecureInputTextField alloc] initWithFrame:NSZeroRect]
                              : [[NveInputTextField alloc] initWithFrame:NSZeroRect];
  input.editable = YES;
  input.bezeled = NO;
  input.bordered = NO;
  input.drawsBackground = NO;
  input.wantsLayer = YES;
  return input;
}

}  // namespace nve::text_input::apple

#endif

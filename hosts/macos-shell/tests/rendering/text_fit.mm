// Text fit: a mounted label draws all of its text inside the box `native_paragraph_measure` gave
// it. The backing layer draws unclipped into a bitmap with a margin around the measured box; any ink
// outside the box is text the view's bounds would clip (a word or glyph wrapped onto a line past
// the box, or a line wider than it). Swept over strings x CSS weights x sizes x alignments x letter
// spacing x wrap modes x widths, plus mixed-weight runs and `max_lines`. Fixed line heights place
// glyphs as CSS does: half the leading above, half below (a button's label is vertically centered).
#include "text_fixture.hpp"
#include <nv/text_input/nv_text_input_tables.generated.h>
#import <nv/text_input/apple/plugin.h>
#import <nv/text_input/apple/mac_input_field.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/node_press.h>
#import <nv/apple/support.h>

#include <algorithm>
#include <dispatch/dispatch.h>
#include <initializer_list>
#include <vector>

namespace {

constexpr CGFloat kMargin = 24.0;  // unclipped room around the measured box
constexpr CGFloat kSlack = 1.0;    // glyph ink may overhang its advance by a hair (side bearings)

NvAppleStaticTextView *mounted_label(const NvTextParagraphView &pv, Measured box) {
  NvAppleStaticTextView *label = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(0, 0, box.width, box.height)];
  label.nvMaxLines = pv.max_lines;
  label.nvNoWrap = pv.white_space == NV_WHITE_SPACE_NO_WRAP;
  label.attributedStringValue = nv::apple::attributed_string_for_paragraph(pv);
  return label;
}

/// `label` drawn into `box` without any clip, on a bitmap spanning `box` plus `kMargin` on
/// every side at `kScale`.
NSBitmapImageRep *render_unclipped(NvAppleStaticTextView *label, Measured box) {
  const NSSize size = NSMakeSize(std::ceil(box.width) + 2.0 * kMargin, std::ceil(box.height) + 2.0 * kMargin);
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                  pixelsWide:static_cast<NSInteger>(size.width) * kScale
                                                                  pixelsHigh:static_cast<NSInteger>(size.height) * kScale
                                                               bitsPerSample:8
                                                             samplesPerPixel:4
                                                                    hasAlpha:YES
                                                                    isPlanar:NO
                                                              colorSpaceName:NSDeviceRGBColorSpace
                                                                 bytesPerRow:0
                                                                bitsPerPixel:0];
  rep.size = size;
  NSGraphicsContext *bitmap = [NSGraphicsContext graphicsContextWithBitmapImageRep:rep];
  CGContextRef cg = bitmap.CGContext;
  CGContextTranslateCTM(cg, 0.0, size.height);
  CGContextScaleCTM(cg, 1.0, -1.0);
  CGContextTranslateCTM(cg, kMargin, kMargin);
  [NSGraphicsContext saveGraphicsState];
  NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:cg flipped:YES];
  // The text view is layer-backed. Draw the same layer unclipped, preserving its
  // coordinate convention so overhang and baseline failures stay visible outside the box.
  [label updateLayer];
  NvAppleFastTextLayer *layer = label.nvFastTextLayer;
  CHECK(layer != nil);
  if (!layer.contentsAreFlipped) {
    CGContextTranslateCTM(cg, 0.0, box.height);
    CGContextScaleCTM(cg, 1.0, -1.0);
  }
  [layer drawInContext:cg];
  [NSGraphicsContext restoreGraphicsState];
  return rep;
}

/// Alpha-channel view of a rendered bitmap (fetched once: the rep's accessors are message sends).
struct Ink {
  const unsigned char *px;
  NSInteger stride, width, height;
  explicit Ink(NSBitmapImageRep *rep)
      : px(rep.bitmapData), stride(rep.bytesPerRow), width(rep.pixelsWide), height(rep.pixelsHigh) {}
  bool at(NSInteger x, NSInteger y) const { return px[y * stride + x * 4 + 3] > 64u; }
};

/// Pixels inked beside or below `box` (see `render_unclipped`). Glyph overhang is tolerated as on
/// the web, where ink overflows the line box: `kSlack` sideways (side bearings), `0.1em` below (a
/// heavy `ç` cedilla), and anything above (a heavy `Ü` diaeresis). A wrapped line still shows: its
/// glyph bodies lie a full line below the box.
int ink_outside(NvAppleStaticTextView *label, Measured box, float font_size) {
  NSBitmapImageRep *rep = render_unclipped(label, box);
  const Ink ink(rep);
  const CGFloat x0 = (kMargin - kSlack) * kScale, x1 = (kMargin + box.width + kSlack) * kScale;
  const CGFloat y1 = (kMargin + box.height + std::max<CGFloat>(kSlack, 0.1 * font_size)) * kScale;
  int outside = 0;
  for (NSInteger y = 0; y < ink.height; ++y) {
    for (NSInteger x = 0; x < ink.width; ++x) {
      const bool inside = x >= x0 && x < x1 && y < y1;
      if (!inside && ink.at(x, y)) ++outside;
    }
  }
  return outside;
}

/// Mounts `pv` exactly as the host does (`attributed_string_for_paragraph` into an
/// `NvLabelTextField` sized to the measured box) and checks it draws nothing outside the box.
void check_fits(const NvTextParagraphView &pv, float max_width, const char *what) {
  const Measured box = measure(pv, max_width);
  CHECK(box.width > 0.0 && box.height > 0.0);
  NvAppleStaticTextView *label = mounted_label(pv, box);
  float font_size = 0.0f;
  for (uint32_t i = 0; i < pv.run_count; ++i) font_size = std::max(font_size, pv.runs[i].font_size);
  const int outside = ink_outside(label, box, font_size);
  const CGSize rawFit = nv::apple::attributed_text_size(label.attributedStringValue, box.width, pv.max_lines);
  const NSSize fit = NSMakeSize(std::ceil(rawFit.width), std::ceil(rawFit.height));
  if (outside != 0 || fit.width > box.width || fit.height > box.height) {
    std::fprintf(stderr, "  clipped: %s (max_width %.1f) box %.1fx%.1f fit %.2fx%.2f, %d px outside\n", what,
                 max_width, box.width, box.height, fit.width, fit.height, outside);
  }
  CHECK(outside == 0);
  CHECK(fit.width <= box.width && fit.height <= box.height);
}

/// Ink extent of a rendered box in points from its top-left (`render_unclipped` coordinates).
struct InkBox {
  CGFloat left = INFINITY, right = -INFINITY, top = INFINITY, bottom = -INFINITY;
};

/// One band of inked rows per line of `H`s in `rep` (at `kScale`, its box `margin` points in from
/// the top-left): `top` is the cap top, `bottom` the baseline, in points from the box's top-left.
std::vector<InkBox> ink_lines(NSBitmapImageRep *rep, CGFloat margin) {
  const Ink ink(rep);
  std::vector<InkBox> lines;
  bool inLine = false;
  for (NSInteger y = 0; y <= ink.height; ++y) {
    NSInteger left = -1, right = -1;
    for (NSInteger x = 0; y < ink.height && x < ink.width; ++x) {
      if (!ink.at(x, y)) continue;
      if (left < 0) left = x;
      right = x;
    }
    const CGFloat row = static_cast<CGFloat>(y) / kScale - margin;
    if (left >= 0) {
      if (!inLine) lines.push_back(InkBox{INFINITY, -INFINITY, row, row});
      inLine = true;
      InkBox &line = lines.back();
      line.left = std::min(line.left, static_cast<CGFloat>(left) / kScale - margin);
      line.right = std::max(line.right, static_cast<CGFloat>(right + 1) / kScale - margin);
      line.bottom = row + 1.0 / kScale;
    } else {
      inLine = false;
    }
  }
  return lines;
}

std::vector<InkBox> ink_lines(NvAppleStaticTextView *label, Measured box) { return ink_lines(render_unclipped(label, box), kMargin); }

NvTextRun h_run(uint32_t offset, uint32_t length, float size, uint16_t weight, float line_height) {
  NvTextRun run = run_for(std::string_view{}, size, weight, 0.0f);
  run.text_off = offset;
  run.text_len = length;
  run.line_height = line_height;
  run.line_height_unit = NV_LINE_HEIGHT_POINTS;
  run.node_id = 7u + offset;
  return run;
}

/// Each line of an `H`-only paragraph sits where CSS puts it (CSS 2.1 §10.8.1 half-leading): line
/// `i`'s baseline at `i * line_height` + the largest `(line_height - (ascent + descent)) / 2 +
/// ascent` among its fonts, the cap top `capHeight` above, within half a device pixel plus
/// antialiasing (`check_cap_top = false` when the last line ends in an ellipsis). The measured box
/// holds exactly `lines` line heights.
void check_lines(const char *what, const NvTextParagraphView &pv, float max_width, size_t lines, bool check_cap_top = true) {
  const Measured box = measure(pv, max_width);
  const CGFloat height = pv.runs[0].line_height;
  CHECK(box.height == std::ceil(height * static_cast<CGFloat>(lines)));
  CGFloat baseline = 0.0, cap = 0.0;
  for (uint32_t i = 0; i < pv.run_count; ++i) {
    NSFont *font = nv::apple::platform_font(pv.runs[i].font_size, pv.runs[i].font_weight, false);
    baseline = std::max(baseline, (height - (font.ascender - font.descender)) * 0.5 + font.ascender);
    cap = std::max(cap, font.capHeight);
  }
  const std::vector<InkBox> drawn = ink_lines(mounted_label(pv, box), box);
  bool placed = drawn.size() == lines;
  for (size_t i = 0; placed && i < lines; ++i) {
    const CGFloat expected = static_cast<CGFloat>(i) * height + baseline;
    placed = std::fabs(drawn[i].bottom - expected) <= 0.75 &&
             (!check_cap_top || (i + 1 < lines) || std::fabs(drawn[i].top - (expected - cap)) <= 0.75);
    if (!placed) {
      std::fprintf(stderr, "  off-center: %s line %zu: ink %.2f..%.2f, CSS cap top %.2f baseline %.2f\n", what, i,
                   drawn[i].top, drawn[i].bottom, expected - cap, expected);
    }
  }
  if (drawn.size() != lines) std::fprintf(stderr, "  %s: %zu ink lines, expected %zu\n", what, drawn.size(), lines);
  CHECK(placed);
}

/// The runtime's hit test agrees with the drawn ink of a lone `H` in a `box_width` box: the glyph's
/// center hits its run; the alignment gap beside it and the half-leading above it miss.
void check_hit_matches_ink(uint8_t align, float size, float line_height, float box_width) {
  const NvTextRun run = h_run(0u, 1u, size, 600u, line_height);
  NvTextParagraphView pv = paragraph("H", &run, 1u, align, NV_WHITE_SPACE_NO_WRAP);
  const Measured box{box_width, measure(pv, INFINITY).height};
  const std::vector<InkBox> drawn = ink_lines(mounted_label(pv, box), box);
  CHECK(drawn.size() == 1u);
  if (drawn.size() != 1u) return;
  const InkBox ink = drawn[0];
  const auto hit = [&](CGFloat x, CGFloat y) {
    return nv::apple::native_paragraph_hit_test(nullptr, &pv, box_width, static_cast<float>(x), static_cast<float>(y));
  };
  const CGFloat midY = (ink.top + ink.bottom) * 0.5;
  const bool center = hit((ink.left + ink.right) * 0.5, midY) == run.node_id;
  const bool gap = ink.left < 3.0 || hit(ink.left * 0.5, midY) == 0u;
  NSFont *font = nv::apple::platform_font(size, 600u, false);
  const CGFloat contentTop = ink.bottom - font.ascender;  // CSS inline box top
  const bool above = contentTop < 2.0 || hit((ink.left + ink.right) * 0.5, contentTop * 0.5) == 0u;
  if (!(center && gap && above)) {
    std::fprintf(stderr, "  hit-test vs ink: align%u %.0fpt line-height %.1f box %.0f: ink x %.2f..%.2f y %.2f..%.2f "
                 "center %d gap %d above %d\n", align, size, line_height, box_width, ink.left, ink.right, ink.top,
                 ink.bottom, center, gap, above);
  }
  CHECK(center && gap && above);
}

/// A selectable label's text stays put when selection starts: with the field editor drawing it
/// (empty selection, so no highlight), the label shows the same lines, as many (`max_lines`
/// included), at the same places, as its cell drew before.
void check_editor_matches_cell(const char *what, const NvTextParagraphView &pv, float max_width) {
  const Measured box = measure(pv, max_width);
  NvAppleStaticTextView *label = mounted_label(pv, box);
  label.nvSelectable = YES;
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, box.width + 40.0, box.height + 40.0)
                                                 styleMask:NSWindowStyleMaskTitled  // can take focus
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  NSView *content = [[NSView alloc] initWithFrame:window.contentView.bounds];
  window.contentView = content;
  label.frame = NSMakeRect(20.0, 20.0, box.width, box.height);
  [content addSubview:label];
  const auto render = [&] {
    [window.contentView layoutSubtreeIfNeeded];
    NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr
                                                                    pixelsWide:static_cast<NSInteger>(std::ceil(box.width)) * kScale
                                                                    pixelsHigh:static_cast<NSInteger>(std::ceil(box.height)) * kScale
                                                                 bitsPerSample:8
                                                               samplesPerPixel:4
                                                                      hasAlpha:YES
                                                                      isPlanar:NO
                                                                colorSpaceName:NSDeviceRGBColorSpace
                                                                   bytesPerRow:0
                                                                  bitsPerPixel:0];
    rep.size = NSMakeSize(std::ceil(box.width), std::ceil(box.height));
    [label cacheDisplayInRect:label.bounds toBitmapImageRep:rep];
    return ink_lines(rep, 0.0);
  };
  const std::vector<InkBox> cell = render();
  NSTextView *editor = [label nvBeginTextSelection];
  CHECK(editor != nil && label.nvActiveSelectionEditor == editor);
  CHECK(window.firstResponder == editor);
  editor.selectedRange = NSMakeRange(0u, 0u);
  const std::vector<InkBox> edited = render();
  bool same = editor != nil && cell.size() == edited.size() && !cell.empty();
  for (size_t i = 0; same && i < cell.size(); ++i) {
    same = std::fabs(cell[i].top - edited[i].top) <= 0.5 && std::fabs(cell[i].bottom - edited[i].bottom) <= 0.5 &&
           std::fabs(cell[i].left - edited[i].left) <= 0.5 && std::fabs(cell[i].right - edited[i].right) <= 0.5;
  }
  if (!same) {
    std::fprintf(stderr, "  field editor moved text: %s: cell %zu line(s), editor %zu line(s)\n", what, cell.size(),
                 edited.size());
    for (size_t i = 0; i < std::max(cell.size(), edited.size()); ++i) {
      const InkBox c = i < cell.size() ? cell[i] : InkBox{}, e = i < edited.size() ? edited[i] : InkBox{};
      std::fprintf(stderr, "    line %zu: cell x %.1f..%.1f y %.1f..%.1f  editor x %.1f..%.1f y %.1f..%.1f\n", i,
                   c.left, c.right, c.top, c.bottom, e.left, e.right, e.top, e.bottom);
    }
  }
  CHECK(same);
  [window makeFirstResponder:nil];
  [window close];
}

/// A text input draws its value where a web `<input>` does: from the content box's left edge (CSS
/// border + padding), the line's content area vertically centered in the content box; editing
/// (the field editor) keeps it there. `content` is relative to the field's bounds.
void check_input_text_in_content_box(float size, NSRect frame, NSRect content) {
  NSTextField *input = nv::text_input::apple::make_input_field(false);
  NSFont *font = nv::apple::platform_font(size, 400u, false);
  input.font = font;
  input.textColor = NSColor.blackColor;
  input.stringValue = @"HHH";
  nv::text_input::apple::TextInputProps props{};
  props.value = "HHH";
  nv::text_input::apple::apply_text_input_props(input, props, true);
  NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, frame.size.width + 40.0, frame.size.height + 40.0)
                                                 styleMask:NSWindowStyleMaskTitled  // can take focus
                                                   backing:NSBackingStoreBuffered
                                                     defer:NO];
  window.releasedWhenClosed = NO;
  window.contentView = [[NSView alloc] initWithFrame:window.contentView.bounds];
  input.frame = NSOffsetRect(frame, 20.0, 20.0);
  [window.contentView addSubview:input];
  [(id<NvContentBoxView>)input setNvContentBox:content];
  // The secure variant lays out the same rect.
  NSTextField *secure = nv::text_input::apple::make_input_field(true);
  secure.font = font;
  nv::text_input::apple::apply_text_input_props(secure, props, true);
  [(id<NvContentBoxView>)secure setNvContentBox:content];
  const NSRect bounds = NSMakeRect(0, 0, frame.size.width, frame.size.height);
  CHECK(NSEqualRects([secure.cell drawingRectForBounds:bounds], [input.cell drawingRectForBounds:bounds]));
  const CGFloat baseline = NSMidY(content) - (font.ascender - font.descender) * 0.5 + font.ascender;
  const auto placed = [&](const char *state, const std::vector<InkBox> &ink) {
    const bool ok = ink.size() == 1u && ink[0].left >= NSMinX(content) && ink[0].left <= NSMinX(content) + 1.5 &&
                    std::fabs(ink[0].bottom - baseline) <= 0.75 && std::fabs(ink[0].top - (baseline - font.capHeight)) <= 0.75;
    if (!ok) {
      std::fprintf(stderr, "  input text off its content box (%s, %.0fpt, box %.0f,%.0f %.0fx%.0f): %zu line(s)", state,
                   size, NSMinX(content), NSMinY(content), content.size.width, content.size.height, ink.size());
      if (!ink.empty()) {
        std::fprintf(stderr, " ink x %.2f.. y %.2f..%.2f, CSS x %.2f cap top %.2f baseline %.2f", ink[0].left, ink[0].top,
                     ink[0].bottom, NSMinX(content), baseline - font.capHeight, baseline);
      }
      std::fprintf(stderr, "\n");
    }
    CHECK(ok);
  };
  placed("drawn", ink_lines(render_view(input), 0.0));
  CHECK([window makeFirstResponder:input]);
  [input selectText:nil];  // what becoming first responder does in a key window
  NSTextView *editor = (NSTextView *)input.currentEditor;
  CHECK([editor isKindOfClass:[NSTextView class]]);
  editor.insertionPointColor = NSColor.clearColor;
  editor.selectedRange = NSMakeRange(3u, 0u);
  placed("editing", ink_lines(render_view(input), 0.0));
  [window makeFirstResponder:nil];
  [window close];
}

void check_off_main_thread_handoff_and_reuse() {
  [NvAppleTextLayout clearSharedCache];
  [NvAppleTextLayout resetCacheStats];

  constexpr std::string_view kText = "Off-main-thread layout handoff paragraph with truncation check";
  const NvTextRun run = run_for(kText, 15.0f, 500u, 0.0f);
  NvTextParagraphView pv = paragraph(kText, &run, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL);
  pv.max_lines = 2u;

  // Measure on a background thread (off-main-thread text layout).
  __block Measured measured{0.0, 0.0};
  dispatch_semaphore_t done = dispatch_semaphore_create(0);
  dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
    measured = measure(pv, 140.0f);
    dispatch_semaphore_signal(done);
  });
  CHECK(dispatch_semaphore_wait(done, dispatch_time(DISPATCH_TIME_NOW, 10LL * NSEC_PER_SEC)) == 0);
  CHECK(measured.width > 0.0 && measured.height > 0.0);

  uint64_t hitsAfterMeasure = 0, missesAfterMeasure = 0;
  NSUInteger entriesAfterMeasure = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsAfterMeasure misses:&missesAfterMeasure entries:&entriesAfterMeasure];
  CHECK(missesAfterMeasure == 1u);
  CHECK(entriesAfterMeasure == 1u);

  // First draw on the main thread at the measured width must reuse the handed-off layout (hit, no new miss).
  NvAppleStaticTextView *label = mounted_label(pv, measured);
  (void)render_unclipped(label, measured);
  uint64_t hitsAfterDraw = 0, missesAfterDraw = 0;
  NSUInteger entriesAfterDraw = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsAfterDraw misses:&missesAfterDraw entries:&entriesAfterDraw];
  CHECK(hitsAfterDraw > hitsAfterMeasure);
  CHECK(missesAfterDraw == missesAfterMeasure);

  // Unconstrained max-content measure hands off cleanly to a single-line draw at its measured width.
  constexpr std::string_view kSingle = "Unconstrained handoff";
  const NvTextRun singleRun = run_for(kSingle, 14.0f, 400u, 0.0f);
  const NvTextParagraphView singlePv = paragraph(kSingle, &singleRun, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NO_WRAP);
  const Measured singleBox = measure(singlePv, INFINITY);
  uint64_t hitsBeforeSingle = 0, missesBeforeSingle = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsBeforeSingle misses:&missesBeforeSingle entries:nullptr];
  NvAppleStaticTextView *singleLabel = mounted_label(singlePv, singleBox);
  singleLabel.nvSelectable = YES;
  (void)render_unclipped(singleLabel, singleBox);
  uint64_t hitsAfterSingle = 0, missesAfterSingle = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsAfterSingle misses:&missesAfterSingle entries:nullptr];
  // Second redraw of the same tight-fit label at the same width must hit the cell's per-view
  // cache without touching shared_cache (zero additional hits or misses).
  (void)render_unclipped(singleLabel, singleBox);
  uint64_t hitsAfterRedraw = 0, missesAfterRedraw = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsAfterRedraw misses:&missesAfterRedraw entries:nullptr];
  CHECK(hitsAfterRedraw == hitsAfterSingle);
  CHECK(missesAfterRedraw == missesAfterSingle);

  // Tight-fit width boundary: a layout whose ink width exceeds the requested box by 0.4pt must NOT
  // tight-fit reuse (no +0.5pt slack that would skip wrapping and overflow the box).
  [NvAppleTextLayout clearSharedCache];
  [NvAppleTextLayout resetCacheStats];
  constexpr std::string_view kNarrow = "Tight fit width boundary check";
  const NvTextRun narrowRun = run_for(kNarrow, 14.0f, 400u, 0.0f);
  const NvTextParagraphView narrowPv = paragraph(kNarrow, &narrowRun, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL);
  NSAttributedString *narrowAttr = nv::apple::attributed_string_for_paragraph(narrowPv);
  NvAppleTextLayout *unconstrained = [NvAppleTextLayout cachedLayoutForText:narrowAttr width:CGFLOAT_MAX maxLines:0u];
  CHECK(unconstrained.size.width > 20.0);
  uint64_t hitsBeforeNarrow = 0, missesBeforeNarrow = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsBeforeNarrow misses:&missesBeforeNarrow entries:nullptr];
  const CGFloat slightlyTighter = unconstrained.size.width - 0.4;
  NvAppleTextLayout *wrappedLayout = [NvAppleTextLayout cachedLayoutForText:narrowAttr width:slightlyTighter maxLines:0u];
  uint64_t hitsAfterNarrow = 0, missesAfterNarrow = 0;
  [NvAppleTextLayout getCacheStatsHits:&hitsAfterNarrow misses:&missesAfterNarrow entries:nullptr];
  CHECK(wrappedLayout != unconstrained);
  CHECK(hitsAfterNarrow == hitsBeforeNarrow);
  CHECK(missesAfterNarrow == missesBeforeNarrow + 1u);
  CHECK(wrappedLayout.size.height > unconstrained.size.height);

  // RTL Arabic & Hebrew natural-direction paragraphs must NEVER tight-fit reuse an unconstrained
  // layout in a wider box, and their ink must sit on the right half of the wider box.
  for (const std::string_view rtlText : {std::string_view{"مرحبا بالعالم"}, std::string_view{"שלום עולם"}}) {
    [NvAppleTextLayout clearSharedCache];
    [NvAppleTextLayout resetCacheStats];
    const NvTextRun rtlRun = run_for(rtlText, 15.0f, 400u, 0.0f);
    NvTextParagraphView rtlPv = paragraph(rtlText, &rtlRun, 1u, NV_TEXT_ALIGN_START, NV_WHITE_SPACE_NORMAL);
    rtlPv.base_direction = NV_BASE_DIR_AUTO;
    const Measured rtlNatural = measure(rtlPv, INFINITY);
    CHECK(rtlNatural.width > 10.0 && rtlNatural.width < 220.0);
    const Measured widerBox{260.0, rtlNatural.height};
    uint64_t hitsBeforeRtl = 0, missesBeforeRtl = 0;
    [NvAppleTextLayout getCacheStatsHits:&hitsBeforeRtl misses:&missesBeforeRtl entries:nullptr];
    NSAttributedString *rtlAttr = nv::apple::attributed_string_for_paragraph(rtlPv);
    NvAppleTextLayout *rtlWiderLayout =
        [NvAppleTextLayout cachedLayoutForText:rtlAttr width:widerBox.width maxLines:0u];
    CHECK(rtlWiderLayout != nil);
    uint64_t hitsAfterRtl = 0, missesAfterRtl = 0;
    [NvAppleTextLayout getCacheStatsHits:&hitsAfterRtl misses:&missesAfterRtl entries:nullptr];
    CHECK(hitsAfterRtl == hitsBeforeRtl);
    CHECK(missesAfterRtl == missesBeforeRtl + 1u);
    // Live draw (including the single-line fast path) must place RTL ink on the right half.
    NvAppleStaticTextView *rtlLabel = mounted_label(rtlPv, widerBox);
    const std::vector<InkBox> rtlInk = ink_lines(rtlLabel, widerBox);
    CHECK(rtlInk.size() == 1u);
    if (rtlInk.size() == 1u) {
      CHECK(rtlInk[0].left > 100.0);
      CHECK(rtlInk[0].right >= widerBox.width - 6.0);
    }
  }

  // Concurrent off-main-thread CoreText measurement (including italic oblique fallback) + main-thread
  // draw & hit-test stress test (must be thread-safe under ASan/UBSan without AppKit TextKit 1).
  [NvAppleTextLayout clearSharedCache];
  constexpr std::string_view kStress = "Concurrent CoreText italic layout stress check";
  NvTextRun italicRun = run_for(kStress, 15.0f, 500u, 0.0f);
  italicRun.font_style = NV_FONT_STYLE_ITALIC;
  italicRun.node_id = 42u;
  const NvTextParagraphView stressPv = paragraph(kStress, &italicRun, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL);
  dispatch_group_t grp = dispatch_group_create();
  for (int t = 0; t < 4; ++t) {
    dispatch_group_async(grp, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
      for (int i = 0; i < 20; ++i) {
        const Measured m = measure(stressPv, 120.0f + static_cast<float>(i % 4) * 20.0f);
        CHECK(m.width > 0.0 && m.height > 0.0);
      }
    });
  }
  const Measured stressBox = measure(stressPv, 140.0f);
  NvAppleStaticTextView *stressLabel = mounted_label(stressPv, stressBox);
  for (int i = 0; i < 10; ++i) {
    (void)render_unclipped(stressLabel, stressBox);
    (void)nv::apple::native_paragraph_hit_test(nullptr, &stressPv, static_cast<float>(stressBox.width), 10.0f, 8.0f);
  }
  CHECK(dispatch_group_wait(grp, dispatch_time(DISPATCH_TIME_NOW, 15LL * NSEC_PER_SEC)) == 0);
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    // The kitchen-sink labels that clipped under `NSTextFieldCell`'s private insets, plus
    // punctuation, digits, hyphens, and accents.
    constexpr std::string_view kStrings[] = {
        "Compact", "Comfortable", "Spacious", "Danger", "Accent", "Success", "Pseudo", "Inspector", "en-US",
        "de-DE", "10", "8", "Theme: Auto", "Reduced Motion: OFF", "Binary Snapshot Ready",
        "Motion, Graphics & Resilience", "Ünïcödé façade", "WWW iii 000",
    };
    constexpr uint8_t kAligns[] = {NV_TEXT_ALIGN_LEFT, NV_TEXT_ALIGN_CENTER, NV_TEXT_ALIGN_RIGHT,
                                   NV_TEXT_ALIGN_START, NV_TEXT_ALIGN_END, NV_TEXT_ALIGN_JUSTIFY};
    int cases = 0;
    for (const std::string_view text : kStrings) {
      for (const uint16_t weight : {100u, 400u, 600u, 900u}) {
        for (const float size : {9.0f, 11.0f, 13.0f, 17.0f, 26.0f}) {
          for (const uint8_t align : kAligns) {
            for (const float spacing : {0.0f, 1.5f}) {
              for (const uint8_t ws : {uint8_t{NV_WHITE_SPACE_NORMAL}, uint8_t{NV_WHITE_SPACE_NO_WRAP}}) {
                const NvTextRun run = run_for(text, size, weight, spacing);
                const NvTextParagraphView pv = paragraph(text, &run, 1u, align, ws);
                char what[160];
                std::snprintf(what, sizeof what, "\"%.*s\" w%u %.0fpt align%u ls%.1f ws%u",
                              static_cast<int>(text.size()), text.data(), weight, size, align, spacing, ws);
                // Shrink-to-fit (max-content), a definite width that forces wrapping, and the
                // min-content probe (widest word).
                for (const float max_width : {INFINITY, 60.0f, 0.0f}) check_fits(pv, max_width, what);
                cases += 3;
              }
            }
          }
        }
      }
    }

    // Mixed-weight runs in one paragraph (inline bold span) and `max_lines` capping.
    constexpr std::string_view kMixed = "Count badge 128 items";
    NvTextRun mixed[2] = {run_for(kMixed.substr(0, 12), 13.0f, 400u, 0.0f), run_for(kMixed.substr(12), 13.0f, 800u, 0.0f)};
    mixed[1].text_off = 12u;
    for (const uint8_t align : kAligns) {
      NvTextParagraphView pv = paragraph(kMixed, mixed, 2u, align, NV_WHITE_SPACE_NORMAL);
      for (const float max_width : {INFINITY, 70.0f, 0.0f}) check_fits(pv, max_width, "mixed weights");
      pv.max_lines = 2u;
      for (const float max_width : {INFINITY, 50.0f}) check_fits(pv, max_width, "mixed weights, max_lines 2");
      cases += 5;
    }

    // Fixed line heights: one line per size x weight x ratio (0.9 overflows its line box evenly).
    for (const float size : {11.0f, 13.0f, 15.0f, 20.0f, 32.0f}) {
      for (const uint16_t weight : {400u, 600u, 800u}) {
        for (const float ratio : {0.9f, 1.2f, 1.5f, 2.0f, 3.0f}) {
          const NvTextRun run = h_run(0u, 1u, size, weight, std::round(size * ratio * 2.0f) / 2.0f);
          check_lines("one H", paragraph("H", &run, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL), INFINITY, 1u);
          cases += 1;
        }
      }
    }
    // Every line of a paragraph, soft-wrapped and hard-broken, also capped by `max_lines`.
    for (const float ratio : {1.2f, 2.0f, 3.0f}) {
      const float lh = std::round(15.0f * ratio * 2.0f) / 2.0f;
      const NvTextRun run = h_run(0u, 5u, 15.0f, 600u, lh);
      NvTextParagraphView wrapped = paragraph("H H H", &run, 1u, NV_TEXT_ALIGN_CENTER, NV_WHITE_SPACE_NORMAL);
      check_lines("soft-wrapped", wrapped, 0.0f, 3u);  // min-content: one H per line
      check_lines("hard-broken", paragraph("H\nH\nH", &run, 1u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_PRE), INFINITY, 3u);
      wrapped.max_lines = 2u;
      check_lines("max_lines 2", wrapped, 0.0f, 2u, false);
      cases += 3;
    }
    // Mixed sizes on one line share one CSS baseline.
    {
      const NvTextRun mixed[2] = {h_run(0u, 2u, 13.0f, 400u, 40.0f), h_run(2u, 1u, 26.0f, 800u, 40.0f)};
      check_lines("mixed sizes", paragraph("H H", mixed, 2u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL), INFINITY, 1u);
      cases += 1;
    }
    // Hit-testing agrees with the drawn ink: alignment within a wider box, lifted fixed lines.
    for (const uint8_t align : {uint8_t{NV_TEXT_ALIGN_LEFT}, uint8_t{NV_TEXT_ALIGN_CENTER}, uint8_t{NV_TEXT_ALIGN_RIGHT}}) {
      for (const float ratio : {1.2f, 3.0f}) {
        check_hit_matches_ink(align, 15.0f, 15.0f * ratio, 120.0f);
        cases += 1;
      }
    }

    // Selecting a label hands its text to the field editor without moving or uncapping it.
    for (const float ratio : {1.2f, 2.4f}) {
      const float lh = std::round(15.0f * ratio * 2.0f) / 2.0f;
      const NvTextRun run = h_run(0u, 7u, 15.0f, 600u, lh);
      NvTextParagraphView pv = paragraph("H H H H", &run, 1u, NV_TEXT_ALIGN_CENTER, NV_WHITE_SPACE_NORMAL);
      check_editor_matches_cell("wrapped, centered", pv, 0.0f);
      pv.max_lines = 2u;
      check_editor_matches_cell("max_lines 2", pv, 0.0f);
      const NvTextRun mixed[2] = {h_run(0u, 2u, 13.0f, 400u, lh * 1.5f), h_run(2u, 1u, 26.0f, 800u, lh * 1.5f)};
      check_editor_matches_cell("mixed sizes", paragraph("H H", mixed, 2u, NV_TEXT_ALIGN_LEFT, NV_WHITE_SPACE_NORMAL),
                                INFINITY);
      cases += 3;
    }

    // Text inputs: border 1 + padding (12, 8) as `nativeview_ui::Input`, a taller box, no padding at all.
    for (const float size : {13.0f, 15.0f, 20.0f}) {
      check_input_text_in_content_box(size, NSMakeRect(0, 0, 220, 44), NSMakeRect(13, 9, 194, 26));
      check_input_text_in_content_box(size, NSMakeRect(0, 0, 220, 64), NSMakeRect(13, 9, 194, 46));
      check_input_text_in_content_box(size, NSMakeRect(0, 0, 220, 30), NSMakeRect(0, 0, 220, 30));
      cases += 3;
    }

    // Off-main-thread layout handoff, sensitive-input cache isolation, memory pressure, and live Dynamic Type invalidation.
    check_off_main_thread_handoff_and_reuse();
    run_text_lifecycle_tests();
    cases += 5;

    std::printf("macos_text_fit_test: %s (%d case(s), %d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", cases,
                g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}

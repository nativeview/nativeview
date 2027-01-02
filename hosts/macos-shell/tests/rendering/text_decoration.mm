// Color, thickness and offset of text lines: what the passive text layer paints, what the editor of
// a selection paints, and lines that reach past the box of the text.

#import <AppKit/AppKit.h>
#import <nv/apple/mac_label_field.h>
#import <nv/apple/text_core.h>
#import <nv/apple/text_fast_path.h>
#import <nv/macos_shell/testing/harness.hpp>

#include <cmath>
#include <cstdio>
#include <fstream>
#include <sstream>
#include <string>
#include <string_view>
#include <vector>

namespace {

constexpr uint32_t kBlack = 0xFF000000u, kRed = 0xFF0000FFu;
constexpr NSInteger kScale = 2;

NvTextRun make_run(uint8_t lines, uint8_t style = NV_TEXT_DECORATION_STYLE_SOLID) {
  NvTextRun run{};
  run.color = kBlack;
  run.font_size = 20.0f;
  run.font_weight = 400u;
  run.text_decoration = lines;
  run.text_decoration_style = style;
  run.text_decoration_set = NV_TEXT_DECORATION_SET_COLOR;
  run.text_decoration_color = kRed;
  return run;
}

NvTextRun with_thickness(NvTextRun run, float points) {
  run.text_decoration_set |= NV_TEXT_DECORATION_SET_THICKNESS;
  run.text_decoration_thickness = points;
  return run;
}

NvTextRun with_offset(NvTextRun run, float points) {
  run.text_decoration_set |= NV_TEXT_DECORATION_SET_OFFSET;
  run.text_underline_offset = points;
  return run;
}

NSAttributedString *attributed(std::string_view text, NvTextRun run) {
  run.text_off = 0u;
  run.text_len = static_cast<uint32_t>(text.size());
  NvTextParagraphView para{};
  para.text = NvStrSlice{reinterpret_cast<const uint8_t *>(text.data()), text.size()};
  para.runs = &run;
  para.run_count = 1u;
  return nv_apple_text_ns_paragraph(&para, false, true, nullptr, nullptr);
}

NvAppleStaticTextView *label(NSAttributedString *text, CGSize size) {
  NvAppleStaticTextView *v = [[NvAppleStaticTextView alloc] initWithFrame:NSMakeRect(10, 10, size.width, size.height)];
  v.nvSelectable = YES;
  v.attributedStringValue = text;
  return v;
}

/// Half-open spans of rows with red in them, in device pixels.
struct Span { NSInteger top, bottom; };
std::vector<Span> red_spans(NSBitmapImageRep *rep) {
  std::vector<Span> spans;
  bool inside = false;
  for (NSInteger y = 0; y < rep.pixelsHigh; ++y) {
    bool red = false;
    for (NSInteger x = 0; x < rep.pixelsWide && !red; ++x) {
      NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      red = c.alphaComponent > 0.5 && c.redComponent > 0.7 && c.greenComponent < 0.3 && c.blueComponent < 0.3;
    }
    if (red && !inside) spans.push_back(Span{y, y});
    if (red) spans.back().bottom = y + 1;
    inside = red;
  }
  return spans;
}

NSBitmapImageRep *capture(NSView *view) {
  const CGSize size = view.bounds.size;
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc]
      initWithBitmapDataPlanes:nullptr pixelsWide:static_cast<NSInteger>(size.width) * kScale
                    pixelsHigh:static_cast<NSInteger>(size.height) * kScale bitsPerSample:8 samplesPerPixel:4
                      hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
  rep.size = size;
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

bool near_px(CGFloat points, NSInteger pixels) { return std::fabs(points * kScale - static_cast<CGFloat>(pixels)) <= 1.5; }

CGFloat baseline_of(NSAttributedString *text) {
  return CTFontGetAscent((__bridge CTFontRef)[text attribute:NSFontAttributeName atIndex:0u effectiveRange:nullptr]);
}

/// The red rows of `text` at rest and while it holds the selection.
struct Both { std::vector<Span> rest, selecting; };
Both paint_both(NSAttributedString *text, CGSize size) {
  NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 480, 360) styleMask:NSWindowStyleMaskTitled
                                                backing:NSBackingStoreBuffered defer:NO];
  win.releasedWhenClosed = NO;
  NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 480, 360)];
  win.contentView = root;
  NvAppleStaticTextView *v = label(text, size);
  [root addSubview:v];
  Both out;
  out.rest = red_spans(capture(v));
  NSTextView *editor = [v nvBeginTextSelection];
  CHECK(editor != nil);
  editor.selectedRange = NSMakeRange(0, 0);
  out.selecting = red_spans(capture(v));
  [v nvEndTextSelection];
  [win close];
  return out;
}

void check_same(const Both &b, const char *label_name = "") {
  CHECK(b.rest.size() == b.selecting.size());
  for (size_t i = 0u; i < std::min(b.rest.size(), b.selecting.size()); ++i) {
    if (std::labs(b.rest[i].top - b.selecting[i].top) > 2 ||
        std::labs(b.rest[i].bottom - b.selecting[i].bottom) > 2) {
      std::fprintf(stderr, "check_same(%s)[%zu]: rest=[%ld,%ld) selecting=[%ld,%ld)\n",
                   label_name, i, static_cast<long>(b.rest[i].top), static_cast<long>(b.rest[i].bottom),
                   static_cast<long>(b.selecting[i].top), static_cast<long>(b.selecting[i].bottom));
    }
    CHECK(std::labs(b.rest[i].top - b.selecting[i].top) <= 2);
    CHECK(std::labs(b.rest[i].bottom - b.selecting[i].bottom) <= 2);
  }
}

void test_color_alone_stays_with_the_system() {
  NSAttributedString *text = attributed("MMMM", make_run(NV_TEXT_DECORATION_UNDERLINE | NV_TEXT_DECORATION_LINE_THROUGH));
  NSDictionary *attrs = [text attributesAtIndex:0u effectiveRange:nullptr];
  CHECK([attrs[NSUnderlineStyleAttributeName] integerValue] == NSUnderlineStyleSingle);
  CHECK([attrs[NSStrikethroughStyleAttributeName] integerValue] == NSUnderlineStyleSingle);
  for (NSAttributedStringKey key in @[NSUnderlineColorAttributeName, NSStrikethroughColorAttributeName]) {
    NSColor *c = [attrs[key] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
    CHECK(c != nil && c.redComponent > 0.99 && c.greenComponent < 0.01);
  }
  const Both b = paint_both(text, CGSizeMake(120.0, 40.0));
  CHECK(b.rest.size() == 2u);
  check_same(b);

  // Without a color the line follows the text.
  NvTextRun plain = make_run(NV_TEXT_DECORATION_UNDERLINE);
  plain.text_decoration_set = 0u;
  NSDictionary *none = [attributed("MMMM", plain) attributesAtIndex:0u effectiveRange:nullptr];
  CHECK(none[NSUnderlineStyleAttributeName] != nil && none[NSUnderlineColorAttributeName] == nil);
  plain.color = kRed;
  plain = with_offset(plain, 3.0f);
  CHECK(red_spans(capture(label(attributed("iiii", plain), CGSizeMake(120.0, 40.0)))).size() >= 1u);
}

void test_thickness_and_offset() {
  NSAttributedString *text = attributed("MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 4.0f), 2.0f));
  CHECK([text attribute:NSUnderlineStyleAttributeName atIndex:0u effectiveRange:nullptr] == nil);
  const CGFloat base = baseline_of(text);
  const Both b = paint_both(text, CGSizeMake(120.0, 40.0));
  CHECK(b.rest.size() == 1u);
  if (b.rest.size() == 1u) {
    CHECK(b.rest[0].bottom - b.rest[0].top == 4 * kScale);
    CHECK(near_px(base + 2.0, b.rest[0].top));
  }
  check_same(b);

  // A negative offset lifts the line into the text.
  const std::vector<Span> lifted = red_spans(capture(label(
      attributed("iiii", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 4.0f), -4.0f)), CGSizeMake(120.0, 40.0))));
  CHECK(lifted.size() == 1u && near_px(base - 4.0, lifted[0].top));

  // Zero is one pixel of the device.
  const std::vector<Span> hair = red_spans(capture(label(
      attributed("MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 0.0f), 2.0f)), CGSizeMake(120.0, 40.0))));
  CHECK(hair.size() == 1u && hair[0].bottom - hair[0].top == 1);
}

void test_strike_double_and_lines_of_a_paragraph() {
  const Both thin = paint_both(attributed("MMMM", make_run(NV_TEXT_DECORATION_LINE_THROUGH)), CGSizeMake(120.0, 40.0));
  const Both thick = paint_both(attributed("MMMM", with_thickness(make_run(NV_TEXT_DECORATION_LINE_THROUGH), 5.0f)), CGSizeMake(120.0, 40.0));
  CHECK(thin.rest.size() == 1u && thick.rest.size() == 1u);
  if (thin.rest.size() == 1u && thick.rest.size() == 1u) {
    CHECK(thick.rest[0].bottom - thick.rest[0].top == 5 * kScale);
    CHECK(std::labs((thin.rest[0].top + thin.rest[0].bottom) - (thick.rest[0].top + thick.rest[0].bottom)) <= 2);
  }
  check_same(thick);

  const Both twice = paint_both(
      attributed("MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE, NV_TEXT_DECORATION_STYLE_DOUBLE), 2.0f), 2.0f)),
      CGSizeMake(120.0, 40.0));
  CHECK(twice.rest.size() == 2u);
  if (twice.rest.size() == 2u) CHECK(twice.rest[1].top - twice.rest[0].top == 3 * kScale);
  check_same(twice);

  const Both wrapped = paint_both(
      attributed("MMMM MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 2.0f), 2.0f)), CGSizeMake(90.0, 60.0));
  CHECK(wrapped.rest.size() == 2u);
  check_same(wrapped);
}

void test_a_line_below_the_box_is_not_cut() {
  NSAttributedString *text = attributed("MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 2.0f), 10.0f));
  const CGSize size = CGSizeMake(120.0, 24.0);
  NvAppleStaticTextView *v = label(text, size);
  CALayer *layer = v.layer;
  layer.contentsScale = kScale;
  [layer display];
  CGImageRef image = (__bridge CGImageRef)layer.contents;
  CHECK(image != nullptr && [layer.contentsGravity isEqualToString:kCAGravityCenter]);
  if (image != nullptr) {
    // The image is larger than the box by the same amount above and below it.
    const NSInteger extra = static_cast<NSInteger>(CGImageGetHeight(image)) - static_cast<NSInteger>(size.height) * kScale;
    CHECK(extra > 0 && extra % 2 == 0);
    const std::vector<Span> spans = red_spans([[NSBitmapImageRep alloc] initWithCGImage:image]);
    CHECK(spans.size() == 1u && spans[0].bottom - spans[0].top == 2 * kScale);
    if (spans.size() == 1u) CHECK(near_px(baseline_of(text) + 10.0 + extra / 2.0 / kScale, spans[0].top));
  }
  // A text that hides its overflow cuts the line.
  layer.masksToBounds = YES;
  [layer display];
  image = (__bridge CGImageRef)layer.contents;
  CHECK(image != nullptr && CGImageGetHeight(image) == static_cast<size_t>(size.height) * kScale);
}

void test_line_behind_glyphs_and_line_through_above() {
  // White "MMMM" with red 4pt underline at negative offset (-8pt) vs 4pt line-through:
  // glyphs must paint OVER the underline and UNDER the line-through, both at rest and while selecting.
  constexpr uint32_t kWhite = 0xFFFFFFFFu;
  auto count_white = [](NSBitmapImageRep *rep, NSInteger row) -> NSInteger {
    NSInteger n = 0;
    for (NSInteger x = 0; x < rep.pixelsWide; ++x) {
      NSColor *c = [[rep colorAtX:x y:row] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      if (c.alphaComponent > 0.7 && c.redComponent > 0.8 && c.greenComponent > 0.8 && c.blueComponent > 0.8) ++n;
    }
    return n;
  };
  for (const bool isStrike : {false, true}) {
    NvTextRun run = with_thickness(make_run(isStrike ? NV_TEXT_DECORATION_LINE_THROUGH : NV_TEXT_DECORATION_UNDERLINE), 4.0f);
    run.color = kWhite;
    if (!isStrike) run = with_offset(run, -8.0f);
    NSAttributedString *text = attributed("MMMM", run);
    NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 480, 360) styleMask:NSWindowStyleMaskTitled
                                                  backing:NSBackingStoreBuffered defer:NO];
    win.releasedWhenClosed = NO;
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 480, 360)];
    win.contentView = root;
    NvAppleStaticTextView *v = label(text, CGSizeMake(140.0, 40.0));
    [root addSubview:v];
    for (const bool selecting : {false, true}) {
      if (selecting) {
        NSTextView *ed = [v nvBeginTextSelection];
        CHECK(ed != nil);
        ed.selectedRange = NSMakeRange(0, 0);
      }
      NSBitmapImageRep *rep = capture(v);
      const std::vector<Span> spans = red_spans(rep);
      CHECK(spans.size() == 1u);
      if (spans.size() == 1u) {
        const NSInteger mid = (spans[0].top + spans[0].bottom) / 2;
        const NSInteger whitePx = count_white(rep, mid);
        CHECK(isStrike ? (whitePx == 0) : (whitePx > 8));
      }
    }
    [v nvEndTextSelection];
    [win close];
  }
}

void test_nested_link_hidden_superscript_and_dynamic_update() {
  // Multi-run paragraph: underlined outer text with an inner link run carrying its own red thick offset underline,
  // plus a hidden run with explicit red decoration color (must paint no red pixels).
  const std::string text = "read link now";
  NvTextRun r0 = make_run(NV_TEXT_DECORATION_UNDERLINE);
  r0.text_off = 0u; r0.text_len = 5u; r0.text_decoration_set = 0u;
  NvTextRun r1 = with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 3.0f), 4.0f);
  r1.text_off = 5u; r1.text_len = 4u;
  NvTextRun r2 = make_run(NV_TEXT_DECORATION_UNDERLINE);
  r2.text_off = 9u; r2.text_len = 4u; r2.text_decoration_set = 0u;
  NvTextRun runs[3] = {r0, r1, r2};
  NvTextParagraphView para{};
  para.text = NvStrSlice{reinterpret_cast<const uint8_t *>(text.data()), text.size()};
  para.runs = runs; para.run_count = 3u;
  NSAttributedString *nested = nv_apple_text_ns_paragraph(&para, false, true, nullptr, nullptr);
  const Both b = paint_both(nested, CGSizeMake(220.0, 44.0));
  CHECK(b.rest.size() == 1u);
  if (b.rest.size() == 1u) CHECK(b.rest[0].bottom - b.rest[0].top == 3 * kScale);
  check_same(b, "nested_link");

  // Hidden run must not paint its explicit red underline.
  NvTextRun hidden = with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 4.0f), 2.0f);
  hidden.run_flags = NV_TEXT_RUN_FLAG_HIDDEN;
  CHECK(red_spans(capture(label(attributed("MMMM", hidden), CGSizeMake(120.0, 40.0)))).empty());

  // Transparent text with an explicit opaque red decoration color still paints the line.
  NvTextRun clearText = with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 3.0f), 2.0f);
  clearText.color = 0u;
  const Both clearBoth = paint_both(attributed("MMMM", clearText), CGSizeMake(120.0, 40.0));
  CHECK(clearBoth.rest.size() == 1u && clearBoth.rest[0].bottom - clearBoth.rest[0].top == 3 * kScale);
  check_same(clearBoth, "clear_text");

  // Raised superscript takes its custom underline upward with baseline_shift.
  NvTextRun normal = with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 2.0f), 2.0f);
  NvTextRun raised = normal; raised.baseline_shift = 5.0f;
  const std::vector<Span> sNorm = red_spans(capture(label(attributed("MMMM", normal), CGSizeMake(120.0, 40.0))));
  const std::vector<Span> sSup = red_spans(capture(label(attributed("MMMM", raised), CGSizeMake(120.0, 40.0))));
  CHECK(sNorm.size() == 1u && sSup.size() == 1u);
  if (sNorm.size() == 1u && sSup.size() == 1u) CHECK(near_px(5.0, sNorm[0].top - sSup[0].top));

  // Double line-through must be identical with and without an underline offset.
  const std::vector<Span> dAuto = red_spans(capture(label(
      attributed("MMMM", make_run(NV_TEXT_DECORATION_LINE_THROUGH, NV_TEXT_DECORATION_STYLE_DOUBLE)), CGSizeMake(120.0, 40.0))));
  const std::vector<Span> dOff = red_spans(capture(label(
      attributed("MMMM", with_offset(make_run(NV_TEXT_DECORATION_LINE_THROUGH, NV_TEXT_DECORATION_STYLE_DOUBLE), 5.0f)), CGSizeMake(120.0, 40.0))));
  CHECK(dAuto.size() == dOff.size() && dAuto.size() == 2u);
  for (size_t i = 0u; i < std::min(dAuto.size(), dOff.size()); ++i) {
    CHECK(dAuto[i].top == dOff[i].top && dAuto[i].bottom == dOff[i].bottom);
  }

  // Dynamic hover-style update changes line color/thickness and clears cleanly when removed.
  NvAppleStaticTextView *v = label(attributed("MMMM", with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 2.0f), 2.0f)), CGSizeMake(120.0, 40.0));
  CHECK(red_spans(capture(v)).size() == 1u);
  NvTextRun blue = with_offset(with_thickness(make_run(NV_TEXT_DECORATION_UNDERLINE), 4.0f), 4.0f);
  blue.text_decoration_color = 0xFFFF0000u;
  v.attributedStringValue = attributed("MMMM", blue);
  CHECK(red_spans(capture(v)).empty());
  v.attributedStringValue = attributed("MMMM", make_run(0u));
  CHECK(red_spans(capture(v)).empty());
}

struct SharedCase {
  std::string id, before, decorated, after, lines, style, thickness, offset, fg, bg, decoColor, expect;
  int expectedIntervals = 1;
};

std::vector<SharedCase> load_shared_cases() {
  std::string path = __FILE__;
  const size_t cut = path.find("/hosts/macos-shell/");
  CHECK(cut != std::string::npos);
  path = path.substr(0u, cut) + "/packages/core/text/fixtures/text_lines_cases.tsv";
  std::ifstream in(path);
  CHECK(in.is_open());
  std::vector<SharedCase> out;
  std::string line;
  while (std::getline(in, line)) {
    if (line.empty() || line[0] == '#') continue;
    std::vector<std::string> cols;
    std::stringstream ss(line);
    std::string cell;
    while (std::getline(ss, cell, '\t')) cols.push_back(cell);
    if (cols.size() < 13u) continue;
    SharedCase c{cols[0], cols[1], cols[2], cols[3], cols[4], cols[5], cols[6],
                 cols[7], cols[8], cols[9], cols[10], cols[12], std::stoi(cols[11])};
    out.push_back(std::move(c));
  }
  CHECK(out.size() >= 9u);
  return out;
}

uint32_t parse_rgba_hex(const std::string &hex) {
  const uint32_t rrggbbaa = static_cast<uint32_t>(std::stoul(hex, nullptr, 16));
  const uint32_t r = (rrggbbaa >> 24u) & 0xFFu;
  const uint32_t g = (rrggbbaa >> 16u) & 0xFFu;
  const uint32_t b = (rrggbbaa >> 8u) & 0xFFu;
  const uint32_t a = rrggbbaa & 0xFFu;
  return (a << 24u) | (b << 16u) | (g << 8u) | r;
}

struct XSpan { NSInteger left, right; };

/// Contiguous horizontal intervals of red pixels across rows `[top, bottom)`.
std::vector<XSpan> red_x_spans(NSBitmapImageRep *rep, NSInteger top, NSInteger bottom) {
  std::vector<bool> col(static_cast<size_t>(rep.pixelsWide), false);
  for (NSInteger x = 0; x < rep.pixelsWide; ++x) {
    for (NSInteger y = top; y < bottom; ++y) {
      NSColor *c = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
      if (c.alphaComponent > 0.7 && c.redComponent > 0.7 && c.greenComponent < 0.25 && c.blueComponent < 0.25) {
        col[static_cast<size_t>(x)] = true;
        break;
      }
    }
  }
  std::vector<XSpan> spans;
  for (NSInteger x = 0; x < rep.pixelsWide; ++x) {
    if (!col[static_cast<size_t>(x)]) continue;
    NSInteger end = x + 1;
    while (end < rep.pixelsWide && col[static_cast<size_t>(end)]) ++end;
    if (end - x >= 2) spans.push_back({x, end});
    x = end - 1;
  }
  return spans;
}

NSAttributedString *paragraph_from_case(const SharedCase &c, uint8_t linesOverride = 0u) {
  const std::string full = c.before + c.decorated + c.after;
  const uint32_t fg = parse_rgba_hex(c.fg);
  const uint32_t bg = parse_rgba_hex(c.bg);
  uint8_t lines = linesOverride;
  if (lines == 0u) {
    if (c.lines.find("underline") != std::string::npos) lines |= NV_TEXT_DECORATION_UNDERLINE;
    if (c.lines.find("overline") != std::string::npos) lines |= NV_TEXT_DECORATION_OVERLINE;
    if (c.lines.find("line-through") != std::string::npos) lines |= NV_TEXT_DECORATION_LINE_THROUGH;
  }
  uint8_t style = NV_TEXT_DECORATION_STYLE_SOLID;
  if (c.style == "double") style = NV_TEXT_DECORATION_STYLE_DOUBLE;
  else if (c.style == "dotted") style = NV_TEXT_DECORATION_STYLE_DOTTED;
  else if (c.style == "dashed") style = NV_TEXT_DECORATION_STYLE_DASHED;
  else if (c.style == "wavy") style = NV_TEXT_DECORATION_STYLE_WAVY;

  auto plain_run = [&](size_t off, size_t len) {
    NvTextRun r = make_run(0u);
    r.color = fg;
    r.text_decoration_set = 0u;
    r.text_off = static_cast<uint32_t>(off);
    r.text_len = static_cast<uint32_t>(len);
    return r;
  };
  NvTextRun deco = plain_run(c.before.size(), c.decorated.size());
  deco.background = bg;
  deco.text_decoration = lines;
  deco.text_decoration_style = style;
  if (c.decoColor != "current") {
    deco.text_decoration_color = parse_rgba_hex(c.decoColor);
    deco.text_decoration_set |= NV_TEXT_DECORATION_SET_COLOR;
  }
  if (c.thickness != "auto") {
    deco = with_thickness(deco, std::stof(c.thickness));
  }
  if (c.offset != "auto") {
    deco = with_offset(deco, std::stof(c.offset));
  }
  std::vector<NvTextRun> runs;
  if (!c.before.empty()) runs.push_back(plain_run(0u, c.before.size()));
  runs.push_back(deco);
  if (!c.after.empty()) runs.push_back(plain_run(c.before.size() + c.decorated.size(), c.after.size()));
  NvTextParagraphView para{};
  para.text = NvStrSlice{reinterpret_cast<const uint8_t *>(full.data()), full.size()};
  para.runs = runs.data();
  para.run_count = static_cast<uint32_t>(runs.size());
  return nv_apple_text_ns_paragraph(&para, false, true, nullptr, nullptr);
}

void test_shared_cases_bidi_bg_and_double_hairline() {
  const std::vector<SharedCase> cases = load_shared_cases();
  auto run_both = [](NSAttributedString *text, CGSize size, auto &&check_rep) {
    NSWindow *win = [[NSWindow alloc] initWithContentRect:NSMakeRect(0, 0, 480, 360) styleMask:NSWindowStyleMaskTitled
                                                  backing:NSBackingStoreBuffered defer:NO];
    win.releasedWhenClosed = NO;
    NSView *root = [[NSView alloc] initWithFrame:NSMakeRect(0, 0, 480, 360)];
    win.contentView = root;
    NvAppleStaticTextView *v = label(text, size);
    [root addSubview:v];
    check_rep(capture(v), "rest");
    NSTextView *ed = [v nvBeginTextSelection];
    CHECK(ed != nil);
    ed.selectedRange = NSMakeRange(0, 0);
    check_rep(capture(v), "editing");
    [v nvEndTextSelection];
    [win close];
  };

  for (const SharedCase &c : cases) {
    if (c.id == "bidi_single_rtl") {
      NSAttributedString *text = paragraph_from_case(c);
      CTLineRef ctLine = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)text);
      CFArrayRef runs = CTLineGetGlyphRuns(ctLine);
      CGFloat alephLo = 0.0, alephHi = 0.0, neighborsHi = 0.0;
      for (CFIndex i = 0; i < CFArrayGetCount(runs); ++i) {
        CTRunRef run = (CTRunRef)CFArrayGetValueAtIndex(runs, i);
        const CFRange r = CTRunGetStringRange(run);
        CGPoint pos{}; CGSize adv{};
        CTRunGetPositions(run, CFRangeMake(0, 1), &pos);
        CTRunGetAdvances(run, CFRangeMake(0, 1), &adv);
        if (r.location == 4 && r.length == 1) { alephLo = pos.x; alephHi = pos.x + adv.width; }
        else if (r.location == 5) {
          CGPoint lastPos{}; CGSize lastAdv{};
          const CFIndex n = CTRunGetGlyphCount(run);
          CTRunGetPositions(run, CFRangeMake(n - 1, 1), &lastPos);
          CTRunGetAdvances(run, CFRangeMake(n - 1, 1), &lastAdv);
          neighborsHi = lastPos.x + lastAdv.width;
        }
      }
      CFRelease(ctLine);
      CHECK(alephLo > 0.0 && alephHi > alephLo && alephLo >= neighborsHi - 1.0);
      run_both(text, CGSizeMake(240.0, 44.0), [&](NSBitmapImageRep *rep, const char *mode) {
        const std::vector<Span> ys = red_spans(rep);
        CHECK(ys.size() == 1u);
        if (ys.size() != 1u) return;
        const std::vector<XSpan> xs = red_x_spans(rep, ys[0].top, ys[0].bottom);
        CHECK(static_cast<int>(xs.size()) == c.expectedIntervals);
        if (xs.size() == 1u) {
          const double gotLo = static_cast<double>(xs[0].left) / kScale;
          const double gotHi = static_cast<double>(xs[0].right) / kScale;
          CHECK(std::fabs(gotLo - alephLo) <= 2.0 && std::fabs(gotHi - alephHi) <= 2.0);
          if (std::fabs(gotLo - alephLo) > 2.0 || std::fabs(gotHi - alephHi) > 2.0) {
            std::fprintf(stderr, "  bidi_single_rtl (%s): got [%.2f, %.2f], expected [%.2f, %.2f]\n",
                         mode, gotLo, gotHi, alephLo, alephHi);
          }
        }
      });
    } else if (c.id == "bidi_split_prefix") {
      NSAttributedString *text = paragraph_from_case(c);
      run_both(text, CGSizeMake(240.0, 44.0), [&](NSBitmapImageRep *rep, const char *mode) {
        const std::vector<Span> ys = red_spans(rep);
        CHECK(ys.size() == 1u);
        if (ys.size() != 1u) return;
        const std::vector<XSpan> xs = red_x_spans(rep, ys[0].top, ys[0].bottom);
        CHECK(static_cast<int>(xs.size()) == c.expectedIntervals);
        if (xs.size() == 2u) {
          CHECK(xs[1].left - xs[0].right >= 8 * kScale);
        } else {
          std::fprintf(stderr, "  bidi_split_prefix (%s): expected 2 intervals, got %zu\n", mode, xs.size());
        }
      });
    } else if (c.id == "bg_z_order") {
      NSAttributedString *text = paragraph_from_case(c, NV_TEXT_DECORATION_UNDERLINE);
      run_both(text, CGSizeMake(160.0, 44.0), [&](NSBitmapImageRep *rep, const char *mode) {
        const std::vector<Span> ys = red_spans(rep);
        CHECK(ys.size() == 1u);
        if (ys.size() != 1u) return;
        const NSInteger mid = (ys[0].top + ys[0].bottom) / 2;
        NSInteger whitePx = 0, redPx = 0, bluePx = 0;
        for (NSInteger x = 0; x < rep.pixelsWide; ++x) {
          NSColor *px = [[rep colorAtX:x y:mid] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
          if (px.alphaComponent > 0.7 && px.redComponent > 0.8 && px.greenComponent > 0.8 && px.blueComponent > 0.8) ++whitePx;
          if (px.alphaComponent > 0.7 && px.redComponent > 0.7 && px.greenComponent < 0.25 && px.blueComponent < 0.25) ++redPx;
        }
        for (NSInteger y = 0; y < rep.pixelsHigh; ++y) {
          for (NSInteger x = 0; x < rep.pixelsWide; ++x) {
            NSColor *px = [[rep colorAtX:x y:y] colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
            if (px.alphaComponent > 0.7 && px.blueComponent > 0.7 && px.redComponent < 0.25 && px.greenComponent < 0.25) ++bluePx;
          }
        }
        CHECK(bluePx > 20 && redPx > 10 && whitePx > 8);
        if (!(bluePx > 20 && redPx > 10 && whitePx > 8)) {
          std::fprintf(stderr, "  bg_z_order (%s): blue=%ld red=%ld white=%ld\n", mode, (long)bluePx, (long)redPx, (long)whitePx);
        }
      });
    } else if (c.id == "double_zero_hairline") {
      NSAttributedString *text = paragraph_from_case(c);
      run_both(text, CGSizeMake(140.0, 44.0), [&](NSBitmapImageRep *rep, const char *) {
        const std::vector<Span> ys = red_spans(rep);
        CHECK(ys.size() == 2u && ys[1].top > ys[0].bottom);
      });
    }
  }
}

}  // namespace

int main() {
  @autoreleasepool {
    [NSApplication sharedApplication];
    test_color_alone_stays_with_the_system();
    test_thickness_and_offset();
    test_strike_double_and_lines_of_a_paragraph();
    test_a_line_below_the_box_is_not_cut();
    test_line_behind_glyphs_and_line_through_above();
    test_nested_link_hidden_superscript_and_dynamic_update();
    test_shared_cases_bidi_bg_and_double_hairline();
    if (g_failures != 0) {
      std::fprintf(stderr, "macos_text_decoration_test: FAILED (%d failure(s))\n", g_failures);
      return 1;
    }
    std::printf("macos_text_decoration_test: ok\n");
    return 0;
  }
}

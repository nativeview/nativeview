// Text fit: a mounted label draws all of its text inside the box `native_paragraph_measure` gave
// it. The label cell draws unclipped into a bitmap with a margin around the measured box; any ink
// outside the box is text the view's bounds would clip (a word or glyph wrapped onto a line past
// the box, or a line wider than it). Swept over strings x CSS weights x sizes x alignments x letter
// spacing x wrap modes x widths, plus mixed-weight runs and `max_lines`. Fixed line heights place
// glyphs as CSS does: half the leading above, half below (a button's label is vertically centered).
#include "macos_test_support.hpp"
#import "NveMacLabelField.h"
#import "NveAppleSupport.h"

#include <algorithm>
#include <initializer_list>
#include <string_view>
#include <vector>

namespace {

constexpr CGFloat kMargin = 24.0;  // unclipped room around the measured box
constexpr CGFloat kSlack = 1.0;    // glyph ink may overhang its advance by a hair (side bearings)
constexpr NSInteger kScale = 2;

struct Measured {
  CGFloat width;
  CGFloat height;
};

Measured measure(const NveTextParagraphView &pv, float max_width) {
  float w = 0.0f, h = 0.0f;
  nve::apple::native_paragraph_measure(nullptr, &pv, max_width, &w, &h);
  return {w, h};
}

/// `label`'s cell drawn into `box` without any clip, on a bitmap spanning `box` plus `kMargin` on
/// every side at `kScale`.
NSBitmapImageRep *render_unclipped(NveLabelTextField *label, Measured box) {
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
  [NSGraphicsContext saveGraphicsState];
  NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:cg flipped:YES];
  [label.cell drawInteriorWithFrame:NSMakeRect(kMargin, kMargin, box.width, box.height) inView:label];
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
int ink_outside(NveLabelTextField *label, Measured box, float font_size) {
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
/// `NveLabelTextField` sized to the measured box) and checks it draws nothing outside the box.
void check_fits(const NveTextParagraphView &pv, float max_width, const char *what) {
  const Measured box = measure(pv, max_width);
  CHECK(box.width > 0.0 && box.height > 0.0);
  NveLabelTextField *label = [[NveLabelTextField alloc] initWithFrame:NSMakeRect(0, 0, box.width, box.height)];
  label.nveMaxLines = pv.max_lines;
  label.attributedStringValue = nve::apple::attributed_string_for_paragraph(pv);
  float font_size = 0.0f;
  for (uint32_t i = 0; i < pv.run_count; ++i) font_size = std::max(font_size, pv.runs[i].font_size);
  const int outside = ink_outside(label, box, font_size);
  // The label's own fitting size at its measured width is the measured box too.
  const NSSize fit = [label.cell cellSizeForBounds:NSMakeRect(0, 0, box.width, CGFLOAT_MAX)];
  if (outside != 0 || fit.width > box.width || fit.height > box.height) {
    std::fprintf(stderr, "  clipped: %s (max_width %.1f) box %.1fx%.1f fit %.2fx%.2f, %d px outside\n", what,
                 max_width, box.width, box.height, fit.width, fit.height, outside);
  }
  CHECK(outside == 0);
  CHECK(fit.width <= box.width && fit.height <= box.height);
}

NveTextRun run_for(std::string_view text, float size, uint16_t weight, float letter_spacing) {
  NveTextRun run{};
  run.text_off = 0u;
  run.text_len = static_cast<uint32_t>(text.size());
  run.color = 0xFF000000u;
  run.font_size = size;
  run.font_weight = weight;
  run.letter_spacing = letter_spacing;
  run.line_height_unit = NVE_LINE_HEIGHT_AUTO;
  return run;
}

NveTextParagraphView paragraph(std::string_view text, const NveTextRun *runs, uint32_t count, uint8_t align,
                               uint8_t white_space) {
  NveTextParagraphView pv{};
  pv.text = NveStrSlice{reinterpret_cast<const uint8_t *>(text.data()), text.size()};
  pv.runs = runs;
  pv.run_count = count;
  pv.text_align = align;
  pv.white_space = white_space;
  return pv;
}

/// Ink extent of a rendered box in points from its top-left (`render_unclipped` coordinates).
struct InkBox {
  CGFloat left = INFINITY, right = -INFINITY, top = INFINITY, bottom = -INFINITY;
};

/// One band of inked rows per line of `H`s: `top` is the cap top, `bottom` the baseline.
std::vector<InkBox> ink_lines(NveLabelTextField *label, Measured box) {
  NSBitmapImageRep *rep = render_unclipped(label, box);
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
    const CGFloat row = static_cast<CGFloat>(y) / kScale - kMargin;
    if (left >= 0) {
      if (!inLine) lines.push_back(InkBox{INFINITY, -INFINITY, row, row});
      inLine = true;
      InkBox &line = lines.back();
      line.left = std::min(line.left, static_cast<CGFloat>(left) / kScale - kMargin);
      line.right = std::max(line.right, static_cast<CGFloat>(right + 1) / kScale - kMargin);
      line.bottom = row + 1.0 / kScale;
    } else {
      inLine = false;
    }
  }
  return lines;
}

NveLabelTextField *mounted_label(const NveTextParagraphView &pv, Measured box) {
  NveLabelTextField *label = [[NveLabelTextField alloc] initWithFrame:NSMakeRect(0, 0, box.width, box.height)];
  label.nveMaxLines = pv.max_lines;
  label.attributedStringValue = nve::apple::attributed_string_for_paragraph(pv);
  return label;
}

NveTextRun h_run(uint32_t offset, uint32_t length, float size, uint16_t weight, float line_height) {
  NveTextRun run = run_for(std::string_view{}, size, weight, 0.0f);
  run.text_off = offset;
  run.text_len = length;
  run.line_height = line_height;
  run.line_height_unit = NVE_LINE_HEIGHT_POINTS;
  run.node_id = 7u + offset;
  return run;
}

/// Each line of an `H`-only paragraph sits where CSS puts it (CSS 2.1 §10.8.1 half-leading): line
/// `i`'s baseline at `i * line_height` + the largest `(line_height - (ascent + descent)) / 2 +
/// ascent` among its fonts, the cap top `capHeight` above, within half a device pixel plus
/// antialiasing (`check_cap_top = false` when the last line ends in an ellipsis). The measured box
/// holds exactly `lines` line heights.
void check_lines(const char *what, const NveTextParagraphView &pv, float max_width, size_t lines, bool check_cap_top = true) {
  const Measured box = measure(pv, max_width);
  const CGFloat height = pv.runs[0].line_height;
  CHECK(box.height == std::ceil(height * static_cast<CGFloat>(lines)));
  CGFloat baseline = 0.0, cap = 0.0;
  for (uint32_t i = 0; i < pv.run_count; ++i) {
    NSFont *font = nve::apple::platform_font(pv.runs[i].font_size, pv.runs[i].font_weight, false);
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
  const NveTextRun run = h_run(0u, 1u, size, 600u, line_height);
  NveTextParagraphView pv = paragraph("H", &run, 1u, align, NVE_WHITE_SPACE_NO_WRAP);
  const Measured box{box_width, measure(pv, INFINITY).height};
  const std::vector<InkBox> drawn = ink_lines(mounted_label(pv, box), box);
  CHECK(drawn.size() == 1u);
  if (drawn.size() != 1u) return;
  const InkBox ink = drawn[0];
  const auto hit = [&](CGFloat x, CGFloat y) {
    return nve::apple::native_paragraph_hit_test(nullptr, &pv, box_width, static_cast<float>(x), static_cast<float>(y));
  };
  const CGFloat midY = (ink.top + ink.bottom) * 0.5;
  const bool center = hit((ink.left + ink.right) * 0.5, midY) == run.node_id;
  const bool gap = ink.left < 3.0 || hit(ink.left * 0.5, midY) == 0u;
  NSFont *font = nve::apple::platform_font(size, 600u, false);
  const CGFloat contentTop = ink.bottom - font.ascender;  // CSS inline box top
  const bool above = contentTop < 2.0 || hit((ink.left + ink.right) * 0.5, contentTop * 0.5) == 0u;
  if (!(center && gap && above)) {
    std::fprintf(stderr, "  hit-test vs ink: align%u %.0fpt line-height %.1f box %.0f: ink x %.2f..%.2f y %.2f..%.2f "
                 "center %d gap %d above %d\n", align, size, line_height, box_width, ink.left, ink.right, ink.top,
                 ink.bottom, center, gap, above);
  }
  CHECK(center && gap && above);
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
    constexpr uint8_t kAligns[] = {NVE_TEXT_ALIGN_LEFT, NVE_TEXT_ALIGN_CENTER, NVE_TEXT_ALIGN_RIGHT,
                                   NVE_TEXT_ALIGN_START, NVE_TEXT_ALIGN_END, NVE_TEXT_ALIGN_JUSTIFY};
    int cases = 0;
    for (const std::string_view text : kStrings) {
      for (const uint16_t weight : {100u, 400u, 600u, 900u}) {
        for (const float size : {9.0f, 11.0f, 13.0f, 17.0f, 26.0f}) {
          for (const uint8_t align : kAligns) {
            for (const float spacing : {0.0f, 1.5f}) {
              for (const uint8_t ws : {uint8_t{NVE_WHITE_SPACE_NORMAL}, uint8_t{NVE_WHITE_SPACE_NO_WRAP}}) {
                const NveTextRun run = run_for(text, size, weight, spacing);
                const NveTextParagraphView pv = paragraph(text, &run, 1u, align, ws);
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
    NveTextRun mixed[2] = {run_for(kMixed.substr(0, 12), 13.0f, 400u, 0.0f), run_for(kMixed.substr(12), 13.0f, 800u, 0.0f)};
    mixed[1].text_off = 12u;
    for (const uint8_t align : kAligns) {
      NveTextParagraphView pv = paragraph(kMixed, mixed, 2u, align, NVE_WHITE_SPACE_NORMAL);
      for (const float max_width : {INFINITY, 70.0f, 0.0f}) check_fits(pv, max_width, "mixed weights");
      pv.max_lines = 2u;
      for (const float max_width : {INFINITY, 50.0f}) check_fits(pv, max_width, "mixed weights, max_lines 2");
      cases += 5;
    }

    // Fixed line heights: one line per size x weight x ratio (0.9 overflows its line box evenly).
    for (const float size : {11.0f, 13.0f, 15.0f, 20.0f, 32.0f}) {
      for (const uint16_t weight : {400u, 600u, 800u}) {
        for (const float ratio : {0.9f, 1.2f, 1.5f, 2.0f, 3.0f}) {
          const NveTextRun run = h_run(0u, 1u, size, weight, std::round(size * ratio * 2.0f) / 2.0f);
          check_lines("one H", paragraph("H", &run, 1u, NVE_TEXT_ALIGN_LEFT, NVE_WHITE_SPACE_NORMAL), INFINITY, 1u);
          cases += 1;
        }
      }
    }
    // Every line of a paragraph, soft-wrapped and hard-broken, also capped by `max_lines`.
    for (const float ratio : {1.2f, 2.0f, 3.0f}) {
      const float lh = std::round(15.0f * ratio * 2.0f) / 2.0f;
      const NveTextRun run = h_run(0u, 5u, 15.0f, 600u, lh);
      NveTextParagraphView wrapped = paragraph("H H H", &run, 1u, NVE_TEXT_ALIGN_CENTER, NVE_WHITE_SPACE_NORMAL);
      check_lines("soft-wrapped", wrapped, 0.0f, 3u);  // min-content: one H per line
      check_lines("hard-broken", paragraph("H\nH\nH", &run, 1u, NVE_TEXT_ALIGN_LEFT, NVE_WHITE_SPACE_PRE), INFINITY, 3u);
      wrapped.max_lines = 2u;
      check_lines("max_lines 2", wrapped, 0.0f, 2u, false);
      cases += 3;
    }
    // Mixed sizes on one line share one CSS baseline.
    {
      const NveTextRun mixed[2] = {h_run(0u, 2u, 13.0f, 400u, 40.0f), h_run(2u, 1u, 26.0f, 800u, 40.0f)};
      check_lines("mixed sizes", paragraph("H H", mixed, 2u, NVE_TEXT_ALIGN_LEFT, NVE_WHITE_SPACE_NORMAL), INFINITY, 1u);
      cases += 1;
    }
    // Hit-testing agrees with the drawn ink: alignment within a wider box, lifted fixed lines.
    for (const uint8_t align : {uint8_t{NVE_TEXT_ALIGN_LEFT}, uint8_t{NVE_TEXT_ALIGN_CENTER}, uint8_t{NVE_TEXT_ALIGN_RIGHT}}) {
      for (const float ratio : {1.2f, 3.0f}) {
        check_hit_matches_ink(align, 15.0f, 15.0f * ratio, 120.0f);
        cases += 1;
      }
    }

    std::printf("macos_text_fit_test: %s (%d case(s), %d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", cases,
                g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}

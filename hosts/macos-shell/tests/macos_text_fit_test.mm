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

/// A fixed line height places an `H` as CSS does (CSS 2.1 §10.8.1 half-leading): its baseline at
/// `(line_height - (ascent + descent)) / 2 + ascent` and its cap top `capHeight` above, within half
/// a device pixel plus antialiasing; the measured box is the line height.
void check_half_leading(float size, uint16_t weight, float line_height) {
  NveTextRun run{};
  run.text_len = 1u;
  run.color = 0xFF000000u;
  run.font_size = size;
  run.font_weight = weight;
  run.line_height = line_height;
  run.line_height_unit = NVE_LINE_HEIGHT_POINTS;
  NveTextParagraphView pv{};
  pv.text = NveStrSlice{reinterpret_cast<const uint8_t *>("H"), 1u};
  pv.runs = &run;
  pv.run_count = 1u;
  const Measured box = measure(pv, INFINITY);
  CHECK(box.height == std::ceil(line_height));
  NveLabelTextField *label = [[NveLabelTextField alloc] initWithFrame:NSMakeRect(0, 0, box.width, box.height)];
  label.attributedStringValue = nve::apple::attributed_string_for_paragraph(pv);
  NSBitmapImageRep *rep = render_unclipped(label, box);
  const Ink ink(rep);
  NSInteger top = -1, bottom = -1;
  for (NSInteger y = 0; y < ink.height; ++y) {
    for (NSInteger x = 0; x < ink.width; ++x) {
      if (!ink.at(x, y)) continue;
      if (top < 0) top = y;
      bottom = y;
      break;
    }
  }
  NSFont *font = nve::apple::platform_font(size, weight, false);
  const CGFloat baseline = (line_height - (font.ascender - font.descender)) * 0.5 + font.ascender;
  const CGFloat inkTop = static_cast<CGFloat>(top) / kScale - kMargin;
  const CGFloat inkBaseline = static_cast<CGFloat>(bottom + 1) / kScale - kMargin;
  const bool placed = std::fabs(inkBaseline - baseline) <= 0.75 && std::fabs(inkTop - (baseline - font.capHeight)) <= 0.75;
  if (!placed) {
    std::fprintf(stderr, "  off-center: %.0fpt w%u line-height %.1f: ink %.2f..%.2f, CSS cap top %.2f baseline %.2f\n", size,
                 weight, line_height, inkTop, inkBaseline, baseline - font.capHeight, baseline);
  }
  CHECK(placed);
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

    for (const float size : {11.0f, 13.0f, 15.0f, 20.0f, 32.0f}) {
      for (const uint16_t weight : {400u, 600u, 800u}) {
        for (const float ratio : {0.9f, 1.2f, 1.5f, 2.0f, 3.0f}) check_half_leading(size, weight, std::round(size * ratio * 2.0f) / 2.0f);
        cases += 5;
      }
    }

    std::printf("macos_text_fit_test: %s (%d case(s), %d failure(s))\n", g_failures == 0 ? "ok" : "FAILED", cases,
                g_failures);
  }
  return g_failures == 0 ? 0 : 1;
}

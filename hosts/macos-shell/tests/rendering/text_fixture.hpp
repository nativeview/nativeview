#pragma once

#include <nv/macos_shell/testing/harness.hpp>
#import <nv/apple/text_layout.h>

#include <string_view>

namespace macos_test {

constexpr NSInteger kScale = 2;

struct Measured {
  CGFloat width;
  CGFloat height;
};

inline Measured measure(const NvTextParagraphView &pv, float max_width) {
  float w = 0.0f, h = 0.0f;
  nv::apple::native_paragraph_measure(nullptr, &pv, max_width, &w, &h);
  return {w, h};
}

inline NvTextRun run_for(std::string_view text, float size, uint16_t weight, float letter_spacing) {
  NvTextRun run{};
  run.text_off = 0u;
  run.text_len = static_cast<uint32_t>(text.size());
  run.color = 0xFF000000u;
  run.font_size = size;
  run.font_weight = weight;
  run.letter_spacing = letter_spacing;
  run.line_height_unit = NV_LINE_HEIGHT_AUTO;
  return run;
}

inline NvTextParagraphView paragraph(std::string_view text, const NvTextRun *runs, uint32_t count, uint8_t align,
                               uint8_t white_space) {
  NvTextParagraphView pv{};
  pv.text = NvStrSlice{reinterpret_cast<const uint8_t *>(text.data()), text.size()};
  pv.runs = runs;
  pv.run_count = count;
  pv.text_align = align;
  pv.white_space = white_space;
  return pv;
}

/// `view` rendered into a bitmap at `kScale`, its bounds only (`ink_lines(rep, 0.0)` coordinates).
inline NSBitmapImageRep *render_view(NSView *view) {
  const NSSize size = view.bounds.size;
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
  [view cacheDisplayInRect:view.bounds toBitmapImageRep:rep];
  return rep;
}

void run_text_lifecycle_tests();

}  // namespace macos_test

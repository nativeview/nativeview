// Shared `nve.image` scene builders for macOS shell suites that link `nve::image_apple`.
#pragma once

#include "macos_test_support.hpp"

#include <nve/image/image_source.hpp>
#include <nve/text_input/nve_text_input_tables.generated.h>

namespace macos_test {

inline constexpr uint8_t kImageWireSlot = 29u;
inline constexpr uint8_t kTextInputWireSlot = 28u;

inline Nve2FrameBuilder &declare_text_input_table(Nve2FrameBuilder &b, uint8_t wire_slot = kTextInputWireSlot) {
  return b.declare({Key64{NVE_TABLE_TEXT_INPUT_KEY}, Key64{NVE_TABLE_TEXT_INPUT_SCHEMA_HASH}, wire_slot,
                    NVE_TABLE_TEXT_INPUT_DENSE == 0, static_cast<uint16_t>(NVE_TABLE_TEXT_INPUT_FLAGS),
                    NVE_TABLE_TEXT_INPUT_DEFAULTS, NVE_TABLE_TEXT_INPUT_WORD_EFFECTS,
                    NVE_TABLE_TEXT_INPUT_STR_WORDS, NVE_TABLE_TEXT_INPUT_RESOURCE_WORDS, "nve.text_input",
                    static_cast<uint8_t>(NVE_TABLE_TEXT_INPUT_REALIZATION_PRIORITY)});
}

inline Nve2FrameBuilder &declare_image_table(Nve2FrameBuilder &b, uint8_t wire_slot = kImageWireSlot) {
  return b.declare({Key64{NVE_TABLE_IMAGE_KEY}, Key64{NVE_TABLE_IMAGE_SCHEMA_HASH}, wire_slot,
                    NVE_TABLE_IMAGE_DENSE == 0, static_cast<uint8_t>(NVE_TABLE_IMAGE_FLAGS),
                    NVE_TABLE_IMAGE_DEFAULTS, NVE_TABLE_IMAGE_WORD_EFFECTS,
                    NVE_TABLE_IMAGE_STR_WORDS, NVE_TABLE_IMAGE_RESOURCE_WORDS, "nve.image",
                    static_cast<uint8_t>(NVE_TABLE_IMAGE_REALIZATION_PRIORITY)});
}

inline NSData *png(NSInteger pixels) {
  NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:nullptr pixelsWide:pixels pixelsHigh:pixels
      bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:0 bitsPerPixel:0];
  return [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
}

inline std::string png_data_uri(NSInteger pixels = 4) {
  return std::string("data:image/png;base64,") + [png(pixels) base64EncodedStringWithOptions:0].UTF8String;
}

/// Revision 1: ROOT(1) -> [image(2), image(3), scroll(4, 100pt) -> [row(5, 400pt), row(6, 200pt)]];
/// both images read inline-PNG resource 9. Revision 2 detaches the still-live image 3 and shrinks
/// row 5 to 100pt (row 6 only moves). Revision 3 rewrites tag-1 inline-PNG resource 9 to 8x8 px
/// while leaving node 2 clean.
inline NSData *detach_scene(uint64_t revision) {
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  auto height = [&](Nve2FrameBuilder &b, uint32_t node, uint32_t bits) {
    std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
    std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
    b.patch(slot(NVE_TABLE_LAYOUT_KEY), node,
            set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, bits) | set_field(lay, NVE_TABLE_LAYOUT_FLEX_SHRINK, 0u), lay);
  };
  Nve2FrameBuilder b(revision);
  if (revision == 1u) {
    b.declare_core_tables();
    declare_image_table(b);
    b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});
    NSData *bytes = png(4);
    b.define_resource(9u, nve::image::kImageSrcKind,
                      nve::image::encode_image_bytes(
                          std::span<const uint8_t>(static_cast<const uint8_t *>(bytes.bytes), bytes.length)));
    std::array<uint32_t, NVE_TABLE_IMAGE_WORDS> img{};
    std::copy(std::begin(NVE_TABLE_IMAGE_DEFAULTS), std::end(NVE_TABLE_IMAGE_DEFAULTS), img.begin());
    for (const uint32_t node : {2u, 3u}) b.patch(kImageWireSlot, node, set_field(img, NVE_TABLE_IMAGE_SRC, 9u), img);
    std::array<uint32_t, NVE_TABLE_SCROLL_WORDS> scroll{};
    std::copy(std::begin(NVE_TABLE_SCROLL_DEFAULTS), std::end(NVE_TABLE_SCROLL_DEFAULTS), scroll.begin());
    b.patch(slot(NVE_TABLE_SCROLL_KEY), 4u, 0u, scroll);
    height(b, 4u, 0x42C80000u);  // 100pt
    height(b, 5u, 0x43C80000u);  // 400pt
    height(b, 6u, 0x43480000u);  // 200pt
    b.set_children(1u, {2u, 3u, 4u});
    b.set_children(4u, {5u, 6u});
  } else if (revision == 2u) {
    b.set_children(1u, {2u, 4u});
    height(b, 5u, 0x42C80000u);
  } else {
    NSData *bytes = png(8);
    b.define_resource(9u, nve::image::kImageSrcKind,
                      nve::image::encode_image_bytes(
                          std::span<const uint8_t>(static_cast<const uint8_t *>(bytes.bytes), bytes.length)));
  }
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// ROOT(1) -> [input(2): secure text input, image(3): data-URI src + tint + a11y label,
///             scroll(4) -> row(5), decorative(6): presentation role].
inline NSData *core_table_scene() {
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  Nve2FrameBuilder b;
  b.declare_core_tables();
  declare_image_table(b);
  declare_text_input_table(b);
  b.create_nodes({1u, 2u, 3u, 4u, 5u, 6u});
  const std::vector<uint8_t> src = nve::image::encode_image_url(png_data_uri());
  b.define_resource(9u, nve::image::kImageSrcKind, src);
  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> input{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), input.begin());
  b.patch(kTextInputWireSlot, 2u, set_field(input, NVE_TABLE_TEXT_INPUT_SECURE, 1u), input);
  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> padded{};  // CSS padding: the input's content box
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), padded.begin());
  b.patch(slot(NVE_TABLE_LAYOUT_KEY), 2u,
          set_field(padded, NVE_TABLE_LAYOUT_PADDING_LEFT, nve::host::length_points(12.0f)) |
              set_field(padded, NVE_TABLE_LAYOUT_PADDING_TOP, nve::host::length_points(8.0f)),
          padded);
  b.set_string(kTextInputWireSlot, 2u, NVE_TABLE_TEXT_INPUT_VALUE.word, "hunter2");
  b.set_string(kTextInputWireSlot, 2u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "Password");
  std::array<uint32_t, NVE_TABLE_IMAGE_WORDS> img{};
  std::copy(std::begin(NVE_TABLE_IMAGE_DEFAULTS), std::end(NVE_TABLE_IMAGE_DEFAULTS), img.begin());
  b.patch(kImageWireSlot, 3u,
          set_field(img, NVE_TABLE_IMAGE_SRC, 9u) | set_field(img, NVE_TABLE_IMAGE_TINT, 0xFF00FF00u), img);
  std::array<uint32_t, NVE_TABLE_ACCESSIBILITY_WORDS> a11y{};
  std::copy(std::begin(NVE_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NVE_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
  b.patch(slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, set_field(a11y, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_IMAGE), a11y);
  b.set_string(slot(NVE_TABLE_ACCESSIBILITY_KEY), 3u, NVE_TABLE_ACCESSIBILITY_LABEL.word, "Brand logo");
  std::copy(std::begin(NVE_TABLE_ACCESSIBILITY_DEFAULTS), std::end(NVE_TABLE_ACCESSIBILITY_DEFAULTS), a11y.begin());
  b.patch(slot(NVE_TABLE_ACCESSIBILITY_KEY), 6u,
          set_field(a11y, NVE_TABLE_ACCESSIBILITY_ROLE, NVE_ARIA_ROLE_PRESENTATION), a11y);
  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> lay{};
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
  b.patch(slot(NVE_TABLE_LAYOUT_KEY), 3u, set_field(lay, NVE_TABLE_LAYOUT_WIDTH, 0x42000000u) | set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42000000u), lay);
  b.patch(slot(NVE_TABLE_LAYOUT_KEY), 4u, set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x42C80000u), lay);  // 100pt
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), lay.begin());
  b.patch(slot(NVE_TABLE_LAYOUT_KEY), 5u, set_field(lay, NVE_TABLE_LAYOUT_HEIGHT, 0x43C80000u) | set_field(lay, NVE_TABLE_LAYOUT_FLEX_SHRINK, 0u), lay);
  std::array<uint32_t, NVE_TABLE_SCROLL_WORDS> scroll{};
  std::copy(std::begin(NVE_TABLE_SCROLL_DEFAULTS), std::end(NVE_TABLE_SCROLL_DEFAULTS), scroll.begin());
  const float req_y = 75.0f;
  uint32_t req_y_bits = 0u;
  std::memcpy(&req_y_bits, &req_y, sizeof req_y_bits);
  const uint32_t scroll_mask =
      set_field(scroll, NVE_TABLE_SCROLL_OVERSCROLL_BEHAVIOR_Y, NVE_OVERSCROLL_BEHAVIOR_NONE) |
      set_field(scroll, NVE_TABLE_SCROLL_REQUESTED_SCROLL_Y, req_y_bits) |
      set_field(scroll, NVE_TABLE_SCROLL_REQUESTED_SCROLL_SEQ, 1u);
  b.patch(slot(NVE_TABLE_SCROLL_KEY), 4u, scroll_mask, scroll);
  b.set_children(1u, {2u, 3u, 4u, 6u});
  b.set_children(4u, {5u});
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// Revision 2 of `core_table_scene`: only resource 9's bytes change (an 8px PNG); node 3 stays clean.
inline NSData *rewritten_image_scene() {
  Nve2FrameBuilder b(2u);
  b.define_resource(9u, nve::image::kImageSrcKind, nve::image::encode_image_url(png_data_uri(8)));
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

}  // namespace macos_test

// Shared fixtures of the macOS host suites (one executable per suite: `CHECK` counts into the
// suite's `g_failures`).
#pragma once

#import <AppKit/AppKit.h>
#import "NveAppleComponentHost.h"
#import "NveMacInputField.h"
#import "NveMacLabelField.h"
#import "RCTNveMacComponentView.h"

#include "NveAppleDemoApp.hpp"
#include "NveAppleValueBridge.h"

#include <nve/host/bin_codec.hpp>
#include <nve/host/core_resources.hpp>
#include <nve/host/drag_events.hpp>
#include <nve/host/host_session.hpp>
#include <nve/host/nve2_builder.hpp>
#include <nve/host/nve2_writer.hpp>

#include <array>
#include <cmath>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <string>

inline int g_failures = 0;
#define CHECK(...)                                                                         \
  do {                                                                                     \
    if (!(__VA_ARGS__)) {                                                                  \
      std::fprintf(stderr, "%s:%d: CHECK failed: %s\n", __FILE__, __LINE__, #__VA_ARGS__); \
      ++g_failures;                                                                        \
    }                                                                                      \
  } while (0)

using nve::apple::DemoApp;
using nve::host::Key64;
using nve::host::Nve2FrameBuilder;
using nve::host::set_field;

namespace macos_test {

inline RCTNveMacComponentView *make_view() {
  return [[RCTNveMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
}

/// Every view under `root` (inclusive) of class `cls`, depth first.
inline NSArray *views_of_class(NSView *root, Class cls) {
  NSMutableArray *found = [NSMutableArray array];
  NSMutableArray<NSView *> *stack = [NSMutableArray arrayWithObject:root];
  while (stack.count > 0) {
    NSView *v = stack.lastObject;
    [stack removeLastObject];
    if ([v isKindOfClass:cls]) [found addObject:v];
    [stack addObjectsFromArray:v.subviews];
  }
  return found;
}

inline NSString *label_text(RCTNveMacComponentView *view, uint32_t node) {
  NSView *v = [view nativeViewForNodeId:node];
  return [v isKindOfClass:[NSTextField class]] ? ((NSTextField *)v).stringValue : nil;
}

inline bool near(CGFloat a, CGFloat b) { return std::fabs(a - b) < 0.5; }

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
    b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, 5u, 6u});
    NSData *bytes = png(4);
    b.define_resource(9u, nve::host::kImageSrcKind,
                      nve::host::encode_image_bytes(
                          std::span<const uint8_t>(static_cast<const uint8_t *>(bytes.bytes), bytes.length)));
    std::array<uint32_t, NVE_TABLE_IMAGE_WORDS> img{};
    std::copy(std::begin(NVE_TABLE_IMAGE_DEFAULTS), std::end(NVE_TABLE_IMAGE_DEFAULTS), img.begin());
    for (const uint32_t node : {2u, 3u}) b.patch(slot(NVE_TABLE_IMAGE_KEY), node, set_field(img, NVE_TABLE_IMAGE_SRC, 9u), img);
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
    b.define_resource(9u, nve::host::kImageSrcKind,
                      nve::host::encode_image_bytes(
                          std::span<const uint8_t>(static_cast<const uint8_t *>(bytes.bytes), bytes.length)));
  }
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// Deferred `z_index` batch restacking scene: ROOT(1) -> box(2) -> [3, 4, 5].
/// Revision 1 mounts `[3, 4, 5]` with z=0; revision 2 updates z(3)=5, z(5)=-1 without changing
/// children; revision 3 updates z(4)=10 without changing children.
inline NSData *z_order_scene(uint64_t revision) {
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  auto set_z = [&](Nve2FrameBuilder &b, uint32_t node, int32_t z) {
    std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(slot(NVE_TABLE_VISUAL_KEY), node, set_field(vis, NVE_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(z)), vis);
  };
  Nve2FrameBuilder b(revision);
  if (revision == 1u) {
    b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, 5u});
    b.set_children(1u, {2u});
    b.set_children(2u, {3u, 4u, 5u});
  } else if (revision == 2u) {
    set_z(b, 3u, 5);
    set_z(b, 5u, -1);
  } else {
    set_z(b, 4u, 10);
  }
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// ROOT(1) -> [input(2): secure text input, image(3): data-URI src + tint + a11y label,
///             scroll(4) -> row(5), decorative(6): presentation role].
inline NSData *core_table_scene() {
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  Nve2FrameBuilder b;
  b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, 5u, 6u});
  const std::vector<uint8_t> src = nve::host::encode_image_url(png_data_uri());
  b.define_resource(9u, nve::host::kImageSrcKind, src);
  std::array<uint32_t, NVE_TABLE_TEXT_INPUT_WORDS> input{};
  std::copy(std::begin(NVE_TABLE_TEXT_INPUT_DEFAULTS), std::end(NVE_TABLE_TEXT_INPUT_DEFAULTS), input.begin());
  b.patch(slot(NVE_TABLE_TEXT_INPUT_KEY), 2u, set_field(input, NVE_TABLE_TEXT_INPUT_SECURE, 1u), input);
  std::array<uint32_t, NVE_TABLE_LAYOUT_WORDS> padded{};  // CSS padding: the input's content box
  std::copy(std::begin(NVE_TABLE_LAYOUT_DEFAULTS), std::end(NVE_TABLE_LAYOUT_DEFAULTS), padded.begin());
  b.patch(slot(NVE_TABLE_LAYOUT_KEY), 2u,
          set_field(padded, NVE_TABLE_LAYOUT_PADDING_LEFT, nve::host::length_points(12.0f)) |
              set_field(padded, NVE_TABLE_LAYOUT_PADDING_TOP, nve::host::length_points(8.0f)),
          padded);
  b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), 2u, NVE_TABLE_TEXT_INPUT_VALUE.word, "hunter2");
  b.set_string(slot(NVE_TABLE_TEXT_INPUT_KEY), 2u, NVE_TABLE_TEXT_INPUT_PLACEHOLDER.word, "Password");
  std::array<uint32_t, NVE_TABLE_IMAGE_WORDS> img{};
  std::copy(std::begin(NVE_TABLE_IMAGE_DEFAULTS), std::end(NVE_TABLE_IMAGE_DEFAULTS), img.begin());
  b.patch(slot(NVE_TABLE_IMAGE_KEY), 3u,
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

/// Visible, non-empty labels under `root` inside its unsafe bands (`insets` from the top-left of a
/// flipped `root`), as `"text" x,y`. Edge-to-edge hosts paint backgrounds under system bars;
/// text there collides with the status bar, notch, or home indicator.
inline NSArray<NSString *> *labels_in_unsafe_area(NSView *root, NSEdgeInsets insets) {
  NSMutableArray<NSString *> *out = [NSMutableArray array];
  const NSRect safe = NSMakeRect(insets.left, insets.top, root.bounds.size.width - insets.left - insets.right,
                                 root.bounds.size.height - insets.top - insets.bottom);
  for (NSTextField *field in views_of_class(root, [NSTextField class])) {
    if (field.hiddenOrHasHiddenAncestor || field.stringValue.length == 0u || NSIsEmptyRect(field.visibleRect)) continue;
    const NSRect r = [field convertRect:field.bounds toView:root];
    if (NSIsEmptyRect(r) || NSMinY(r) >= NSMaxY(safe)) continue;  // below the fold, not under a bar
    if (NSMinY(r) < NSMinY(safe) || NSMinX(r) < NSMinX(safe) || NSMaxX(r) > NSMaxX(safe)) {
      [out addObject:[NSString stringWithFormat:@"\"%@\" %.0f,%.0f", field.stringValue, NSMinX(r), NSMinY(r)]];
    }
  }
  return out;
}

/// ROOT(1) as a `radius.full` pill (`border-radius: 999`, filled) around one empty child.
inline NSData *rounded_root_scene() {
  Nve2FrameBuilder b;
  b.declare_core_tables().create_nodes({1u, 2u});
  std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> visual{};
  std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), visual.begin());
  const float radius = 999.0f;
  uint32_t radius_bits = 0u;
  std::memcpy(&radius_bits, &radius, sizeof radius_bits);
  b.patch(Nve2FrameBuilder::core_slot(Key64{NVE_TABLE_VISUAL_KEY}), 1u,
          set_field(visual, NVE_TABLE_VISUAL_BORDER_RADIUS, radius_bits) |
              set_field(visual, NVE_TABLE_VISUAL_BACKGROUND, 0xFF2060F0u),
          visual);
  b.set_children(1u, {2u});
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// Typography cascade scene. Keyframe: ROOT(1) -> parent(2, Typography 30pt) -> [mid(3) -> leaf(4),
/// recycled leaf `5 | 1 << 24`]; `revision` 2 changes the parent to 20pt and dirties `mid`'s
/// Visual (a dirty non-typography child between the change and `leaf`); revision 3 detaches the
/// parent's Typography.
inline constexpr uint32_t kRecycledLeaf = 5u | (1u << 24u);

inline NSData *typography_scene(uint64_t revision) {
  auto slot = [](uint64_t key) { return Nve2FrameBuilder::core_slot(Key64{key}); };
  auto typography = [&](Nve2FrameBuilder &b, float size) {
    std::array<uint32_t, NVE_TABLE_TYPOGRAPHY_WORDS> row{};
    std::copy(std::begin(NVE_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NVE_TABLE_TYPOGRAPHY_DEFAULTS), row.begin());
    uint32_t bits = 0u;
    std::memcpy(&bits, &size, sizeof bits);
    b.patch(slot(NVE_TABLE_TYPOGRAPHY_KEY), 2u,
            set_field(row, NVE_TABLE_TYPOGRAPHY_FONT_SIZE, bits),
            row);
  };
  Nve2FrameBuilder b(revision);
  if (revision == 1u) {
    b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, kRecycledLeaf});
    b.set_string(slot(NVE_TABLE_TEXT_KEY), 4u, NVE_TABLE_TEXT_TEXT.word, "nested");
    b.set_string(slot(NVE_TABLE_TEXT_KEY), kRecycledLeaf, NVE_TABLE_TEXT_TEXT.word, "recycled");
    b.set_children(1u, {2u});
    b.set_children(2u, {3u, kRecycledLeaf});
    b.set_children(3u, {4u});
    typography(b, 30.0f);
  } else if (revision == 2u) {
    typography(b, 20.0f);
    std::array<uint32_t, NVE_TABLE_VISUAL_WORDS> visual{};
    std::copy(std::begin(NVE_TABLE_VISUAL_DEFAULTS), std::end(NVE_TABLE_VISUAL_DEFAULTS), visual.begin());
    b.patch(slot(NVE_TABLE_VISUAL_KEY), 3u, set_field(visual, NVE_TABLE_VISUAL_BACKGROUND, 0xFF0000FFu), visual);
  } else {
    b.detach(slot(NVE_TABLE_TYPOGRAPHY_KEY), {2u});
  }
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// Revision 2 of `core_table_scene`: only resource 9's bytes change (an 8px PNG); node 3 stays clean.
inline NSData *rewritten_image_scene() {
  Nve2FrameBuilder b(2u);
  b.define_resource(9u, nve::host::kImageSrcKind, nve::host::encode_image_url(png_data_uri(8)));
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// The attribute `key` a label draws its first character with (labels draw their attributed
/// string; field-level `font` / `textColor` are not set).
inline id label_attribute(RCTNveMacComponentView *view, uint32_t node, NSAttributedStringKey key) {
  NSView *v = [view nativeViewForNodeId:node];
  if (![v isKindOfClass:[NSTextField class]] || ((NSTextField *)v).attributedStringValue.length == 0u) return nil;
  return [((NSTextField *)v).attributedStringValue attribute:key atIndex:0u effectiveRange:nullptr];
}

inline CGFloat font_size(RCTNveMacComponentView *view, uint32_t node) {
  NSFont *font = label_attribute(view, node, NSFontAttributeName);
  return font != nil ? font.pointSize : -1.0;
}

/// Visible labels whose laid-out frame is too small for the text the cell draws (a wrapped word
/// pushed onto a line past the frame, or a single line wider than it), as `"text" w x h need`.
inline NSArray<NSString *> *clipped_labels(NSView *root) {
  NSMutableArray<NSString *> *out = [NSMutableArray array];
  for (NSTextField *field in views_of_class(root, [NSTextField class])) {
    if (field.editable || field.hiddenOrHasHiddenAncestor) continue;
    const NSSize box = field.bounds.size;
    if (field.stringValue.length == 0u || box.width <= 0.0 || box.height <= 0.0) continue;
    // A `max_lines` label truncates on purpose; nowrap labels (buttons, badges, pills) are checked.
    if ([field isKindOfClass:[NveLabelTextField class]] && ((NveLabelTextField *)field).nveMaxLines > 0u) continue;
    const NSSize need = field.cell.wraps ? [field.cell cellSizeForBounds:NSMakeRect(0, 0, box.width, CGFLOAT_MAX)]
                                         : field.cell.cellSize;
    if (need.width > box.width + 0.5 || need.height > box.height + 0.5) {
      [out addObject:[NSString stringWithFormat:@"\"%@\" %.2fx%.2f need %.2fx%.2f", field.stringValue, box.width,
                                                box.height, need.width, need.height]];
    }
  }
  return out;
}

/// Layers whose `cornerRadius` exceeds half their shorter side: Core Animation draws neither their
/// background nor border (a `radius.full` pill would vanish), where CSS scales the radius down.
inline NSUInteger oversized_corner_radii(NSView *root) {
  NSUInteger oversized = 0u;
  for (NSView *v in views_of_class(root, [NSView class])) {
    const CGSize size = v.layer.bounds.size;
    if (v.layer != nil && v.layer.cornerRadius > std::min(size.width, size.height) * 0.5 + 0.01) {
      std::fprintf(stderr, "  oversized corner radius %.1f on %.1fx%.1f %s\n", v.layer.cornerRadius, size.width,
                   size.height, NSStringFromClass(v.class).UTF8String);
      ++oversized;
    }
  }
  return oversized;
}

}  // namespace macos_test

using namespace macos_test;

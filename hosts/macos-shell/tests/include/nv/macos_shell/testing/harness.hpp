// Shared fixtures of the macOS host suites (one executable per suite: `CHECK` counts into the
// suite's `g_failures`).
#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/mac_label_field.h>
#import <nv/macos_shell/component_view.h>

#include <nv/apple/demo_app.hpp>
#include <nv/apple/value_bridge.h>

#include <nv/host/bin_codec.hpp>
#include <nv/host/core_resources.hpp>
#include <nv/host/drag_events.hpp>
#include <nv/host/session.hpp>
#include <nv/host/nv02_builder.hpp>
#include <nv/host/nv02_writer.hpp>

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

using nv::apple::DemoApp;
using nv::host::Key64;
using nv::host::Nv02FrameBuilder;
using nv::host::set_field;

namespace macos_test {

inline RCTNvMacComponentView *make_view() {
  return [[RCTNvMacComponentView alloc] initWithFrame:NSMakeRect(0, 0, 400, 300)];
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

inline NSString *text_view_string(NSView *v) {
  if ([v isKindOfClass:[NvAppleStaticTextView class]]) return ((NvAppleStaticTextView *)v).stringValue;
  if ([v isKindOfClass:[NSTextField class]]) return ((NSTextField *)v).stringValue;
  return nil;
}

inline NSAttributedString *text_view_attributed(NSView *v) {
  if ([v isKindOfClass:[NvAppleStaticTextView class]]) return ((NvAppleStaticTextView *)v).attributedStringValue;
  if ([v isKindOfClass:[NSTextField class]]) return ((NSTextField *)v).attributedStringValue;
  return nil;
}

inline NSArray<NSView *> *label_views(NSView *root) {
  NSMutableArray<NSView *> *out = [NSMutableArray array];
  [out addObjectsFromArray:views_of_class(root, [NvAppleStaticTextView class])];
  [out addObjectsFromArray:views_of_class(root, [NSTextField class])];
  return out;
}

inline NSString *label_text(NvAppKitSurfaceView *view, uint32_t node) {
  return text_view_string([view nativeViewForNodeId:node]);
}

inline bool near(CGFloat a, CGFloat b) { return std::fabs(a - b) < 0.5; }

/// Deferred `z_index` batch restacking scene: ROOT(1) -> box(2) -> [3, 4, 5].
/// Revision 1 mounts `[3, 4, 5]` with z=0; revision 2 updates z(3)=5, z(5)=-1 without changing
/// children; revision 3 updates z(4)=10 without changing children.
inline NSData *z_order_scene(uint64_t revision) {
  auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  auto set_z = [&](Nv02FrameBuilder &b, uint32_t node, int32_t z) {
    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> vis{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), vis.begin());
    b.patch(slot(NV_TABLE_VISUAL_KEY), node, set_field(vis, NV_TABLE_VISUAL_Z_INDEX, static_cast<uint32_t>(z)), vis);
  };
  Nv02FrameBuilder b(revision);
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

/// Visible, non-empty labels under `root` inside its unsafe bands (`insets` from the top-left of a
/// flipped `root`), as `"text" x,y`. Edge-to-edge hosts paint backgrounds under system bars;
/// text there collides with the status bar, notch, or home indicator.
inline NSArray<NSString *> *labels_in_unsafe_area(NSView *root, NSEdgeInsets insets) {
  NSMutableArray<NSString *> *out = [NSMutableArray array];
  const NSRect safe = NSMakeRect(insets.left, insets.top, root.bounds.size.width - insets.left - insets.right,
                                 root.bounds.size.height - insets.top - insets.bottom);
  for (NSView *field in label_views(root)) {
    NSString *s = text_view_string(field);
    if (field.hiddenOrHasHiddenAncestor || s.length == 0u || NSIsEmptyRect(field.visibleRect)) continue;
    const NSRect r = [field convertRect:field.bounds toView:root];
    if (NSIsEmptyRect(r) || NSMinY(r) >= NSMaxY(safe)) continue;  // below the fold, not under a bar
    if (NSMinY(r) < NSMinY(safe) || NSMinX(r) < NSMinX(safe) || NSMaxX(r) > NSMaxX(safe)) {
      [out addObject:[NSString stringWithFormat:@"\"%@\" %.0f,%.0f", s, NSMinX(r), NSMinY(r)]];
    }
  }
  return out;
}

/// ROOT(1) as a `radius.full` pill (`border-radius: 999`, filled) around one empty child.
inline NSData *rounded_root_scene() {
  Nv02FrameBuilder b;
  b.declare_core_tables().create_nodes({1u, 2u});
  std::array<uint32_t, NV_TABLE_VISUAL_WORDS> visual{};
  std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), visual.begin());
  const float radius = 999.0f;
  uint32_t radius_bits = 0u;
  std::memcpy(&radius_bits, &radius, sizeof radius_bits);
  b.patch(Nv02FrameBuilder::core_slot(Key64{NV_TABLE_VISUAL_KEY}), 1u,
          set_field(visual, NV_TABLE_VISUAL_BORDER_RADIUS, radius_bits) |
              set_field(visual, NV_TABLE_VISUAL_BACKGROUND, 0xFF2060F0u),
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
  auto slot = [](uint64_t key) { return Nv02FrameBuilder::core_slot(Key64{key}); };
  auto typography = [&](Nv02FrameBuilder &b, float size) {
    std::array<uint32_t, NV_TABLE_TYPOGRAPHY_WORDS> row{};
    std::copy(std::begin(NV_TABLE_TYPOGRAPHY_DEFAULTS), std::end(NV_TABLE_TYPOGRAPHY_DEFAULTS), row.begin());
    uint32_t bits = 0u;
    std::memcpy(&bits, &size, sizeof bits);
    b.patch(slot(NV_TABLE_TYPOGRAPHY_KEY), 2u,
            set_field(row, NV_TABLE_TYPOGRAPHY_FONT_SIZE, bits),
            row);
  };
  Nv02FrameBuilder b(revision);
  if (revision == 1u) {
    b.declare_core_tables().create_nodes({1u, 2u, 3u, 4u, kRecycledLeaf});
    b.set_string(slot(NV_TABLE_TEXT_KEY), 4u, NV_TABLE_TEXT_TEXT.word, "nested");
    b.set_string(slot(NV_TABLE_TEXT_KEY), kRecycledLeaf, NV_TABLE_TEXT_TEXT.word, "recycled");
    b.set_children(1u, {2u});
    b.set_children(2u, {3u, kRecycledLeaf});
    b.set_children(3u, {4u});
    typography(b, 30.0f);
  } else if (revision == 2u) {
    typography(b, 20.0f);
    std::array<uint32_t, NV_TABLE_VISUAL_WORDS> visual{};
    std::copy(std::begin(NV_TABLE_VISUAL_DEFAULTS), std::end(NV_TABLE_VISUAL_DEFAULTS), visual.begin());
    b.patch(slot(NV_TABLE_VISUAL_KEY), 3u, set_field(visual, NV_TABLE_VISUAL_BACKGROUND, 0xFF0000FFu), visual);
  } else {
    b.detach(slot(NV_TABLE_TYPOGRAPHY_KEY), {2u});
  }
  const std::vector<uint8_t> frame = b.finish();
  return [NSData dataWithBytes:frame.data() length:frame.size()];
}

/// The attribute `key` a label draws its first character with (labels draw their attributed
/// string; field-level `font` / `textColor` are not set).
inline id label_attribute(RCTNvMacComponentView *view, uint32_t node, NSAttributedStringKey key) {
  NSAttributedString *attr = text_view_attributed([view nativeViewForNodeId:node]);
  if (attr == nil || attr.length == 0u) return nil;
  return [attr attribute:key atIndex:0u effectiveRange:nullptr];
}

inline CGFloat font_size(RCTNvMacComponentView *view, uint32_t node) {
  NSFont *font = label_attribute(view, node, NSFontAttributeName);
  return font != nil ? font.pointSize : -1.0;
}

/// Visible labels whose laid-out frame is too small for the text the view draws (a wrapped word
/// pushed onto a line past the frame, or a single line wider than it), as `"text" w x h need`.
inline NSArray<NSString *> *clipped_labels(NSView *root) {
  NSMutableArray<NSString *> *out = [NSMutableArray array];
  for (NSView *v in label_views(root)) {
    if (v.hiddenOrHasHiddenAncestor) continue;
    const NSSize box = v.bounds.size;
    NSString *str = text_view_string(v);
    if (str.length == 0u || box.width <= 0.0 || box.height <= 0.0) continue;
    if ([v isKindOfClass:[NvAppleStaticTextView class]]) {
      NvAppleStaticTextView *sv = (NvAppleStaticTextView *)v;
      if (sv.nvMaxLines > 0u) continue;
      const CGSize need = nv::apple::attributed_text_size(sv.attributedStringValue, box.width, 0u);
      if (std::ceil(need.width) > box.width + 0.5 || std::ceil(need.height) > box.height + 0.5) {
        [out addObject:[NSString stringWithFormat:@"\"%@\" %.2fx%.2f need %.2fx%.2f", str, box.width,
                                                  box.height, std::ceil(need.width), std::ceil(need.height)]];
      }
      continue;
    }
    NSTextField *field = (NSTextField *)v;
    if (field.editable) continue;
    // A `max_lines` label truncates on purpose; nowrap labels (buttons, badges, pills) are checked.
    if ([field isKindOfClass:[NvLabelTextField class]] && ((NvLabelTextField *)field).nvMaxLines > 0u) continue;
    const NSSize need = field.cell.wraps ? [field.cell cellSizeForBounds:NSMakeRect(0, 0, box.width, CGFLOAT_MAX)]
                                         : field.cell.cellSize;
    if (need.width > box.width + 0.5 || need.height > box.height + 0.5) {
      [out addObject:[NSString stringWithFormat:@"\"%@\" %.2fx%.2f need %.2fx%.2f", str, box.width,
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

// Finding native views in the macOS host suites: by class, by text and by the app's `test_id`.
#pragma once

#import <AppKit/AppKit.h>
#import <nv/apple/component_host.h>
#import <nv/apple/mac_label_field.h>

#include <nv/host/bound_table.hpp>

#include <functional>
#include <string_view>

namespace macos_test {

/// First view under `root` (inclusive, document order) for which `matches` holds.
inline NSView *find_view(NSView *root, const std::function<bool(NSView *)> &matches) {
  if (root == nil || matches(root)) return root;
  for (NSView *sub in root.subviews) {
    if (NSView *hit = find_view(sub, matches)) return hit;
  }
  return nil;
}

/// Every view under `root` (inclusive) of class `cls`, depth first.
inline NSArray *views_of_class(NSView *root, Class cls) {
  NSMutableArray *found = [NSMutableArray array];
  if (root == nil) return found;
  NSMutableArray<NSView *> *stack = [NSMutableArray arrayWithObject:root];
  while (stack.count > 0) {
    NSView *v = stack.lastObject;
    [stack removeLastObject];
    if ([v isKindOfClass:cls]) [found addObject:v];
    [stack addObjectsFromArray:v.subviews];
  }
  return found;
}

/// The text a label or field shows (`nil` for every other view).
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

/// First label under `root` that reads exactly `text`.
inline NSView *label_view(NSView *root, NSString *text) {
  return find_view(root, [text](NSView *v) { return [text_view_string(v) isEqualToString:text]; });
}

/// Scene slot of the live node with `test_id` (0 when there is none).
inline uint32_t tagged_slot(const nv::host::SceneReader &scene, std::string_view test_id) {
  nv::host::BoundTable debug_id;
  debug_id.bind(scene, NV_TABLE_DEBUG_ID_DESC);
  for (uint32_t i = 1; i < scene.node_capacity(); ++i) {
    if (!scene.is_live(i)) continue;
    const nv::host::RowRef id = debug_id.at(i);
    if (id.present() && id.str(NV_TABLE_DEBUG_ID_TEST_ID, scene) == test_id) return i;
  }
  return 0u;
}

/// Native view of the node with `test_id` in the app `root` hosts (`nil` when there is none).
inline NSView *tagged_view(NSView *root, std::string_view test_id) {
  __block uint32_t node = 0u;
  NvAppleComponentHost *host = [NvAppleComponentHost hostForRootView:root];
  [host withSceneReader:^(const nv::host::SceneReader &scene) {
    const uint32_t slot = tagged_slot(scene, test_id);
    if (slot != 0u) node = nv::host::make_node_id(slot, scene.row(slot)->generation);
  }];
  return node != 0u ? [host nativeViewForNodeId:node] : nil;
}

}  // namespace macos_test

#pragma once

#import <nv/apple/support.h>

#include <nv/host/scene_nodes.hpp>

#include <cstdint>

namespace nv::apple {

/// The UIKit / AppKit projection of one core node decoded by host-cxx (`nv::host::read_node`,
/// with inherited typography resolved by `RetainedTree`).
NodeView node_view(const nv::host::NodeData &node);

/// The core platform view class `node` realizes (without copies).
NodeKind node_kind(const nv::host::NodeData &node) noexcept;

/// Geometry + chrome-only `NodeView` decoded from the 5 chrome tables (`Layout`, `Visual`,
/// `Interaction`, `Accessibility`, `DragDrop`) without touching text/input/scroll tables.
struct NodeChrome {
  nv::host::NodeGeometry geometry{};
  NodeView view{};
};

/// Reads chrome tables (`Layout`, `Visual`, `Interaction`, `Accessibility`, `DragDrop`) for
/// `sync_node_chrome` / `mount_batch` on component-managed nodes; when `resolve_typography` is
/// `true`, also resolves own + inherited `nv.typography` onto `view.style`.
NodeChrome read_node_chrome(const nv::host::SceneReader &scene,
                            const nv::host::SceneTables &tables,
                            uint32_t index,
                            bool resolve_typography = false);

/// Core view subtag (kind + selectable text) for `SlotTagAdapter`.
uint16_t core_node_subtag(const nv::host::SceneReader &scene,
                          const nv::host::SceneTables &tables,
                          uint32_t index) noexcept;

/// Reads Apple-owned `Visual` extension fields (e.g. `NV_TABLE_VISUAL_BORDER_SHAPE`) directly
/// from `tables.visual` onto `style`.
void read_extra_visual_fields(const nv::host::SceneTables &tables, uint32_t index, NodeStyle &style) noexcept;

/// Resolves `clip_path`, `border_shape`, `box_shadows`, `background_fill` (`Solid` / `WideSolid`),
/// and `font_variations` core resources onto `v.style` (rebuilding `v.attributed_text` when `para`
/// has variation axes).
void resolve_node_style_resources(NodeView &v,
                                  NSData *_Nullable (^_Nullable resources)(uint32_t resourceId, uint64_t kind),
                                  const NvTextParagraphView *_Nullable para = nullptr);

}  // namespace nv::apple

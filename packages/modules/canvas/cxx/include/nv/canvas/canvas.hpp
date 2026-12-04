// `nv.canvas` for C++ view hosts: the generated table binding and the `nv.res.draw_list` kind.
// A canvas node's `draw_list` word is a `ResourceId` whose bytes (`RuntimeSceneGuard::resource`,
// kind `kDrawListKind`) are a 4-byte-aligned flat `u32`-word draw list (`FlatResource`);
// `generation` bumps on every redraw request.
#pragma once

#include <cstdint>

#include <nv/host/bound_table.hpp>
#include <nv/host/xxh64.hpp>

#include "draw_list.hpp"
#include "nv_canvas_tables.generated.h"

namespace nv::canvas {

/// `<DrawList as FlatResource>::KIND`.
inline constexpr host::Key64 kDrawListKind = host::Key64::of("nv.res.draw_list");
static_assert(kDrawListKind.value == generated::draw_list::kKind);

struct CanvasData {
  uint32_t draw_list = 0u;  // `ResourceId`, 0 = nothing drawn
  uint32_t generation = 0u;
};

/// `nv.canvas` bound to one acquired scene (absent until an app publishes a canvas).
class CanvasTable {
 public:
  void bind(const host::SceneReader& scene) { table_.bind(scene, NV_TABLE_CANVAS_DESC); }
  [[nodiscard]] bool has(uint32_t index) const noexcept { return table_.has(index); }
  [[nodiscard]] CanvasData at(uint32_t index) const noexcept {
    const host::RowRef r = table_.at(index);
    return CanvasData{r.bits(NV_TABLE_CANVAS_DRAW_LIST), r.bits(NV_TABLE_CANVAS_GENERATION)};
  }
  [[nodiscard]] const host::BoundTable& table() const noexcept { return table_; }

 private:
  host::BoundTable table_;
};

}  // namespace nv::canvas
